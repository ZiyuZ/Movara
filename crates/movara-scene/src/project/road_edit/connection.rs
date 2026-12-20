//! Connect the actual endpoint profiles, independent of the drawing direction.
use super::*;

type Profile = [Vec<f64>; 2];
struct End {
    widths: Profile,
    sidewalks: [f64; 2],
    trim: f64,
}

pub(in crate::project) fn connection(
    layout: &ProjectLayout,
    start: Point,
    through: Option<Point>,
    end: Point,
    crossing: bool,
    counts: [usize; 2],
    target: Option<[usize; 2]>,
) -> Result<AuthoredRoad, CoreError> {
    check_counts(counts)?;
    let id = layout
        .roads
        .iter()
        .filter_map(|r| r.id.parse::<i64>().ok())
        .max()
        .unwrap_or(0)
        .max(0)
        .checked_add(1)
        .ok_or_else(|| invalid("No available road ID"))?;
    let mut road = match through {
        Some(p) => crate::curved_road(id, start, p, end, crossing)?,
        None => crate::straight_road(id, start, end, crossing)?,
    };
    let mut levels = [None; 2];
    let mut ends: [Option<End>; 2] = [None, None];

    for other in layout.roads.iter().filter(|r| open(r)) {
        for (side, pos) in [start, end].into_iter().enumerate() {
            let at = if near(pos, point(other, 0.)?) {
                0.
            } else if near(pos, point(other, other.length)?) {
                other.length
            } else {
                continue;
            };
            crate::compile::validate_axis(other)?;
            let flip = (side == 0) == (at == 0.);
            let [_, z, g] = crate::compile::profile::sample(other, at);
            levels[side] = Some((z, if flip { -g } else { g }));
            let (widths, sidewalks) = section::oriented_profile(other, at, flip);
            let a = road
                .eval_reference_line(if side == 0 { 0. } else { road.length })?
                .heading;
            let b = other.eval_reference_line(at)?.heading;
            let d = b - a + if flip { std::f64::consts::PI } else { 0. };
            let trim = section::bend_radius(other, at) * (d / 2.).tan().abs();
            if ends[side]
                .replace(End {
                    widths,
                    sidewalks,
                    trim,
                })
                .is_some()
            {
                return Err(invalid("Select a free road end to connect"));
            }
        }
    }
    // Continue a free end at its existing grade, or blend between two fixed ends.
    if levels.iter().flatten().any(|&(z, g)| z != 0. || g != 0.) {
        let length = road.length;
        let ((a, b), (c, d)) = match levels {
            [Some(start), Some(end)] => (start, end),
            [Some((z, g)), None] => ((z, g), (z + length * g / 100., g)),
            [None, Some((z, g))] => ((z - length * g / 100., g), (z, g)),
            _ => unreachable!(),
        };
        road.elevations = crate::compile::profile::blend(length, a, c, b / 100., d / 100.);
    }
    if let Some(n) = target
        && ends[1].is_none()
    {
        check_counts(n)?;
        let origin = ends[0]
            .as_ref()
            .ok_or_else(|| invalid("Start the transition on a free road end"))?;
        let mut widths = origin.widths.clone();
        for (v, count) in widths.iter_mut().zip(n) {
            v.resize(count, 3.5);
        }
        ends[1] = Some(End {
            widths,
            sidewalks: origin.sidewalks,
            trim: 0.,
        });
    }
    let walks = match &ends {
        [Some(a), Some(b)] => Some((a.sidewalks, b.sidewalks, a.trim, b.trim)),
        [Some(e), None] | [None, Some(e)] => Some((e.sidewalks, e.sidewalks, 0., 0.)),
        _ => None,
    };

    match ends {
        [Some(a), Some(b)] if a.widths != b.widths => {
            if a.widths
                .iter()
                .zip(&b.widths)
                .any(|(x, y)| x.is_empty() != y.is_empty())
            {
                return Err(invalid(
                    "Match traffic directions at both ends. Use a junction to start or end a direction",
                ));
            }
            let hi = road.length - b.trim;
            section::transition(&mut road, &a.widths, &b.widths, a.trim, hi)?;
        }
        other => {
            if let Some(e) = other.into_iter().flatten().next() {
                section::initialise(&mut road, e.widths);
            } else {
                section::resize(&mut road, counts);
            }
        }
    }
    if let Some((mut a, mut b, lo, hi)) = walks {
        for k in 0..2 {
            if a[k] == 0. {
                a[k] = b[k];
            }
            if b[k] == 0. {
                b[k] = a[k];
            }
        }
        let end = road.length - hi;
        section::walk_transition(&mut road, a, b, lo, end)?;
    }
    Ok(road)
}
