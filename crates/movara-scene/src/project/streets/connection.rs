//! Connect the actual endpoint profiles, independent of the drawing direction.
use super::transitions::append;
use super::*;
use movara_core::road_layout::TaperMode;

type Profile = [Vec<f64>; 2];
struct End {
    widths: Profile,
    sidewalks: [f64; 2],
    trim: f64,
}

impl RoadProject {
    /// A single attached end inherits its neighbour. Two attached ends define
    /// the cross sections of the new road, including a possible lane transition.
    pub fn draw_street(
        &self,
        start: Point,
        through: Option<Point>,
        end: Point,
        crossing: bool,
        counts: [usize; 2],
    ) -> Result<LayoutEdit, CoreError> {
        self.connection(start, through, end, crossing, counts, None)
    }

    /// Draw one continuous link. When starting on a free endpoint, an explicit
    /// target describes the far end. A snapped destination takes precedence.
    /// Apply the returned edits together so all stages undo in one operation.
    pub fn draw_connection(
        &self,
        start: Point,
        through: Option<Point>,
        end: Point,
        crossing: bool,
        counts: [usize; 2],
        target: Option<[usize; 2]>,
    ) -> Result<Vec<LayoutEdit>, CoreError> {
        Ok(vec![self.connection(
            start, through, end, crossing, counts, target,
        )?])
    }

    fn connection(
        &self,
        start: Point,
        through: Option<Point>,
        end: Point,
        crossing: bool,
        counts: [usize; 2],
        target: Option<[usize; 2]>,
    ) -> Result<LayoutEdit, CoreError> {
        check_counts(counts)?;
        let id = self
            .layout
            .roads
            .iter()
            .filter_map(|r| r.id.parse::<i64>().ok())
            .max()
            .unwrap_or(0)
            .max(0)
            .checked_add(1)
            .ok_or_else(|| invalid("No available road ID"))?;
        let mut road = match through {
            Some(p) => crate::curved_street(id, start, p, end, crossing)?,
            None => crate::straight_street(id, start, end, crossing)?,
        };
        let mut levels = [None; 2];
        let mut ends: [Option<End>; 2] = [None, None];

        for other in self.layout.roads.iter().filter(|r| open(r)) {
            for (side, pos) in [start, end].into_iter().enumerate() {
                let at = if near(pos, point(other, 0.)?) {
                    0.
                } else if near(pos, point(other, other.length)?) {
                    other.length
                } else {
                    continue;
                };
                crate::road_project::validate_axis(other)?;
                let flip = (side == 0) == (at == 0.);
                let [_, z, g] = crate::road_project::profile::sample(other, at);
                levels[side] = Some((z, if flip { -g } else { g }));
                let mut widths = section::profile(other, at);
                let mut sidewalks = section::sidewalks(other, at);
                if flip {
                    widths.reverse();
                    sidewalks.reverse();
                }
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
            road.elevations = crate::road_project::profile::blend(length, a, c, b / 100., d / 100.);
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
                transition(&mut road, &a.widths, &b.widths, a.trim, hi)?;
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
            walk_transition(&mut road, a, b, lo, end)?;
        }
        Ok(LayoutEdit::AddRoad {
            road: Box::new(road),
            index: None,
        })
    }
}

// Keep the widths flat across corner trims. On a lane taper use the
// same two stations, so every compiled cut has a horizontal tangent.
fn walk_transition(
    road: &mut RoadSpec,
    start: [f64; 2],
    end: [f64; 2],
    lo: f64,
    hi: f64,
) -> Result<(), CoreError> {
    let cross = &mut road.lane_sections[0];
    let lead = ((hi - lo) * 0.18).clamp(0., 20.);
    let (a, b) = (lo + lead, hi - lead);
    for ((side, x), y) in [&mut cross.right, &mut cross.left]
        .into_iter()
        .zip(start)
        .zip(end)
    {
        if x == 0. && y == 0. {
            side.pop();
            continue;
        }
        let lane = side.last_mut().unwrap();
        if (x - y).abs() < 1e-7 {
            lane.widths[0].a = x;
            continue;
        }
        if b - a < 0.1 {
            return Err(invalid("Leave more room for the sidewalk transition"));
        }
        let mut points = vec![[0., x]];
        if a >= 0.1 {
            points.push([a, x]);
        }
        points.push([b, y]);
        lane.widths = section::widths(&points, road.length)?;
    }
    Ok(())
}

fn transition(
    road: &mut RoadSpec,
    start: &Profile,
    end: &Profile,
    lo: f64,
    hi: f64,
) -> Result<(), CoreError> {
    let stages = start
        .iter()
        .zip(end)
        .map(|(a, b)| a.len().abs_diff(b.len()))
        .max()
        .unwrap()
        .max(1);
    let mut required = 0_f64;
    for (a, b) in start.iter().zip(end) {
        let wide = if a.len() > b.len() { a } else { b };
        for n in a.len().min(b.len()) + 1..=wide.len() {
            required = required.max(2. * (wide[n - 1] + wide[n - 2]));
        }
    }
    let len = hi - lo;
    let minimum = stages as f64 * required + 10. * (stages - 1) as f64;
    if len + 1e-7 < minimum + 6. {
        return Err(invalid(format!(
            "Leave at least {:.1} m of clear road for this transition",
            minimum + 6.
        )));
    }
    let lead = (len * 0.18 / stages as f64)
        .clamp(3., ((len - minimum) * 0.5).max(3.))
        .min(20.);
    let (from, to) = (lo + lead, hi - lead);
    if to - from < 0.1 {
        return Err(invalid(
            "Move the road ends farther apart for the transition",
        ));
    }
    let wide = std::array::from_fn(|i| {
        if start[i].len() >= end[i].len() {
            start[i].clone()
        } else {
            end[i].clone()
        }
    });
    section::initialise(road, wide);
    let section = &mut road.lane_sections[0];
    for ((a, b), lanes) in start
        .iter()
        .zip(end)
        .zip([&mut section.right, &mut section.left])
    {
        for (lane, (&x, &y)) in lanes.iter_mut().zip(a.iter().zip(b)) {
            if (x - y).abs() > 1e-7 {
                lane.widths = section::widths(&[[0., x], [from, x], [to, y]], road.length)?;
            }
        }
        append(
            lanes,
            [a.len(), b.len()],
            [from, to],
            stages,
            TaperMode::Shared,
        );
    }
    Ok(())
}
