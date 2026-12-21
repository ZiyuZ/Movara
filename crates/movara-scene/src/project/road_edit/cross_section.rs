//! Keep the cross section continuous across end-to-end joins.
use super::*;

// Return true for a join that reverses the road's reference direction.
fn reversed_join(ends: [Point; 2], other: &AuthoredRoad) -> Result<Option<bool>, CoreError> {
    let a = point(other, 0.)?;
    let b = point(other, other.length)?;
    Ok(if near(a, ends[0]) || near(b, ends[1]) {
        Some(true)
    } else if near(a, ends[1]) || near(b, ends[0]) {
        Some(false)
    } else {
        None
    })
}

pub(super) fn check_counts(counts: [usize; 2]) -> Result<(), CoreError> {
    if counts == [0, 0] || counts.iter().any(|&n| n > 4) {
        return Err(invalid(
            "Keep at least one driving lane and at most four per direction",
        ));
    }
    Ok(())
}

// A shared end has a one-to-one correspondence of lanes. Follow only
// these ends, never intersecting axes, and swap directions at a reversed join.
fn chain(layout: &ProjectLayout, start: usize) -> Result<BTreeMap<usize, bool>, CoreError> {
    if !layout.roads[start].auto_junctions {
        return Err(invalid("Choose a drawn road"));
    }
    let mut pending = vec![(start, false)];
    let mut visited = BTreeMap::new();
    while let Some((i, next)) = pending.pop() {
        if visited.contains_key(&i) {
            continue;
        }
        visited.insert(i, next);
        let r = &layout.roads[i];
        if open(r) {
            let ends = [point(r, 0.)?, point(r, r.length)?];
            for (j, other) in layout
                .roads
                .iter()
                .enumerate()
                .filter(|(j, o)| !visited.contains_key(j) && open(o))
            {
                if let Some(flip) = reversed_join(ends, other)? {
                    pending.push((j, flip ^ next));
                }
            }
        }
    }
    Ok(visited)
}

pub(in crate::project) fn cycleways(
    layout: &mut ProjectLayout,
    undo: &mut Inverse,
    start: usize,
    widths: [Option<f64>; 2],
    median: bool,
    barrier: bool,
) -> Result<(), CoreError> {
    if widths.iter().flatten().any(|w| !(1.0..=4.).contains(w)) {
        return Err(invalid("Use cycle lane widths of 1 to 4 m"));
    }
    if barrier && widths == [None, None] {
        return Err(invalid("A cycle barrier needs a cycle lane"));
    }
    // Continue cycle lanes across shared endpoints, in the local reference direction.
    for (i, flip) in chain(layout, start)? {
        let road = &mut layout.roads[i];
        if road.roundabout || road.lane_sections.len() != 1 {
            return Err(invalid("Choose a drawn road for cycle lanes"));
        }
        undo.push(HistoryOp::AddRoad {
            road: Box::new(road.clone()),
            index: Some(i),
        });
        undo.push(HistoryOp::RemoveRoad {
            id: road.id.clone(),
        });
        if i == start {
            road.median_guardrail = median;
            road.bike_guardrail = barrier;
        } else if widths == [None, None] {
            road.bike_guardrail = false;
        }
        let mut widths = widths;
        if flip {
            widths.reverse();
        }
        let s = &mut road.lane_sections[0];
        for ((side, sign), width) in [(&mut s.left, 1), (&mut s.right, -1)]
            .into_iter()
            .zip(widths)
        {
            side.retain(|l| l.lane_type != "biking");
            let n = side.len() - usize::from(section::has_walk(side));
            if let Some(width) = width {
                let mut lane = crate::compile::construction::lane(sign * (n as i32 + 1), true);
                lane.lane_type = "biking".into();
                lane.widths[0].a = width;
                side.insert(n, lane);
            }
            if let Some(walk) = side.last_mut().filter(|l| l.lane_type == "sidewalk") {
                walk.id = sign * (n as i32 + 1 + i32::from(width.is_some()));
            }
        }
    }
    Ok(())
}

pub(in crate::project) fn sidewalks(
    layout: &mut ProjectLayout,
    undo: &mut Inverse,
    start: usize,
    widths: [f64; 2],
) -> Result<(), CoreError> {
    if widths.iter().any(|w| !(1.0..=12.).contains(w)) {
        return Err(invalid("Use sidewalk widths of 1 to 12 m"));
    }
    let linked = chain(layout, start)?;
    for (i, flip) in linked {
        let r = &mut layout.roads[i];
        let cross = &mut r.spec.lane_sections[0];
        let mut widths = widths;
        if flip {
            widths.reverse();
        }
        for (side, width) in [&mut cross.right, &mut cross.left].into_iter().zip(widths) {
            let Some(lane) = side.last_mut().filter(|l| l.lane_type == "sidewalk") else {
                continue;
            };
            undo.push(LayoutEdit::LaneWidths {
                road: r.spec.id.clone(),
                lane: lane.id,
                points: section::controls(&lane.widths),
            });
            lane.spec.widths = section::widths(&[[0., width]], r.spec.length)?;
        }
    }
    Ok(())
}

pub(in crate::project) fn resize(
    layout: &mut ProjectLayout,
    undo: &mut Inverse,
    start: usize,
    counts: [usize; 2],
) -> Result<(), CoreError> {
    if layout.roads[start].roundabout {
        crate::compile::roundabout::check_counts(counts)?;
    } else {
        check_counts(counts)?;
    }
    for (i, flip) in chain(layout, start)? {
        let next = if flip { [counts[1], counts[0]] } else { counts };
        let old = section::counts(&layout.roads[i]);
        if old == next {
            continue;
        }
        let road = &mut layout.roads[i];
        if section::has_taper(road) {
            return Err(invalid(
                "Remove the lane transition before resizing the full road",
            ));
        }
        let id = road.id.clone();
        undo.push(HistoryOp::AddRoad {
            road: Box::new(road.clone()),
            index: Some(i),
        });
        undo.push(HistoryOp::RemoveRoad { id: id.clone() });
        section::resize(road, next);
        if road.roundabout && old[0] > 0 && next[0] > old[0] {
            let lanes = &mut road.lane_sections[0].right;
            let outer = lanes[old[0] - 1].widths.clone();
            for lane in &mut lanes[old[0]..next[0]] {
                lane.widths.clone_from(&outer);
            }
        }
    }
    Ok(())
}

// Right-turn permissions follow the physical approach, not the maximum
// number of lanes anywhere on this road. Match both ends and passage numbers
// so a change between two junctions cannot rewrite an unrelated turn.
fn replacement<'a>(old: &Movement, after: &'a [Movement]) -> Option<&'a Movement> {
    let same_turn = |m: &&Movement| {
        m.junction == old.junction
            && m.link.from == old.link.from
            && m.link.to == old.link.to
            && m.link.visits == old.link.visits
            && m.link.lane.signum() == old.link.lane.signum()
            && m.link.target.signum() == old.link.target.signum()
            && m.id.ends_with(":Right")
    };
    let candidates = after.iter().filter(same_turn);
    let rank = candidates
        .clone()
        .map(|m| m.link.lane.unsigned_abs())
        .max()?;
    let mut outer = candidates.filter(|m| m.link.lane.unsigned_abs() == rank);
    // Prefer the original destination. A replacement at a different
    // rank is only safe if the branch has one possible turn.
    let first = outer.next()?;
    if first.link.target == old.link.target
        || (!old.id.contains(":to") && outer.clone().next().is_none())
    {
        return Some(first);
    }
    outer.find(|m| m.link.target == old.link.target)
}

pub(in crate::project) fn restriction_target<'a>(
    old: &Movement,
    after: &'a [Movement],
    existing: &BTreeSet<String>,
) -> Option<&'a Movement> {
    if let Some(same) = after
        .iter()
        .find(|m| m.junction == old.junction && m.id == old.id)
    {
        return Some(same);
    }
    if !old.id.ends_with(":Right") {
        return None;
    }
    replacement(old, after).filter(|m| !existing.contains(&m.id))
}

pub(in crate::project) const DUPLICATE_MOVEMENT: &str = "Two rules use this movement";

pub(in crate::project) fn reconcile_turns(
    source: &RoadProject,
    layout: &ProjectLayout,
    controls: &mut BTreeMap<String, JunctionSettings>,
    undo: &mut Inverse,
    junction_ids: &crate::project::JunctionIds,
) -> Result<Vec<TurnAdjustment>, CoreError> {
    let mut changes = vec![];
    let affected = |id: &String, s: &JunctionSettings| {
        !layout.junctions.iter().any(|j| &j.id == id)
            && source.controls.get(id).is_some_and(|old| {
                (!s.links.is_empty() && s.links == old.links)
                    || (!s.prohibited.is_empty() && s.prohibited == old.prohibited)
            })
    };
    if !controls.iter().any(|(id, s)| affected(id, s)) {
        return Ok(changes);
    }
    let after = automatic_movements(layout, controls, junction_ids)?;
    let before = automatic_movements(&source.layout, &source.controls, &source.junction_ids)?;
    for (id, settings) in controls.iter_mut().filter(|(k, s)| affected(k, s)) {
        let original = &source.controls[id];
        if settings.prohibited == original.prohibited {
            let mut updated = BTreeSet::new();
            for key in &settings.prohibited {
                let error = || {
                    invalid(format!(
                        "Review restricted movement {key} at junction {id} before changing lanes"
                    ))
                };
                let old = before
                    .iter()
                    .find(|m| &m.junction == id && &m.id == key)
                    .ok_or_else(error)?;
                let next =
                    restriction_target(old, &after, &settings.prohibited).ok_or_else(error)?;
                if !updated.insert(next.id.clone()) {
                    return Err(error());
                }
                // Keys name a maneuver, not its physical destination. A wider
                // exit can move a restriction even when its key did not change.
                if old.link != next.link {
                    let junction = id.clone();
                    let previous = old.link.clone();
                    let current = next.link.clone();
                    changes.push(if key.ends_with(":Right") {
                        TurnAdjustment::RightTurnRestriction {
                            junction,
                            previous,
                            current,
                        }
                    } else {
                        TurnAdjustment::RestrictionRemapped {
                            junction,
                            previous,
                            current,
                        }
                    });
                }
            }
            if updated != settings.prohibited {
                undo.push(LayoutEdit::JunctionTurns {
                    id: id.clone(),
                    prohibited: std::mem::replace(&mut settings.prohibited, updated),
                });
            }
        }
        if settings.links == original.links {
            let previous = settings.links.clone();
            for m in after.iter().filter(|m| &m.junction == id) {
                if !settings.links.remove(&m.link) {
                    continue;
                }
                // The same turn may have just inherited a curb restriction.
                // Coalescing it would silently close a manual connection.
                if settings.prohibited.contains(&m.id) {
                    return Err(invalid(DUPLICATE_MOVEMENT));
                }
                changes.push(TurnAdjustment::AutomaticConnection {
                    junction: id.clone(),
                    link: m.link.clone(),
                });
            }
            if settings.links != previous {
                undo.push(LayoutEdit::JunctionMovements {
                    id: id.clone(),
                    links: previous,
                });
            }
        }
    }
    controls.retain(|_, s| *s != JunctionSettings::default());
    Ok(changes)
}
