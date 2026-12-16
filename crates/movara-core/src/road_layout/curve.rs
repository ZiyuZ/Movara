//! Continuous road and lane geometry.
mod distance;
mod poly3;
use super::*;
use crate::math::normalize_angle;
pub(crate) use distance::LaneDistances;
use std::f64::consts::PI;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct RoadAxis {
    pub id: String,
    length: f64,
    geometries: Vec<PlanGeometry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shifts: Vec<ReferenceControl>,
    elevations: Vec<CubicPoly>,
    bank_angles: Vec<CubicPoly>,
    #[serde(default, skip_serializing_if = "LateralSurface::is_flat")]
    lateral_surface: LateralSurface,
}

impl From<&RoadSpec> for RoadAxis {
    fn from(road: &RoadSpec) -> Self {
        Self {
            id: road.id.clone(),
            length: road.length,
            geometries: road.geometries.clone(),
            shifts: road.active_shifts().to_vec(),
            elevations: road.elevations.clone(),
            bank_angles: road.bank_angles.clone(),
            lateral_surface: road.lateral_surface.clone(),
        }
    }
}

struct AxisRef<'a> {
    id: &'a str,
    length: f64,
    geometries: &'a [PlanGeometry],
    shifts: &'a [ReferenceControl],
    elevations: &'a [CubicPoly],
    bank_angles: &'a [CubicPoly],
    lateral_surface: &'a LateralSurface,
}

struct AxisPoint {
    position: Vec3,
    heading: f64,
    slope: f64,
    bank: f64,
    bank_rate: f64,
    bank_second: f64,
    speed: f64,
    speed_rate: f64,
    omega: f64,
    omega_rate: f64,
}

impl AxisRef<'_> {
    // Evaluate both sides at exactly the join, without stepping a finite
    // distance along either primitive or mixing two different profiles.
    fn before(mut self, s: f64) -> Self {
        self.geometries = &self.geometries[..self.geometries.partition_point(|g| g.s < s)];
        self.elevations = &self.elevations[..self.elevations.partition_point(|p| p.s0 < s)];
        self.bank_angles = &self.bank_angles[..self.bank_angles.partition_point(|p| p.s0 < s)];
        self
    }

    fn evaluate(&self, s: f64) -> Result<AxisPoint, CoreError> {
        let s = checked_station(s, 0.0, self.length)?;
        let active = self.geometries.partition_point(|geometry| geometry.s <= s);
        let geometry = self
            .geometries
            .get(active.saturating_sub(1))
            .ok_or_else(|| map_error(format!("road {} has no plan geometry", self.id)))?;
        if !geometry.length.is_finite() || geometry.length <= 0.0 {
            return Err(map_error(format!(
                "road {} has invalid plan geometry length",
                self.id
            )));
        }
        let ds = (s - geometry.s).clamp(0.0, geometry.length);
        let hdg = geometry.hdg;
        let along = |distance: f64, angle: f64| {
            let (sin, cos) = angle.sin_cos();
            (distance * cos, distance * sin)
        };
        // Derivatives with respect to road station. A normalized polynomial need not have unit speed.
        let (mut speed, mut speed_rate, mut omega, mut omega_rate) = (1., 0., 0., 0.);
        let (dx, dy, heading) = match geometry.kind {
            PlanGeometryKind::Line => {
                let (x, y) = along(ds, hdg);
                (x, y, hdg)
            }
            PlanGeometryKind::Arc { curvature } if curvature.abs() < 1e-12 => {
                let (x, y) = along(ds, hdg);
                (x, y, hdg)
            }
            PlanGeometryKind::Arc { curvature } => {
                omega = curvature;
                let turn = curvature * ds;
                let (x, y) = along(2.0 * (0.5 * turn).sin() / curvature, hdg + 0.5 * turn);
                (x, y, hdg + turn)
            }
            PlanGeometryKind::Spiral {
                curv_start,
                curv_end,
            } => {
                let gradient = (curv_end - curv_start) / geometry.length;
                omega = curv_start + gradient * ds;
                omega_rate = gradient;
                let theta = |u: f64| hdg + u * (curv_start + 0.5 * gradient * u);
                let half = ds * 0.5;
                let (mut x, mut y) = (0.0, 0.0);
                for (node, weight) in GAUSS_LEGENDRE_16 {
                    let (sin_a, cos_a) = theta(half * (1.0 - node)).sin_cos();
                    let (sin_b, cos_b) = theta(half * (1.0 + node)).sin_cos();
                    x += weight * (cos_a + cos_b);
                    y += weight * (sin_a + sin_b);
                }
                (half * x, half * y, theta(ds))
            }
            PlanGeometryKind::ParamPoly3 {
                a_u,
                b_u,
                c_u,
                d_u,
                a_v,
                b_v,
                c_v,
                d_v,
                arc_length_range,
            } => {
                let p = if arc_length_range {
                    ds
                } else {
                    ds / geometry.length
                };
                let u = CubicPoly {
                    s0: 0.0,
                    a: a_u,
                    b: b_u,
                    c: c_u,
                    d: d_u,
                };
                let v = CubicPoly {
                    s0: 0.0,
                    a: a_v,
                    b: b_v,
                    c: c_v,
                    d: d_v,
                };
                let (sin, cos) = hdg.sin_cos();
                let (u_pos, v_pos) = (u.eval(p), v.eval(p));
                let (mut du, mut dv) = (u.deriv(p), v.deriv(p));
                if du != 0. || dv != 0. {
                    let rate = if arc_length_range {
                        1.
                    } else {
                        geometry.length.recip()
                    };
                    let (ddu, ddv) = (2. * u.c + 6. * u.d * p, 2. * v.c + 6. * v.d * p);
                    let magnitude = du.hypot(dv);
                    let dot = du * ddu + dv * ddv;
                    speed = magnitude * rate;
                    speed_rate = dot / magnitude * rate * rate;
                    omega = (du * ddv - dv * ddu) / magnitude.powi(2) * rate;
                    omega_rate = (6. * (du * v.d - dv * u.d) * rate * rate
                        - 2. * omega * dot * rate)
                        / magnitude.powi(2);
                } else if ds == 0.0 || ds == geometry.length {
                    // At a stationary endpoint, take the tangent from the interior.
                    let side = if ds == 0.0 { 1.0 } else { -1.0 };
                    du = side * (u.c + 3.0 * u.d * p);
                    dv = side * (v.c + 3.0 * v.d * p);
                    if du == 0.0 && dv == 0.0 {
                        (du, dv) = (u.d, v.d);
                    }
                }
                if !du.is_finite() || !dv.is_finite() || (du == 0.0 && dv == 0.0) {
                    return Err(map_error(format!(
                        "road {} has an invalid paramPoly3 tangent at s={s}",
                        self.id
                    )));
                }
                (
                    u_pos * cos - v_pos * sin,
                    u_pos * sin + v_pos * cos,
                    hdg + dv.atan2(du),
                )
            }
        };
        let (z, slope) = active_poly(self.elevations, s)
            .map_or((0.0, 0.0), |poly| (poly.eval(s), poly.deriv(s)));
        let [bank, bank_rate, c, _] = coefficients(self.bank_angles, s);
        if !bank.is_finite() || bank.abs() >= PI * 0.5 || !bank_rate.is_finite() || !c.is_finite() {
            return Err(map_error(format!(
                "road {} has invalid bank at s={s}",
                self.id
            )));
        }
        let position = Vec3::new(geometry.x + dx, geometry.y + dy, z);
        if ![position.x, position.y, position.z, heading, slope]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(map_error(format!(
                "road {} produces non-finite geometry at s={s}",
                self.id
            )));
        }

        let mut point = AxisPoint {
            position,
            heading,
            slope,
            bank,
            bank_rate,
            bank_second: 2. * c,
            speed,
            speed_rate,
            omega,
            omega_rate,
        };
        if !self.shifts.is_empty() && s > 0. && s < self.length {
            let i = self.shifts.partition_point(|p| p.s <= s);
            let zero = ReferenceControl {
                s: 0.,
                dx: 0.,
                dy: 0.,
            };
            let a = if i == 0 { zero } else { self.shifts[i - 1] };
            let b = self.shifts.get(i).copied().unwrap_or(ReferenceControl {
                s: self.length,
                ..zero
            });
            if a.dx != 0. || a.dy != 0. || b.dx != 0. || b.dy != 0. {
                point.shift(*geometry, s, a, b)?;
            }
        }
        Ok(point)
    }
}

impl AxisPoint {
    // Add a C2 displacement to the analytic primitive. Derivatives are with respect
    // to the original station so all road-relative profiles remain valid.
    fn shift(
        &mut self,
        g: PlanGeometry,
        s: f64,
        a: ReferenceControl,
        b: ReferenceControl,
    ) -> Result<(), CoreError> {
        let span = b.s - a.s;
        let t = (s - a.s) / span;
        let w = t.powi(3) * (10. + t * (-15. + 6. * t));
        let dw = 30. * t.powi(2) * (1. - t).powi(2) / span;
        let ddw = 60. * t * (1. - t) * (1. - 2. * t) / span.powi(2);
        let dddw = 60. * (1. - 6. * t + 6. * t.powi(2)) / span.powi(3);
        let (dx, dy) = (b.dx - a.dx, b.dy - a.dy);
        self.position.x += a.dx + w * dx;
        self.position.y += a.dy + w * dy;
        let (sin, cos) = self.heading.sin_cos();
        let (vx, vy) = (self.speed * cos + dw * dx, self.speed * sin + dw * dy);
        let normal = self.speed * self.omega;
        let ax = self.speed_rate * cos - normal * sin + ddw * dx;
        let ay = self.speed_rate * sin + normal * cos + ddw * dy;
        // The third derivative is needed for curvature on offset lanes.
        let (jx, jy) = match g.kind {
            PlanGeometryKind::ParamPoly3 {
                d_u,
                d_v,
                arc_length_range,
                ..
            } => {
                let (sn, cs) = g.hdg.sin_cos();
                let k = if arc_length_range {
                    6.
                } else {
                    6. / g.length.powi(3)
                };
                (k * (cs * d_u - sn * d_v), k * (sn * d_u + cs * d_v))
            }
            _ => (
                -self.omega.powi(2) * cos - self.omega_rate * sin,
                -self.omega.powi(2) * sin + self.omega_rate * cos,
            ),
        };
        self.speed = vx.hypot(vy);
        if vx * cos + vy * sin <= 1e-9 || !self.speed.is_finite() {
            return Err(map_error(format!("Reference line folds at s={s}")));
        }
        self.heading = vy.atan2(vx);
        self.speed_rate = (vx * ax + vy * ay) / self.speed;
        self.omega = (vx * ay - vy * ax) / self.speed.powi(2);
        self.omega_rate = (vx * (jy + dddw * dy) - vy * (jx + dddw * dx)) / self.speed.powi(2)
            - 2. * self.omega * self.speed_rate / self.speed;
        Ok(())
    }
}
// Positive abscissae and weights. The other eight nodes are their reflections.
const GAUSS_LEGENDRE_16: [(f64, f64); 8] = [
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_5),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (0.458_016_777_657_227_4, 0.169_156_519_395_002_54),
    (0.617_876_244_402_643_8, 0.149_595_988_816_576_73),
    (0.755_404_408_355_003, 0.124_628_971_255_533_87),
    (0.865_631_202_387_831_8, 0.095_158_511_682_492_79),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_89),
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_095),
];

impl LaneTaper {
    /// Scale a nominal width profile on a segment cut exactly at wide and tip.
    /// Constant records remain exact cubics. For changing widths the product is
    /// degree six. Preserve value and slope at each knot and subdivide until
    /// the Hermite remainder bound is below 0.01 mm.
    pub fn scaled_widths(self, widths: &[CubicPoly]) -> Result<Vec<CubicPoly>, CoreError> {
        let span = self.wide - self.tip;
        if !span.is_finite() || span == 0. || self.wide.min(self.tip) != 0. {
            return Err(map_error("Invalid lane transition span"));
        }
        let end = self.wide.max(self.tip);
        let mut result = Vec::new();
        for (i, p) in widths.iter().enumerate() {
            let stop = widths.get(i + 1).map_or(end, |q| q.s0.min(end));
            if p.s0 >= stop {
                continue;
            }
            let sample = |s: f64| {
                let u = (s - self.tip) / span;
                let factor = u * u * (3. - 2. * u);
                (
                    p.eval(s) * factor,
                    p.deriv(s) * factor + p.eval(s) * 6. * u * (1. - u) / span,
                )
            };
            // Bound the fourth derivative of the product on this interval.
            let length = stop - p.s0;
            let second = 2. * p.c.abs() + 6. * length * p.d.abs();
            let first = p.b.abs() + length * second;
            let fourth = 36. * p.d.abs() / span.abs()
                + 36. * second / span.powi(2)
                + 48. * first / span.abs().powi(3);
            let count = (length * (fourth / (384. * 1e-5)).sqrt().sqrt())
                .ceil()
                .max(1.) as usize;
            if count > 1024 || !fourth.is_finite() {
                return Err(map_error("Invalid lane transition width profile"));
            }
            let mut s0 = p.s0;
            for j in 1..=count {
                let s1 = if j == count {
                    stop
                } else {
                    p.s0 + length * j as f64 / count as f64
                };
                let (a, b) = sample(s0);
                let (y, m) = sample(s1);
                let h = s1 - s0;
                let slope = (y - a) / h;
                result.push(CubicPoly {
                    s0,
                    a,
                    b,
                    c: (3. * slope - 2. * b - m) / h,
                    d: (b + m - 2. * slope) / h.powi(2),
                });
                s0 = s1;
            }
        }
        Ok(result)
    }
}

// Rebase the polynomial at a new origin without changing its derivatives.
pub(super) fn coefficients(polys: &[CubicPoly], s: f64) -> [f64; 4] {
    active_poly(polys, s).map_or([0.; 4], |p| {
        [p.eval(s), p.deriv(s), p.c + 3. * p.d * (s - p.s0), p.d]
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct LanePath {
    pub axis: usize,
    pub(crate) section_start: f64,
    #[serde(default, skip_serializing_if = "LaneProperties::is_empty")]
    pub(crate) properties: LaneProperties,
    section_end: f64,
    // Both profiles use absolute road stations, including on reverse lanes.
    offsets: Vec<CubicPoly>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    level_spans: Vec<Vec<[CubicPoly; 2]>>,
    #[serde(default)]
    level: bool,
    widths: Vec<CubicPoly>,
}

// Widths are measured on the sloping cross-section. Differentiate
// d = offset*cos(bank) and z = elevation + offset*sin(bank) together.
struct LaneOffset {
    d: f64,
    lateral: f64,
    second: f64,
    height: f64,
    slope: f64,
    roll: f64,
}
impl LanePath {
    pub fn compile(
        road: &RoadSpec,
        axis: usize,
        section_index: usize,
        lane_id: i32,
    ) -> Result<Self, CoreError> {
        let section = road
            .lane_sections
            .get(section_index)
            .ok_or_else(|| parameter_error("section_index", "Unknown lane section"))?;
        let end = road
            .lane_sections
            .get(section_index + 1)
            .map_or(road.length, |next| next.s);
        let lanes = if lane_id > 0 {
            &section.left
        } else {
            &section.right
        };
        let index = lanes.iter().position(|l| l.id == lane_id).ok_or_else(|| {
            parameter_error(
                "lane_id",
                format!("Unknown lane {lane_id} on road {}", road.id),
            )
        })?;
        let lanes = &lanes[..=index];
        // The paved wedge ends at the side of the through lane. Its travel
        // path ends at that lane's centre with the same heading and width.
        let shift = if let Some(&t) = lanes[index].tapers.first()
            && !road.auto_junctions
            && lanes[index].lane_type == "driving"
        {
            if index == 0
                || section.s != 0.
                || t.wide.min(t.tip) != 0.
                || (t.wide.max(t.tip) - end).abs() > 1e-7
            {
                return Err(map_error("Invalid lane transition span"));
            }
            let inner = lanes[index - 1].width_at(&road.id, t.tip)?;
            let outer = lanes[index].width_at(&road.id, t.wide)?;
            if inner <= 0. || outer <= 0. {
                return Err(map_error("Invalid lane transition width"));
            }
            // Blend into the varying inner lane, retaining its tangent at the tip.
            LaneTaper {
                wide: t.tip,
                tip: t.wide,
                ..t
            }
            .scaled_widths(&lanes[index - 1].widths)?
        } else {
            Vec::new()
        };
        let mut knots = vec![section.s];
        knots.extend(shift.iter().map(|p| p.s0));
        knots.extend(
            road.lane_offsets
                .iter()
                .map(|p| p.s0)
                .filter(|s| *s > section.s && *s < end),
        );
        for lane in lanes {
            knots.extend(
                lane.widths
                    .iter()
                    .map(|p| section.s + p.s0)
                    .filter(|s| *s > section.s && *s < end),
            );
        }
        knots.sort_by(f64::total_cmp);
        knots.dedup();
        let mut offsets = Vec::with_capacity(knots.len());
        let mut blended = Vec::new();
        let mut level_spans = vec![];
        let flatten = !road.bank_angles.is_empty() || !road.lateral_surface.is_flat();
        for s0 in knots {
            let mut combined = coefficients(&road.lane_offsets, s0);
            let poly = |[a, b, c, d]: [f64; 4]| CubicPoly { s0, a, b, c, d };
            let mut span = 0;
            for lane in lanes {
                let from = combined;
                let weight = lane_id.signum() as f64 * if lane.id == lane_id { 0.5 } else { 1. };
                // Compare in the same coordinate system used to create the knots.
                let active = lane.widths.partition_point(|p| section.s + p.s0 <= s0);
                if active == 0 {
                    continue;
                }
                let p = &lane.widths[active - 1];
                let local = p.s0 + (s0 - (section.s + p.s0));
                for (c, w) in combined
                    .iter_mut()
                    .zip(coefficients(std::slice::from_ref(p), local))
                {
                    *c += weight * w
                }
                if flatten && lane.level {
                    if span == level_spans.len() {
                        level_spans.push(Vec::new());
                    }
                    level_spans[span].push([poly(from), poly(combined)]);
                    span += 1;
                }
            }
            if !shift.is_empty() {
                let mut width = coefficients(&lanes[index].widths, s0);
                for ((c, w), v) in combined
                    .iter_mut()
                    .zip(&mut width)
                    .zip(coefficients(&shift, s0))
                {
                    *c -= 0.5 * f64::from(lane_id.signum()) * v;
                    *w += v;
                }
                let [a, b, c, d] = width;
                blended.push(CubicPoly { s0, a, b, c, d });
            }
            let [a, b, c, d] = combined;
            offsets.push(CubicPoly { s0, a, b, c, d });
        }
        Ok(Self {
            axis,
            section_start: section.s,
            section_end: end,
            properties: lanes[index].properties.clone(),
            level_spans,
            level: lanes[index].level,
            offsets,
            widths: if !blended.is_empty() {
                blended
            } else {
                lanes[index]
                    .widths
                    .iter()
                    .map(|p| CubicPoly {
                        s0: p.s0 + section.s,
                        ..*p
                    })
                    .collect()
            },
        })
    }

    pub fn evaluate(
        &self,
        axis: &RoadAxis,
        s: f64,
        forward: bool,
    ) -> Result<CurveSample3D, CoreError> {
        let s = checked_station(s, self.section_start, self.section_end)?;
        self.evaluate_side(axis, s, forward, s == self.section_end)
    }

    // Some imports use an identically zero-width lane to carry road paint.
    // Keep its source and markings, but never infer a traffic connection.
    pub(crate) fn zero_width(&self) -> bool {
        self.widths
            .iter()
            .all(|p| p.a == 0. && p.b == 0. && p.c == 0. && p.d == 0.)
    }

    pub(crate) fn breakpoints(&self, axis: &RoadAxis) -> Vec<f64> {
        let mut points: Vec<_> = axis
            .geometries
            .iter()
            .map(|g| g.s)
            .chain(
                self.properties
                    .heights
                    .iter()
                    .map(|p| self.section_start + p.s_offset),
            )
            .chain(axis.lateral_surface.stations())
            .chain(axis.shifts.iter().map(|p| p.s))
            .chain(
                axis.elevations
                    .iter()
                    .chain(&axis.bank_angles)
                    .chain(&self.offsets)
                    .map(|p| p.s0),
            )
            .filter(|&s| s > self.section_start && s < self.section_end)
            .collect();
        points.sort_by(f64::total_cmp);
        points.dedup();
        points
    }

    pub(crate) fn evaluate_side(
        &self,
        axis: &RoadAxis,
        s: f64,
        forward: bool,
        before: bool,
    ) -> Result<CurveSample3D, CoreError> {
        let reference = AxisRef {
            id: &axis.id,
            length: axis.length,
            geometries: &axis.geometries,
            shifts: &axis.shifts,
            elevations: &axis.elevations,
            bank_angles: &axis.bank_angles,
            lateral_surface: &axis.lateral_surface,
        };
        self.on_axis(reference, s, forward, before)
    }

    fn offset(
        &self,
        point: &AxisPoint,
        surface: &LateralSurface,
        s: f64,
        profile_s: f64,
    ) -> Result<LaneOffset, CoreError> {
        let offset = active_poly(&self.offsets, profile_s)
            .ok_or_else(|| map_error("Missing lane offset profile"))?;
        let (sin, cos) = point.bank.sin_cos();
        let rate = point.bank_rate;
        let sample = |p: &CubicPoly| {
            let t = p.eval(s);
            let dt = p.deriv(s);
            let ddt = 2. * p.c + 6. * p.d * (s - p.s0);
            let h = surface.sample(s, profile_s, t, dt, ddt);
            // Excess over the horizontal plane. A level lane retains the
            // height and horizontal displacement at its inner boundary.
            LaneOffset {
                d: t * (cos - 1.) - h.h * sin,
                lateral: dt * (cos - 1.) - h.ds * sin - (t * sin + h.h * cos) * rate,
                second: (ddt - t * rate * rate - 2. * h.ds * rate - h.h * point.bank_second) * cos
                    - (h.dss + 2. * dt * rate + t * point.bank_second - h.h * rate * rate) * sin
                    - ddt,
                height: t * sin + h.h * cos,
                slope: dt * sin + h.ds * cos + (t * cos - h.h * sin) * rate,
                roll: point.bank + h.dt.atan(),
            }
        };
        let mut value = sample(offset);
        value.d += offset.eval(s);
        value.lateral += offset.deriv(s);
        value.second += 2. * offset.c + 6. * offset.d * (s - offset.s0);
        value.slope += point.slope;
        for span in &self.level_spans {
            let count = span.partition_point(|p| p[0].s0 <= profile_s);
            if count == 0 {
                continue;
            }
            let [a, b] = span[count - 1].each_ref().map(sample);
            value.d += a.d - b.d;
            value.lateral += a.lateral - b.lateral;
            value.second += a.second - b.second;
            value.slope += a.slope - b.slope;
            value.height += a.height - b.height;
        }
        let (h, dh) = self
            .properties
            .height_and_rate(s - self.section_start, profile_s - self.section_start)
            .map_or((0., 0.), |(v, r)| (0.5 * (v.inner + v.outer), r));
        if self.level {
            value.roll = 0.;
            value.height += h;
            value.slope += dh;
        } else {
            value.d -= h * sin;
            value.lateral -= dh * sin + h * cos * rate;
            value.second -= (2. * dh * rate + h * point.bank_second) * cos - h * rate * rate * sin;
            value.height += h * cos;
            value.slope += dh * cos - h * sin * rate;
        }
        Ok(value)
    }

    fn on_axis(
        &self,
        reference: AxisRef<'_>,
        s: f64,
        forward: bool,
        before: bool,
    ) -> Result<CurveSample3D, CoreError> {
        let reference = if before {
            reference.before(s)
        } else {
            reference
        };
        let point = reference.evaluate(s)?;
        let profile_s = if before { s.next_down() } else { s };
        let LaneOffset {
            d,
            lateral,
            second,
            height,
            slope,
            roll,
        } = self.offset(&point, reference.lateral_surface, s, profile_s)?;
        let width = active_poly(&self.widths, profile_s).map_or(0., |p| p.eval(s));
        // In the moving tangent/normal frame, (axis + d N)' = (speed - d θ') T + d' N.
        let along = point.speed - d * point.omega;
        let norm = along.hypot(lateral);
        let acc_t = point.speed_rate - d * point.omega_rate - 2. * lateral * point.omega;
        let acc_n = along * point.omega + second;
        let direction = if forward { 1. } else { -1. };
        let curvature = direction * (along * acc_n - lateral * acc_t) / norm.powi(3);
        let (sin, cos) = point.heading.sin_cos();
        let mut position = point.position;
        position.x -= sin * d;
        position.y += cos * d;
        position.z += height;
        let heading =
            normalize_angle(point.heading + lateral.atan2(along) + if forward { 0. } else { PI });
        let pitch = -direction * slope.atan2(norm);
        if width < -1e-9
            || norm < 1e-12
            || ![
                position.x, position.y, position.z, heading, pitch, curvature, width,
            ]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(map_error(format!(
                "Invalid lane centerline at road station {s}"
            )));
        }
        Ok(CurveSample3D {
            position,
            heading,
            pitch,
            roll: direction * roll,
            width: width.max(0.),
            curvature,
        })
    }
}

impl RoadSpec {
    pub(crate) fn active_shifts(&self) -> &[ReferenceControl] {
        if self
            .reference_controls
            .iter()
            .any(|p| p.dx != 0. || p.dy != 0.)
        {
            &self.reference_controls
        } else {
            &[]
        }
    }
    fn axis(&self) -> AxisRef<'_> {
        AxisRef {
            id: &self.id,
            length: self.length,
            geometries: &self.geometries,
            shifts: self.active_shifts(),
            elevations: &self.elevations,
            bank_angles: &self.bank_angles,
            lateral_surface: &self.lateral_surface,
        }
    }
    /// Evaluate a line, arc, clothoid or parametric cubic at a road station.
    pub fn eval_reference_line(&self, s: f64) -> Result<CurveSample3D, CoreError> {
        let p = self.axis().evaluate(s)?;
        Ok(CurveSample3D {
            position: p.position,
            heading: normalize_angle(p.heading),
            pitch: -p.slope.atan2(p.speed),
            roll: p.bank,
            width: 0.,
            curvature: p.omega / p.speed,
        })
    }
    /// Station is measured along the road. Direction, grade and curvature follow lane travel.
    pub fn eval_lane_center(
        &self,
        section_index: usize,
        lane_id: i32,
        s: f64,
    ) -> Result<CurveSample3D, CoreError> {
        let path = LanePath::compile(self, 0, section_index, lane_id)?;
        let end = self
            .lane_sections
            .get(section_index + 1)
            .map_or(self.length, |next| next.s);
        let s = checked_station(s, path.section_start, end)?;
        let section = &self.lane_sections[section_index];
        let lane = section
            .left
            .iter()
            .chain(&section.right)
            .find(|lane| lane.id == lane_id)
            .expect("LanePath::compile validated the lane");
        path.on_axis(self.axis(), s, lane.forward(self), s == end)
    }
}
