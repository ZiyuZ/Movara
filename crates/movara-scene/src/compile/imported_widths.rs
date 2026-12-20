//! Add a smooth correction to the imported width, retaining its breakpoints,
//! derivatives and exact section seams. The authored polynomials stay untouched.
use super::*;
use std::borrow::Cow;

/// A one-to-one continuation, addressed from the earlier section.
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct WidthSeam {
    pub section: usize,
    pub lane: i32,
    pub next: i32,
    pub station: f64,
    pub original: f64,
    pub width: Option<f64>,
}

pub fn width_seams(road: &AuthoredRoad) -> Vec<WidthSeam> {
    let mut seams = vec![];
    if road.auto_junctions || !road.has_reference() {
        return seams;
    }
    for (section, pair) in road.lane_sections.windows(2).enumerate() {
        let (a, b) = (&pair[0], &pair[1]);
        if !(0.0..b.s).contains(&a.s) || b.s > road.length || !b.s.is_finite() {
            continue;
        }
        for (from, to) in [(&a.left, &b.left), (&a.right, &b.right)] {
            for l in from {
                if !matches!(l.lane_type.as_str(), "driving" | "sidewalk")
                    || l.widths.first().is_none_or(|w| w.s0 != 0.)
                {
                    continue;
                }
                let Some(next) = to.iter().find(|n| {
                    Some(n.id) == l.successors.unique()
                        && n.predecessors.unique() == Some(l.id)
                        && n.lane_type == l.lane_type
                }) else {
                    continue;
                };
                let Some(base) = next.widths.first().filter(|w| w.s0 == 0.) else {
                    continue;
                };
                let width = section::nominal_width(l, b.s - a.s);
                if !(1.0..=12.).contains(&width)
                    || (base.a - width).abs() > 1e-5
                    || from
                        .iter()
                        .any(|v| v.id != l.id && v.successors.permanent.contains(&next.id))
                    || to
                        .iter()
                        .any(|v| v.id != next.id && v.predecessors.permanent.contains(&l.id))
                {
                    continue;
                }
                seams.push(WidthSeam {
                    section,
                    lane: l.id,
                    next: next.id,
                    station: b.s,
                    original: width,
                    width: l.seam_width,
                });
            }
        }
    }
    seams
}

pub(super) fn apply(layout: &mut Cow<'_, ProjectLayout>) -> Result<(), CoreError> {
    if !layout
        .roads
        .iter()
        .flat_map(|r| &r.lane_sections)
        .flat_map(|s| s.left.iter().chain(&s.right))
        .any(|l| !l.width_controls.is_empty() || l.seam_width.is_some())
    {
        return Ok(());
    }
    layout.validate_authoring()?;
    for road in &mut layout.to_mut().roads {
        let seams = width_seams(road);
        let mut end = road.length;
        let editable = road.has_reference();
        for (index, section) in road.spec.lane_sections.iter_mut().enumerate().rev() {
            let length = end - section.s;
            end = section.s;
            for lane in section.left.iter_mut().chain(&mut section.right) {
                let start = seams
                    .iter()
                    .find(|s| s.section + 1 == index && s.next == lane.id)
                    .and_then(|s| s.width);
                let stop = lane.seam_width.take();
                if let Some(w) = stop
                    && (!(1.0..=12.).contains(&w)
                        || !seams
                            .iter()
                            .any(|s| s.section == index && s.lane == lane.id))
                {
                    return Err(invalid(
                        "Choose a continuous imported seam and a width of 1 to 12 m",
                    ));
                }
                if lane.width_controls.is_empty() && start.is_none() && stop.is_none() {
                    continue;
                }
                if !editable
                    || road.auto_junctions
                    || !matches!(lane.lane_type.as_str(), "driving" | "sidewalk")
                    || lane.widths.first().is_none_or(|p| p.s0 != 0.)
                {
                    return Err(invalid(
                        "Choose an imported driving lane or sidewalk with a width profile",
                    ));
                }
                lane.widths = adjusted(lane, length, start, stop)?;
                lane.width_controls.clear();
            }
        }
    }
    Ok(())
}

fn adjusted(
    lane: &AuthoredLane,
    length: f64,
    start: Option<f64>,
    stop: Option<f64>,
) -> Result<Vec<CubicPoly>, CoreError> {
    let mut offsets = vec![[0., start.map_or(0., |w| w - lane.widths[0].a)]];
    for &[s, w] in &lane.width_controls {
        if !s.is_finite()
            || s - offsets.last().unwrap()[0] < 0.1
            || length - s < 0.1
            || !(1.0..=12.).contains(&w)
        {
            return Err(invalid(
                "Space width points at least 0.1 m from each other and section ends, and use widths of 1 to 12 m",
            ));
        }
        offsets.push([s, w - section::nominal_width(lane, s)]);
    }
    offsets.push([
        length,
        stop.map_or(0., |w| w - section::nominal_width(lane, length)),
    ]);
    let mut result = Vec::new();
    for pair in offsets.windows(2) {
        let [[start, lo], [end, hi]] = [pair[0], pair[1]];
        let delta = CubicPoly {
            s0: start,
            a: lo,
            b: 0.,
            c: 3. * (hi - lo) / (end - start).powi(2),
            d: -2. * (hi - lo) / (end - start).powi(3),
        };
        let first = lane.widths.partition_point(|p| p.s0 <= start) - 1;
        for (i, base) in lane
            .widths
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, p)| p.s0 < end)
        {
            let s0 = base.s0.max(start);
            let stop = lane.widths.get(i + 1).map_or(end, |next| end.min(next.s0));
            let poly = CubicPoly {
                s0,
                a: base.eval(s0) + delta.eval(s0),
                b: base.deriv(s0) + delta.deriv(s0),
                c: base.c + 3. * base.d * (s0 - base.s0) + delta.c + 3. * delta.d * (s0 - start),
                d: base.d + delta.d,
            };
            check_width(poly, stop)?;
            result.push(poly);
        }
    }
    Ok(result)
}

// Check extrema as well as the endpoints. A short imported polynomial can
// dip below zero between two samples even when every control looks valid.
fn check_width(p: CubicPoly, end: f64) -> Result<(), CoreError> {
    let check = |s: f64| {
        let w = p.eval(s);
        if w.is_finite() && w >= -1e-9 {
            Ok(())
        } else {
            Err(invalid(format!(
                "Width becomes negative or invalid near section station {s:.3} m"
            )))
        }
    };
    check(p.s0)?;
    check(end)?;
    let disc = p.c * p.c - 3. * p.d * p.b;
    if disc >= 0. {
        let q = -p.c - disc.sqrt().copysign(p.c);
        for ds in [q / (3. * p.d), p.b / q] {
            if ds > 0. && ds < end - p.s0 {
                check(p.s0 + ds)?;
            }
        }
    }
    Ok(())
}
