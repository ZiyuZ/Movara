//! Cut cross sections at both ends of a taper. The curb moves independently
//! of the paths through the two outermost driving lanes.
use super::*;
use movara_core::road_layout::TaperMode;

pub(super) fn validate(road: &AuthoredRoad) -> Result<(), CoreError> {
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
                        "Choose a lane with an inner neighbour on an open road",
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
                        "Lengthen the transition and keep both ends inside the road",
                    ));
                }
                // The compiled centerlines and directional lane-change rules
                // determine usable merge windows after cuts and trimming.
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

pub(super) fn add_cuts(
    road: &AuthoredRoad,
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
        // An approach and its receiving arm can have different lane
        // counts. When both ends of the width change are strictly inside
        // the junction, the cut removes the whole transition. Do not
        // create pavement seams in the connector area. Each arm is
        // sliced independently, and the movement solver still requires
        // a legal exit for every incoming lane.
        if cuts.iter().any(|cut| {
            cut.junction.is_some()
                && cut.at - cut.setback[0] < range.0
                && range.1 < cut.at + cut.setback[1]
        }) {
            continue;
        }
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
    part: &mut AuthoredRoad,
    start: f64,
    end: f64,
    curbs: &mut [Option<(i32, i32)>; 2],
) -> Result<(), CoreError> {
    *curbs = section::slice_tapers(part, start, end)?;
    let section = &mut part.lane_sections[0];
    for side in [&mut section.left, &mut section.right] {
        for i in 1..side.len() {
            let Some(local) = side[i].tapers.pop() else {
                continue;
            };
            if !side[i].tapers.is_empty()
                || local.wide.min(local.tip) != 0.
                || local.wide.max(local.tip) != end - start
            {
                return Err(invalid(
                    "A compiled transition must span exactly one road segment",
                ));
            }
            side[i].widths = local.scaled_widths(&side[i].widths)?;
            side[i].taper = Some(local);
            side[i - 1].road_marks.clear();
            match local.mode {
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
pub(super) fn link(roads: &mut [AuthoredRoad], index: usize) {
    let (before, after) = roads.split_at_mut(index);
    let a = before.last_mut().unwrap();
    let b = &mut after[0];
    link_ends(a, false, b, true);
}

pub(super) fn link_ends(a: &mut AuthoredRoad, front: bool, b: &mut AuthoredRoad, back: bool) {
    let target = |road: &AuthoredRoad, start: bool| RoadLinkTarget {
        element_type: LinkElementType::Road,
        element_id: road.id.clone(),
        contact_point: Some(if start {
            ContactPoint::Start
        } else {
            ContactPoint::End
        }),
    };
    let slot = |road: &mut AuthoredRoad, start: bool, link| {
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
        // Lane numbers are local to each section. A border, cycle track
        // or sidewalk outside a vanishing lane shifts one rank at the tip.
        // Count the motor paths separately (including the reserved strip in
        // a forced merge), and match all other lanes within their own type.
        let targets = |from: &[crate::model::AuthoredLane], to: &[crate::model::AuthoredLane]| {
            let motor = |l: &crate::model::AuthoredLane| {
                matches!(l.lane_type.as_str(), "driving" | "taper")
            };
            let n = from.iter().filter(|l| motor(l)).count();
            let paths: Vec<_> = to.iter().filter(|l| motor(l)).collect();
            let mut rank = 0;
            from.iter()
                .enumerate()
                .map(|(i, lane)| {
                    if !motor(lane) {
                        let same = |l: &&crate::model::AuthoredLane| l.lane_type == lane.lane_type;
                        let j = from[..i].iter().filter(same).count();
                        return to.iter().filter(same).nth(j).map(|l| l.id);
                    }
                    let at = rank;
                    rank += 1;
                    let j = if n < paths.len() && rank == n && paths[at].lane_type == "taper" {
                        at + 1
                    } else {
                        at.min(paths.len().checked_sub(1)?)
                    };
                    Some(paths[j].id)
                })
                .collect::<Vec<_>>()
        };
        let connect = |lane: &mut crate::model::AuthoredLane, start: bool, id: i32| {
            if start {
                lane.predecessors = (id).into();
            } else {
                lane.successors = (id).into();
            }
        };
        let xy = targets(x, y);
        let yx = targets(y, x);
        for (lane, dst) in x.iter_mut().zip(xy) {
            if let Some(id) = dst {
                connect(lane, front, id);
            }
        }
        for (lane, dst) in y.iter_mut().zip(yx) {
            if let Some(id) = dst {
                connect(lane, back, id);
            }
        }
    }
}
