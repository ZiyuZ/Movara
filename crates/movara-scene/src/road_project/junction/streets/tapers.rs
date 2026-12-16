//! Cut cross sections at both ends of a taper. The curb moves independently
//! of the paths through the two outermost driving lanes.
use super::*;
use movara_core::road_layout::{LaneTaper, TaperMode};

pub(super) fn validate(road: &RoadSpec) -> Result<(), CoreError> {
    let section = &road.lane_sections[0];
    for side in [&section.left, &section.right] {
        for (i, l) in side.iter().enumerate() {
            for pair in l.tapers.windows(2) {
                let [a, b] = [pair[0], pair[1]];
                if a.wide.max(a.tip) >= b.wide.min(b.tip) || (a.wide < a.tip) == (b.wide < b.tip) {
                    return Err(invalid(
                        "Alternate narrowing and widening in road order without overlap",
                    ));
                }
            }
            for t in &l.tapers {
                if closed(road) || i == 0 || l.lane_type != "driving" {
                    return Err(invalid(
                        "Choose a lane with an inner neighbour on an open street",
                    ));
                }
                let inner = &side[i - 1];
                let (a, b) = (t.wide.min(t.tip), t.wide.max(t.tip));
                if !t.wide.is_finite()
                    || !t.tip.is_finite()
                    || a < 0.
                    || b > road.length
                    || t.wide == 0.
                    || t.wide == road.length
                    || b - a + 1e-7
                        < 2. * (section::nominal_width(l, t.wide)
                            + section::width_at(inner, t.wide))
                {
                    return Err(invalid(
                        "Lengthen the transition and keep both ends inside the street",
                    ));
                }
                let merging = (t.tip > t.wide) == (l.id < 0);
                if merging
                    && t.mode != TaperMode::Shared
                    && !merge_window_open(inner, t.wide, l.id.signum())
                {
                    return Err(invalid("Use a broken divider for an advance merge"));
                }
            }
        }
        // Consecutive sections can remove several outer lanes. Every
        // active lane still needs its inner neighbour at full width.
        for s in side
            .iter()
            .flat_map(|l| &l.tapers)
            .flat_map(|t| [t.tip, t.wide])
        {
            let mut full = true;
            for lane in side.iter().filter(|l| l.lane_type == "driving") {
                let factor = section::width_factor(lane, s);
                if !full && factor > 0. {
                    return Err(invalid(
                        "Change lanes in order from the curb and keep the inner lanes continuous",
                    ));
                }
                full = factor == 1.;
            }
        }
    }
    Ok(())
}

fn merge_window_open(inner: &movara_core::road_layout::LaneSpec, wide: f64, sign: i32) -> bool {
    let other = wide + 20. * f64::from(sign);
    let (lo, hi) = (wide.min(other), wide.max(other));
    inner.road_marks.iter().enumerate().all(|(i, m)| {
        m.s_offset >= hi
            || inner
                .road_marks
                .get(i + 1)
                .is_some_and(|n| n.s_offset <= lo)
            || m.lane_change == "both"
    })
}

pub(super) fn add_cuts(
    road: &RoadSpec,
    cuts: &mut Vec<Cut>,
    reserved: &mut Vec<(f64, f64)>,
) -> Result<(), CoreError> {
    let section = &road.lane_sections[0];
    let mut ranges = Vec::new();
    for t in section
        .left
        .iter()
        .chain(&section.right)
        .flat_map(|l| &l.tapers)
    {
        let range = (t.wide.min(t.tip), t.wide.max(t.tip));
        if ranges.contains(&range) {
            continue;
        }
        if ranges.iter().any(|&(a, b)| a < range.1 && b > range.0) {
            return Err(invalid(
                "Align the two transitions or keep their ranges separate",
            ));
        }
        if reserved.iter().any(|&(a, b)| a < range.1 && b > range.0)
            || road
                .objects
                .iter()
                .any(|w| w.s + w.width / 2. + 0.5 > range.0 && w.s - w.width / 2. - 0.5 < range.1)
        {
            return Err(invalid(
                "Keep transitions clear of junctions and crosswalks",
            ));
        }
        ranges.push(range);
        for at in [range.0, range.1] {
            // The road boundary itself is already a cut. Avoid a zero-length
            // terminal piece when the narrowing reaches a free or joined end.
            if at == 0. || at == road.length {
                continue;
            }
            cuts.push(Cut {
                at,
                visit: 0,
                setback: [0.; 2],
                junction: None,
            });
            reserved.push((at, at));
        }
    }
    Ok(())
}

pub(super) fn shape(
    part: &mut RoadSpec,
    start: f64,
    end: f64,
    curbs: &mut [Option<(i32, i32)>; 2],
) -> Result<(), CoreError> {
    let section = &mut part.lane_sections[0];
    for side in [&mut section.left, &mut section.right] {
        let original = side.len() - usize::from(section::has_walk(side));
        for i in (1..original).rev() {
            let narrow = section::width_factor(&side[i], (end + start) / 2.) == 0.;
            let tapers = std::mem::take(&mut side[i].tapers);
            if tapers.is_empty() {
                continue;
            }
            // Cuts isolate every wedge. Only the local wedge reaches the runtime.
            let Some(t) = tapers
                .iter()
                .find(|t| start == t.wide.min(t.tip) && end == t.wide.max(t.tip))
            else {
                for t in &tapers {
                    if (t.tip > t.wide) == (side[i].id < 0)
                        && t.mode != TaperMode::Shared
                        && (start == t.wide || end == t.wide)
                        && part.length + 1e-7 < 20.
                    {
                        return Err(invalid(
                            "Leave at least 20 m before the transition for lane changes",
                        ));
                    }
                }
                if narrow {
                    curbs[usize::from(side[i].id > 0)] = Some((i as i32, original as i32));
                    section::remove_outer(side, i);
                }
                continue;
            };
            let (wide, tip) = (t.wide, t.tip);
            let local = LaneTaper {
                wide: wide - start,
                tip: tip - start,
                mode: t.mode,
            };
            side[i].widths = local.scaled_widths(&side[i].widths)?;
            side[i].tapers.push(local);
            side[i - 1].road_marks.clear();
            match t.mode {
                TaperMode::Shared => {}
                TaperMode::Inner => side[i].lane_type = "taper".into(),
                TaperMode::Outer => side[i - 1].lane_type = "taper".into(),
            }
        }
    }
    Ok(())
}

// Each end declares its through paths. At a shared merge the two wide
// lanes both target the same narrow lane. The reverse direction fans out.
pub(super) fn link(roads: &mut [RoadSpec], index: usize) {
    let (before, after) = roads.split_at_mut(index);
    let a = before.last_mut().unwrap();
    let b = &mut after[0];
    link_ends(a, false, b, true);
}

pub(super) fn link_ends(a: &mut RoadSpec, front: bool, b: &mut RoadSpec, back: bool) {
    let target = |road: &RoadSpec, start: bool| RoadLinkTarget {
        element_type: LinkElementType::Road,
        element_id: road.id.clone(),
        contact_point: Some(if start {
            ContactPoint::Start
        } else {
            ContactPoint::End
        }),
    };
    let slot = |road: &mut RoadSpec, start: bool, link| {
        if start {
            road.predecessor = Some(link);
        } else {
            road.successor = Some(link);
        }
    };
    slot(a, front, target(b, back));
    slot(b, back, target(a, front));
    let a = &mut a.lane_sections[0];
    let b = &mut b.lane_sections[0];
    let mut sides = [&mut b.left, &mut b.right];
    if front == back {
        sides.reverse();
    }
    for (x, y) in [&mut a.left, &mut a.right].into_iter().zip(sides) {
        let target = |i: usize, n: usize, other: &[movara_core::road_layout::LaneSpec]| {
            let m = other.len() - usize::from(section::has_walk(other));
            if i == n {
                return other.get(m).map(|l| l.id);
            }
            if m == 0 {
                return None;
            }
            let j = if n < m && i + 1 == n && other[i].lane_type == "taper" {
                i + 1
            } else {
                i.min(m - 1)
            };
            Some(other[j].id)
        };
        let connect = |lane: &mut movara_core::road_layout::LaneSpec, start: bool, id| {
            if start {
                lane.predecessor_id = Some(id);
            } else {
                lane.successor_id = Some(id);
            }
        };
        let (n, m) = (
            x.len() - usize::from(section::has_walk(x)),
            y.len() - usize::from(section::has_walk(y)),
        );
        for (i, lane) in x.iter_mut().enumerate() {
            if let Some(id) = target(i, n, y) {
                connect(lane, front, id);
            }
        }
        for (i, lane) in y.iter_mut().enumerate() {
            if let Some(id) = target(i, m, x) {
                connect(lane, back, id);
            }
        }
    }
}
