//! OpenDRIVE 10.5.3/4. Heights before banking, independent of lane IDs.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LateralSurface {
    #[default]
    Flat,
    Shapes(Vec<ShapeSection>),
    Strips {
        offset: Vec<CubicPoly>,
        strips: Vec<SurfaceStrip>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeSection {
    pub s: f64,
    /// Cubic origins are transverse coordinates, including negative t.
    pub curves: Vec<CubicPoly>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceStrip {
    pub id: i8,
    pub relative: Option<bool>,
    pub width: Vec<CubicPoly>,
    /// Constant through cubic, each a separate longitudinal profile.
    pub terms: [Vec<CubicPoly>; 4],
}

// Height, its first and second total derivatives along a lane and the
// transverse derivative at fixed road station.
#[derive(Default, Clone, Copy)]
pub(super) struct Sample {
    pub h: f64,
    pub ds: f64,
    pub dss: f64,
    pub dt: f64,
}

fn longitudinal(curves: &[CubicPoly], s: f64, side: f64) -> Sample {
    active_poly(curves, side).map_or_else(Sample::default, |p| Sample {
        h: p.eval(s),
        ds: p.deriv(s),
        dss: 2. * p.c + 6. * p.d * (s - p.s0),
        dt: 0.,
    })
}

impl SurfaceStrip {
    fn sample(&self, s: f64, side: f64, t: Sample) -> Sample {
        // Horner's method with the product rule. t includes strip offset,
        // lane offset, lateral drift and any movement of the inner edge.
        self.terms.iter().rev().fold(Sample::default(), |p, term| {
            let c = longitudinal(term, s, side);
            Sample {
                h: p.h * t.h + c.h,
                ds: p.ds * t.h + p.h * t.ds + c.ds,
                dss: p.dss * t.h + 2. * p.ds * t.ds + p.h * t.dss + c.dss,
                dt: p.dt * t.h + p.h * t.dt,
            }
        })
    }
}
impl ShapeSection {
    fn sample(&self, t: f64, dt: f64, ddt: f64) -> Sample {
        active_poly(&self.curves, t).map_or_else(Sample::default, |p| Sample {
            h: p.eval(t),
            ds: p.deriv(t) * dt,
            dss: (2. * p.c + 6. * (t - p.s0) * p.d) * dt * dt + p.deriv(t) * ddt,
            dt: p.deriv(t),
        })
    }
}

impl LateralSurface {
    pub fn is_flat(&self) -> bool {
        matches!(self, Self::Flat)
    }
    pub fn height(&self, s: f64, t: f64) -> f64 {
        self.sample(s, s, t, 0., 0.).h
    }
    pub(crate) fn stations(&self) -> Vec<f64> {
        match self {
            Self::Flat => vec![],
            Self::Shapes(sections) => sections.iter().map(|p| p.s).collect(),
            Self::Strips { offset, strips } => offset
                .iter()
                .chain(
                    strips
                        .iter()
                        .flat_map(|p| p.width.iter().chain(p.terms.iter().flatten())),
                )
                .map(|p| p.s0)
                .collect(),
        }
    }
    pub(super) fn sample(&self, s: f64, side: f64, t: f64, dt: f64, ddt: f64) -> Sample {
        match self {
            Self::Flat => Sample::default(),
            Self::Shapes(sections) => {
                let i = sections.partition_point(|p| p.s <= side);
                if i == 0 {
                    return Sample::default();
                }
                let a = sections[i - 1].sample(t, dt, ddt);
                let Some(next) = sections.get(i) else {
                    return a;
                };
                let b = next.sample(t, dt, ddt);
                let span = next.s - sections[i - 1].s;
                let w = (s - sections[i - 1].s) / span;
                Sample {
                    h: a.h + w * (b.h - a.h),
                    ds: a.ds + w * (b.ds - a.ds) + (b.h - a.h) / span,
                    dss: a.dss + w * (b.dss - a.dss) + 2. * (b.ds - a.ds) / span,
                    dt: a.dt + w * (b.dt - a.dt),
                }
            }
            Self::Strips { offset, strips } => {
                let off = longitudinal(offset, s, side);
                let x = Sample {
                    h: t - off.h,
                    ds: dt - off.ds,
                    dss: ddt - off.dss,
                    dt: 1.,
                };
                let id = if x.h > 0. { 1 } else { -1 };
                let Some(inner) = strips
                    .iter()
                    .find(|v| v.id == id)
                    .or_else(|| strips.iter().find(|v| x.h == 0. && v.id == 1))
                else {
                    return Sample::default();
                };
                let Some(outer) = strips.iter().find(|v| v.id == 2 * id) else {
                    return inner.sample(s, side, x);
                };
                let width = longitudinal(&inner.width, s, side);
                if x.h.abs() <= width.h {
                    return inner.sample(s, side, x);
                }
                let sign = f64::from(id);
                let edge = Sample {
                    h: sign * width.h,
                    ds: sign * width.ds,
                    dss: sign * width.dss,
                    dt: 0.,
                };
                let mut result = outer.sample(
                    s,
                    side,
                    Sample {
                        h: x.h - edge.h,
                        ds: x.ds - edge.ds,
                        dss: x.dss - edge.dss,
                        dt: 1.,
                    },
                );
                if outer.relative == Some(true) {
                    let base = inner.sample(s, side, edge);
                    result.h += base.h;
                    result.ds += base.ds;
                    result.dss += base.dss;
                }
                result
            }
        }
    }
    pub(super) fn validate(&self, road: &RoadSpec) -> Result<(), CoreError> {
        let finite = |p: &CubicPoly| [p.s0, p.a, p.b, p.c, p.d].into_iter().all(f64::is_finite);
        let valid = |p: &[CubicPoly]| {
            ordered(p.iter().map(|v| v.s0)) && p.iter().all(|v| finite(v) && v.s0 <= road.length)
        };
        let ok = match self {
            Self::Flat => true,
            Self::Shapes(sections) => {
                validate_shape_coverage(road, sections)?;
                !sections.is_empty()
                    && ordered(sections.iter().map(|v| v.s))
                    && sections.iter().all(|v| {
                        v.s <= road.length
                            && !v.curves.is_empty()
                            && v.curves.iter().all(finite)
                            && v.curves.windows(2).all(|w| w[0].s0 < w[1].s0)
                    })
            }
            Self::Strips { offset, strips } => {
                for strip in strips {
                    for (i, p) in strip.width.iter().enumerate() {
                        let end = strip.width.get(i + 1).map_or(road.length, |n| n.s0);
                        let (width, s) = minimum(*p, end).ok_or_else(|| {
                            map_error(format!(
                                "Road {} surface strip {} has non-finite width at s={}",
                                road.id, strip.id, p.s0
                            ))
                        })?;
                        if width < -1e-8 {
                            return Err(map_error(format!(
                                "Road {} surface strip {} has negative width {width} m at s={s} m",
                                road.id, strip.id
                            )));
                        }
                    }
                }
                road.bank_angles.is_empty()
                    && valid(offset)
                    && !strips.is_empty()
                    && strips.iter().all(|v| {
                        let inner = v.id.unsigned_abs() == 1;
                        matches!(v.id, -2 | -1 | 1 | 2)
                            && strips.iter().filter(|p| p.id == v.id).count() == 1
                            && if inner {
                                v.relative.is_none()
                                    && v.width.is_empty() != strips.iter().any(|p| p.id == 2 * v.id)
                            } else {
                                v.width.is_empty() && strips.iter().any(|p| p.id == v.id / 2)
                            }
                            && valid(&v.width)
                            && v.terms.iter().all(|p| valid(p))
                    })
            }
        };
        if !ok {
            return Err(map_error(format!(
                "Invalid lateral surface on road {}",
                road.id
            )));
        }
        Ok(())
    }
}

impl RoadSpec {
    /// Horizontal displacement and rise from the reference line. Independent
    /// of pavement overlays such as raised lane edges and marking thickness.
    pub(crate) fn surface_offset(
        &self,
        s: f64,
        t: f64,
        bank: f64,
    ) -> Result<(f64, f64), CoreError> {
        let (sin, cos) = bank.sin_cos();
        let at = |x: f64| {
            let h = self.lateral_surface.height(s, x);
            (x * cos - h * sin, x * sin + h * cos)
        };
        let mut point = at(t);
        if self.lateral_surface.is_flat() && bank == 0. {
            return Ok(point);
        }
        let Some(section) = self.lane_sections.iter().rev().find(|v| v.s <= s) else {
            return Ok(point);
        };
        let mut edge = active_poly(&self.lane_offsets, s).map_or(0., |p| p.eval(s));
        let side = if t < edge {
            &section.right
        } else {
            &section.left
        };
        if !side.iter().any(|v| v.level) {
            return Ok(point);
        }
        for lane in side {
            let span = lane.width_at(&self.id, s - section.s)? * f64::from(lane.id.signum());
            let last = span.abs() >= (t - edge).abs();
            let end = if last { t } else { edge + span };
            if lane.level {
                let (x, z) = at(edge);
                let (u, v) = at(end);
                point.0 += x - u + end - edge;
                point.1 += z - v;
            }
            if last {
                break;
            }
            edge = end;
        }
        Ok(point)
    }
}

// A shape starts at its lowest t and its last polynomial extends leftwards.
// Check the entire right edge, including interior width extrema between knots.
// Every longitudinal section must cover that same range to allow interpolation.
fn validate_shape_coverage(road: &RoadSpec, sections: &[ShapeSection]) -> Result<(), CoreError> {
    let Some((source, minimum_t)) = sections
        .iter()
        .filter_map(|v| v.curves.first().map(|p| (v.s, p.s0)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return Ok(());
    };
    for (i, section) in road.lane_sections.iter().enumerate() {
        let end = road.lane_sections.get(i + 1).map_or(road.length, |p| p.s);
        let mut cuts = vec![section.s, end];
        cuts.extend(
            road.lane_offsets
                .iter()
                .map(|p| p.s0)
                .chain(
                    section
                        .right
                        .iter()
                        .flat_map(|l| l.widths.iter().map(|p| section.s + p.s0)),
                )
                .filter(|&s| section.s < s && s < end),
        );
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        for k in cuts.windows(2) {
            let s0 = k[0];
            let mut coeff = curve::coefficients(&road.lane_offsets, s0);
            for lane in &section.right {
                for (p, w) in coeff
                    .iter_mut()
                    .zip(curve::coefficients(&lane.widths, s0 - section.s))
                {
                    *p -= w;
                }
            }
            let [a, b, c, d] = coeff;
            let (right, s) = minimum(CubicPoly { s0, a, b, c, d }, k[1])
                .ok_or_else(|| map_error(format!("Non-finite edge of road {} at {s0}", road.id)))?;
            if right < minimum_t - 1e-7 {
                return Err(map_error(format!(
                    "Road {} shape at s={source} starts at t={minimum_t}, missing the right edge at s={s} m, t={right} m",
                    road.id
                )));
            }
        }
    }
    Ok(())
}
