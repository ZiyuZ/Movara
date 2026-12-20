//! Preserve original road stations through junction cuts. Longitudinal
//! polynomials are translated. Shapes instead require interpolation of
//! transverse cubics, potentially with different t breakpoints on each side.
use super::{AuthoredRoad, CoreError, CubicPoly, invalid, slice_polys};
use movara_core::road_layout::{LateralSurface, ShapeSection, SurfaceStrip};

fn translated(p: &CubicPoly, t: f64) -> [f64; 4] {
    [p.eval(t), p.deriv(t), p.c + 3. * p.d * (t - p.s0), p.d]
}

fn shape_at(sections: &[ShapeSection], s: f64) -> Option<ShapeSection> {
    let i = sections.partition_point(|v| v.s <= s);
    let a = sections.get(i.checked_sub(1)?)?;
    let Some(b) = sections.get(i).filter(|_| a.s < s) else {
        return Some(ShapeSection {
            s,
            curves: a.curves.clone(),
        });
    };
    let fraction = (s - a.s) / (b.s - a.s);
    let mut knots = a
        .curves
        .iter()
        .chain(&b.curves)
        .map(|p| p.s0)
        .collect::<Vec<_>>();
    knots.sort_by(f64::total_cmp);
    knots.dedup();
    let curves = knots
        .into_iter()
        .map(|s0| {
            let at = |v: &ShapeSection| {
                v.curves
                    .iter()
                    .rev()
                    .find(|p| p.s0 <= s0)
                    .map_or([0.; 4], |p| translated(p, s0))
            };
            let (lo, hi) = (at(a), at(b));
            let [a, b, c, d] = std::array::from_fn(|i| lo[i] + (hi[i] - lo[i]) * fraction);
            CubicPoly { s0, a, b, c, d }
        })
        .collect();
    Some(ShapeSection { s, curves })
}

fn shapes(sections: &[ShapeSection], start: f64, end: f64) -> Vec<ShapeSection> {
    let mut out = Vec::new();
    out.extend(shape_at(sections, start));
    out.extend(
        sections
            .iter()
            .filter(|v| v.s > start && v.s < end)
            .cloned(),
    );
    if sections.last().is_some_and(|v| end <= v.s) {
        out.extend(shape_at(sections, end));
    }
    for v in &mut out {
        v.s -= start;
    }
    out
}

fn clipped(surface: &LateralSurface, start: f64, end: f64) -> LateralSurface {
    let part = |p: &[CubicPoly]| slice_polys(p, start, end);
    match surface {
        LateralSurface::Flat => LateralSurface::Flat,
        LateralSurface::Shapes(sections) => {
            let records = shapes(sections, start, end);
            if records.is_empty() {
                LateralSurface::Flat
            } else {
                LateralSurface::Shapes(records)
            }
        }
        LateralSurface::Strips { offset, strips } => LateralSurface::Strips {
            offset: part(offset),
            strips: strips
                .iter()
                .map(|strip| {
                    let mut width = part(&strip.width);
                    // A two-strip side always needs an inner width. Before its
                    // first active coefficient the original width evaluates to zero.
                    if width.is_empty() && !strip.width.is_empty() {
                        width.push(CubicPoly {
                            s0: 0.,
                            a: 0.,
                            b: 0.,
                            c: 0.,
                            d: 0.,
                        });
                    }
                    SurfaceStrip {
                        id: strip.id,
                        relative: strip.relative,
                        width,
                        terms: strip.terms.each_ref().map(|p| part(p)),
                    }
                })
                .collect(),
        },
    }
}

pub(crate) fn slice_import(part: &mut AuthoredRoad, source: &AuthoredRoad, start: f64, end: f64) {
    // segment() has already rebased the elevation profile.
    part.bank_angles = slice_polys(&source.bank_angles, start, end);
    part.lane_offsets = slice_polys(&source.lane_offsets, start, end);
    part.lateral_surface = clipped(&source.lateral_surface, start, end);
}

fn zero(p: &CubicPoly) -> bool {
    p.a == 0. && p.b == 0. && p.c == 0. && p.d == 0.
}

// The removed interval must be flat over its full width. A separate value
// at either seam may belong to a retained road and must also agree there.
fn neutral(polys: &[CubicPoly], start: f64, end: f64) -> bool {
    polys.iter().enumerate().all(|(i, p)| {
        let next = polys.get(i + 1).map_or(f64::INFINITY, |q| q.s0);
        if p.s0 > end || next < start {
            true
        } else if next == start || p.s0 == end {
            let at = if next == start { start } else { end };
            p.eval(at).abs() < 1e-9 && p.deriv(at).abs() < 1e-9
        } else {
            zero(p)
        }
    })
}

pub(crate) fn check_level_cut(road: &AuthoredRoad, start: f64, end: f64) -> Result<(), CoreError> {
    if start == end {
        return Ok(());
    } // ordinary lane-section seam
    let absent = |p: &[CubicPoly]| neutral(p, start, end);
    let flat = match &road.lateral_surface {
        LateralSurface::Flat => true,
        LateralSurface::Shapes(sections) => shapes(sections, start, end)
            .iter()
            .all(|v| v.curves.iter().all(zero)),
        LateralSurface::Strips { strips, .. } => {
            strips.iter().all(|v| v.terms.iter().all(|p| absent(p)))
        }
    };
    if !flat || !absent(&road.bank_angles) || !absent(&road.lane_offsets) {
        return Err(invalid(format!(
            "Road {}: the junction needs a level, centered cross section across s={start:.2}..{end:.2} m. Move the crossing clear of the lateral profile",
            road.id
        )));
    }
    Ok(())
}
