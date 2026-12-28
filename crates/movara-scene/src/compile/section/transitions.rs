//! Cross-section interpolation and taper slicing shared by edits and road compilation.
use super::*;

use movara_core::road_layout::{LaneTaper, TaperMode};

fn gap(mode: TaperMode) -> f64 {
    if mode == TaperMode::Shared { 10. } else { 20. }
}

/// Opposite sides sharing the same stage count use exactly the same cuts.
pub(crate) fn append_tapers(
    lanes: &mut [AuthoredLane],
    [from, to]: [usize; 2],
    [start, end]: [f64; 2],
    stages: usize,
    mode: TaperMode,
) {
    let spacing = gap(mode);
    let step = ((end - start).abs() + spacing) / stages as f64;
    let direction = (end - start).signum();
    for i in 0..from.abs_diff(to) {
        let a = start + direction * (i as f64 * step);
        let b = if i + 1 == stages {
            end
        } else {
            start + direction * ((i + 1) as f64 * step - spacing)
        };
        let (index, wide, tip) = if from < to {
            (from + i, b, a)
        } else {
            (from - i - 1, a, b)
        };
        let lane = &mut lanes[index];
        lane.tapers.push(LaneTaper { wide, tip, mode });
        lane.tapers
            .sort_by(|a, b| a.wide.min(a.tip).total_cmp(&b.wide.min(b.tip)));
    }
}

// Keep the widths flat across corner trims. On a lane taper use the
// same two stations, so every compiled cut has a horizontal tangent.
pub(crate) fn walk_transition(
    road: &mut AuthoredRoad,
    start: [f64; 2],
    end: [f64; 2],
    lo: f64,
    hi: f64,
) -> Result<(), CoreError> {
    let cross = &mut road.spec.lane_sections[0];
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
        side.last_mut().unwrap().widths = blend_width("sidewalk", x, y, [a, b], road.spec.length)?;
    }
    Ok(())
}

pub(crate) fn transition(
    road: &mut AuthoredRoad,
    start: &[Vec<f64>; 2],
    end: &[Vec<f64>; 2],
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
    initialise(road, wide);
    let section = &mut road.spec.lane_sections[0];
    for ((a, b), lanes) in start
        .iter()
        .zip(end)
        .zip([&mut section.right, &mut section.left])
    {
        for (lane, (&x, &y)) in lanes.iter_mut().zip(a.iter().zip(b)) {
            lane.widths = blend_width(&lane.lane_type, x, y, [from, to], road.spec.length)?;
        }
        append_tapers(
            lanes,
            [a.len(), b.len()],
            [from, to],
            stages,
            TaperMode::Shared,
        );
    }
    Ok(())
}

pub(crate) fn blend_width(
    kind: &str,
    x: f64,
    y: f64,
    [start, end]: [f64; 2],
    length: f64,
) -> Result<Vec<CubicPoly>, CoreError> {
    if (x - y).abs() < 1e-7 {
        return widths(kind, &[[0., x]], length);
    }
    if end - start < 0.1 {
        return Err(invalid("Leave more room for the width transition"));
    }
    if start < 0.1 {
        widths(kind, &[[0., x], [end, y]], length)
    } else {
        widths(kind, &[[0., x], [start, x], [end, y]], length)
    }
}
// A flat narrow piece with no remaining transition owns one fewer lane.
// Move its curb paint and renumber its sidewalk exactly as in compilation.
pub(crate) fn slice_tapers(
    part: &mut AuthoredRoad,
    start: f64,
    end: f64,
) -> Result<[Option<(i32, i32)>; 2], CoreError> {
    let mut curbs = [None; 2];
    let cross = &mut part.lane_sections[0];
    for side in [&mut cross.left, &mut cross.right] {
        let n = side.len() - usize::from(has_walk(side));
        for i in (1..n).rev() {
            let lane = &mut side[i];
            let narrow = width_factor(lane, (start + end) / 2.) == 0.;
            for t in &lane.tapers {
                let (a, b) = (t.tip.min(t.wide), t.tip.max(t.wide));
                if a < end && b > start && (a < start || b > end) {
                    return Err(invalid(
                        "Split on a constant section outside the lane transition",
                    ));
                }
            }
            lane.tapers.retain_mut(|t| {
                if t.tip.max(t.wide) <= start || t.tip.min(t.wide) >= end {
                    return false;
                }
                t.wide -= start;
                t.tip -= start;
                true
            });
            if narrow && lane.tapers.is_empty() {
                curbs[usize::from(lane.id > 0)] = Some((i as i32, n as i32));
                remove_outer(side, i);
            }
        }
    }
    Ok(curbs)
}
