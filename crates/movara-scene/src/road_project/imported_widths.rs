//! Add a smooth correction to the imported width, retaining its breakpoints,
//! derivatives and exact section seams. The authored polynomials stay untouched.
use super::*;
use std::borrow::Cow;

pub(super) fn apply(layout: &mut Cow<'_, RoadLayout>) -> Result<(), CoreError> {
    if !layout
        .roads
        .iter()
        .flat_map(|r| &r.lane_sections)
        .flat_map(|s| s.left.iter().chain(&s.right))
        .any(|l| !l.width_controls.is_empty())
    {
        return Ok(());
    }
    layout.validate_parameters()?;
    for road in &mut layout.to_mut().roads {
        let mut end = road.length;
        for section in road.lane_sections.iter_mut().rev() {
            let length = end - section.s;
            end = section.s;
            for lane in section.left.iter_mut().chain(&mut section.right) {
                if lane.width_controls.is_empty() {
                    continue;
                }
                if road.reference_controls.is_empty()
                    || road.auto_junctions
                    || !matches!(lane.lane_type.as_str(), "driving" | "sidewalk")
                    || lane.widths.first().is_none_or(|p| p.s0 != 0.)
                {
                    return Err(invalid(
                        "Choose an imported driving lane or sidewalk with a width profile",
                    ));
                }
                lane.widths = adjusted(lane, length)?;
                lane.width_controls.clear();
            }
        }
    }
    Ok(())
}

fn adjusted(lane: &LaneSpec, length: f64) -> Result<Vec<CubicPoly>, CoreError> {
    let mut offsets = vec![[0., 0.]];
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
    offsets.push([length, 0.]);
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
