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
    if counts == [0, 0] || counts.iter().any(|&n| n > crate::MAX_DRIVING_LANES) {
        return Err(invalid(
            "Keep at least one driving lane and at most eight per direction",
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

// A narrow reserve is useful for drainage and clearance, but it cannot
// carry a bicycle. The compiler can also close a wider strip by road type.
fn edge_strip(id: i32, width: f64, automatic: bool) -> crate::model::AuthoredLane {
    let mut lane = crate::compile::construction::lane(id, true);
    lane.lane_type = if automatic && (width < 1. || id.abs() == 1) {
        "shoulder"
    } else {
        "biking"
    }
    .into();
    lane.widths[0].a = width;
    if automatic {
        lane.set_automatic_shoulder();
        // The boundary of the motor lane already carries the edge line.
        lane.road_marks[0].kind = "none".into();
    }
    lane
}

// Insert before an optional footway. Any other outer lane (including
// a manually specified shoulder or separator) owns the space already.
fn missing_edge(side: &[crate::model::AuthoredLane]) -> Option<usize> {
    let n = side.len() - usize::from(section::has_walk(side));
    side[..n]
        .iter()
        .all(|l| l.lane_type == "driving")
        .then_some(n)
}

impl AuthoredRoad {
    pub fn needs_shoulders(&self) -> bool {
        self.auto_junctions
            && self.ramp_anchor.is_none()
            && self.junction_id.is_none()
            && self.lane_sections.len() == 1
            && [&self.lane_sections[0].left, &self.lane_sections[0].right]
                .into_iter()
                .any(|side| missing_edge(side).is_some())
    }
}

pub(in crate::project) fn add_edges(road: &mut AuthoredRoad, widths: [f64; 2]) {
    let ring = road.roundabout;
    let s = &mut road.lane_sections[0];
    for ((side, sign), width) in [(&mut s.left, 1), (&mut s.right, -1)]
        .into_iter()
        .zip(widths)
    {
        let Some(n) = missing_edge(side) else {
            continue;
        };
        // Lane zero is also an outer edge on a one-way street. Keep
        // it clear without creating a contra-flow bicycle route.
        let width = if ring {
            width.min(0.5)
        } else if n == 0 {
            width.min(0.75)
        } else {
            width
        };
        let lane = edge_strip(sign * (n as i32 + 1), width, true);
        if let Some(walk) = side.get_mut(n) {
            walk.id += sign;
        }
        side.insert(n, lane);
    }
}

pub(in crate::project) fn fill_shoulders(
    layout: &mut ProjectLayout,
    undo: &mut Inverse,
    width: f64,
) -> Result<(), CoreError> {
    check_shoulder_width(width)?;
    for i in 0..layout.roads.len() {
        // A completed chain cannot be selected twice.
        if layout.roads[i].needs_shoulders() {
            auto_shoulders(layout, undo, i, width)?;
        }
    }
    Ok(())
}

fn check_shoulder_width(width: f64) -> Result<(), CoreError> {
    if !(0.1..=4.).contains(&width) {
        return Err(invalid("Use a shoulder width of 0.1 to 4 m"));
    }
    Ok(())
}

/// Add only missing strips. The two sides are independent, including
/// at reversed end-to-end joins. Existing widths, buffers, markings
/// and cycle barriers stay untouched.
pub(in crate::project) fn auto_shoulders(
    layout: &mut ProjectLayout,
    undo: &mut Inverse,
    start: usize,
    width: f64,
) -> Result<(), CoreError> {
    check_shoulder_width(width)?;
    let linked = chain(layout, start)?;
    let mut inherited = [None; 2];
    for (&i, &flip) in &linked {
        let road = &layout.roads[i];
        if road.lane_sections.len() != 1 || road.ramp_anchor.is_some() || road.junction_id.is_some()
        {
            return Err(invalid("Choose a local road for automatic shoulders"));
        }
        let s = &road.lane_sections[0];
        for (k, side) in [&s.left, &s.right].into_iter().enumerate() {
            if let Some(lane) = side
                .iter()
                .find(|l| l.lane_type == "biking" || l.automatic_shoulder())
            {
                inherited[k ^ usize::from(flip)] = lane.widths.first().map(|p| p.a);
            }
        }
    }
    for (i, flip) in linked {
        let road = &mut layout.roads[i];
        if !road.needs_shoulders() {
            continue;
        }
        let mut new = road.clone();
        let mut widths = inherited.map(|w| w.unwrap_or(width));
        if flip {
            widths.reverse()
        }
        add_edges(&mut new, widths);
        if new != *road {
            undo.push(HistoryOp::AddRoad {
                road: Box::new(std::mem::replace(road, new)),
                index: Some(i),
            });
            undo.push(HistoryOp::RemoveRoad {
                id: road.id.clone(),
            });
        }
    }
    Ok(())
}

pub(in crate::project) fn cycleways(
    layout: &mut ProjectLayout,
    undo: &mut Inverse,
    start: usize,
    widths: [Option<f64>; 2],
    template: Option<[bool; 2]>,
    median: bool,
    barrier: bool,
) -> Result<(), CoreError> {
    if widths.iter().flatten().any(|w| !(0.1..=4.).contains(w)) {
        return Err(invalid(
            "Use widths up to 4 m and at least 0.1 m for a shoulder or 1 m for a cycle lane",
        ));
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
        for (k, ((side, sign), width)) in [(&mut s.left, 1), (&mut s.right, -1)]
            .into_iter()
            .zip(widths)
            .enumerate()
        {
            // Removing the protected lane also removes its separator.
            let automatic = template.map_or_else(
                || {
                    side.iter().any(|l| l.automatic_shoulder())
                        && (!barrier || width.is_some_and(|w| w < 1.))
                },
                |flags| flags[k ^ usize::from(flip)],
            );
            if !automatic && width.is_some_and(|w| w < 1.) {
                return Err(invalid("Use cycle lane widths of 1 to 4 m"));
            }
            let separated = side.iter().any(|l| l.lane_type == "biking");
            side.retain(|l| {
                l.lane_type != "biking"
                    && !l.automatic_shoulder()
                    && !(separated && width.is_none() && l.lane_type == "border")
            });
            let n = side.len() - usize::from(section::has_walk(side));
            if let Some(width) = width {
                let lane = edge_strip(sign * (n as i32 + 1), width, automatic);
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
            lane.spec.widths = section::widths(&lane.lane_type, &[[0., width]], r.spec.length)?;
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

#[cfg(test)]
mod shoulder_tests {
    use super::*;

    fn street(start: [f64; 2], end: [f64; 2]) -> LayoutEdit {
        LayoutEdit::DrawRoad {
            start,
            end,
            through: None,
            crossing: true,
            counts: [1, 1],
            target: None,
            auto_shoulder: Some(0.),
        }
    }
    fn fill(id: &str) -> LayoutEdit {
        LayoutEdit::AutoShoulders {
            id: id.into(),
            width: 1.8,
        }
    }

    #[test]
    fn drawing_a_one_way_street_reserves_both_edges_with_one_edit() {
        for counts in [[2, 0], [0, 2]] {
            let mut p = RoadProject::blank("One way".into());
            let draw = LayoutEdit::DrawRoad {
                start: [0., 0.],
                end: [120., 0.],
                through: None,
                crossing: false,
                counts,
                target: None,
                auto_shoulder: None,
            };
            let n = p
                .transact(p.base(), ProjectAction::Apply(vec![draw]))
                .unwrap()
                .unwrap();
            let s = p.layout().roads[0].lane_sections[0].clone();
            for (side, count) in [&s.right, &s.left].into_iter().zip(counts) {
                let edge = &side[count];
                assert!(edge.automatic_shoulder());
                assert_eq!(edge.road_marks[0].kind, "none");
                assert_eq!(
                    edge.lane_type,
                    if count == 0 { "shoulder" } else { "biking" }
                );
                assert_eq!(edge.widths[0].a, if count == 0 { 0.75 } else { 1.8 });
                assert_eq!(side[count + 1].lane_type, "sidewalk");
            }
            assert_eq!(
                n.view
                    .road_surfaces
                    .iter()
                    .filter(|s| s.kind == "biking")
                    .count(),
                1
            );
            assert_eq!(
                n.view
                    .road_markings
                    .iter()
                    .filter(|m| m.spec.kind == "solid" && m.spec.color == "white")
                    .count(),
                2
            );
            let xml = p.export_xodr().unwrap().xml;
            assert!(xml.contains("type=\"shoulder\""));
            p.transact(p.base(), ProjectAction::Undo).unwrap();
            assert!(p.layout().roads.is_empty());
            p.transact(p.base(), ProjectAction::Redo).unwrap();
            assert_eq!(p.layout().roads[0].lane_sections[0], s);
        }
    }

    #[test]
    fn thin_edge_strips_can_run_out_without_relaxing_travel_lanes() {
        for kind in ["border", "shoulder"] {
            let knots = [[0., 0.], [18., 0.65], [50., 0.13]];
            let profile = section::widths(kind, &knots, 60.).unwrap();
            assert_eq!(section::controls(&profile), knots);
            assert!((profile[0].eval(9.) - 0.325).abs() < 1e-9);
            assert!(section::widths(kind, &[[0., -0.01]], 60.).is_err());
        }
        for kind in ["driving", "biking", "sidewalk"] {
            assert!(section::widths(kind, &[[0., 3.5], [30., 0.65]], 60.).is_err());
        }
    }

    #[test]
    fn asymmetric_template_and_lane_resize_preserve_width_without_accidental_contraflow() {
        let mut p = RoadProject::blank("Side street".into());
        let items = vec![
            street([0., 0.], [120., 0.]),
            LayoutEdit::RoadCycleways {
                id: "1".into(),
                left: Some(1.6),
                right: Some(0.65),
                automatic: Some([true, true]),
                median_guardrail: false,
                bike_guardrail: false,
            },
        ];
        p.transact(p.base(), ProjectAction::Apply(items)).unwrap();
        for reverse in [0, 1] {
            let edit = LayoutEdit::RoadLanes {
                id: "1".into(),
                forward: 1,
                reverse,
            };
            p.transact(p.base(), ProjectAction::Apply(vec![edit]))
                .unwrap();
            let sec = &p.layout().roads[0].lane_sections[0];
            assert_eq!(sec.left[reverse].widths[0].a, 1.6);
            assert_eq!(
                sec.left[reverse].lane_type,
                if reverse > 0 { "biking" } else { "shoulder" }
            );
            assert_eq!(sec.right[1].widths[0].a, 0.65);
            assert_eq!(sec.right[1].lane_type, "shoulder");
        }
    }

    #[test]
    fn narrow_automatic_strips_only_open_for_cycling_after_widening() {
        let mut p = RoadProject::blank("Drainage".into());
        let edit = |width| LayoutEdit::RoadCycleways {
            id: "1".into(),
            automatic: None,
            left: Some(width),
            right: Some(0.25),
            median_guardrail: false,
            bike_guardrail: false,
        };
        let items = vec![
            street([0., 0.], [120., 0.]),
            LayoutEdit::AutoShoulders {
                id: "1".into(),
                width: 0.45,
            },
        ];
        let n = p
            .transact(p.base(), ProjectAction::Apply(items))
            .unwrap()
            .unwrap();
        assert_eq!(
            n.view
                .road_surfaces
                .iter()
                .filter(|s| s.kind == "shoulder")
                .count(),
            2
        );
        assert!(!n.view.road_surfaces.iter().any(|s| s.kind == "biking"));
        for w in [1.8, 0.35, 2.] {
            let n = p
                .transact(p.base(), ProjectAction::Apply(vec![edit(w)]))
                .unwrap()
                .unwrap();
            assert_eq!(
                n.view
                    .road_surfaces
                    .iter()
                    .filter(|s| s.kind == "biking")
                    .count(),
                usize::from(w >= 1.)
            );
            let section = &p.layout().roads[0].lane_sections[0];
            assert_eq!(section.left.len(), 3);
            assert_eq!(section.right.len(), 3);
            assert_eq!(section.right[1].lane_type, "shoulder");
        }
        let xml = p.export_xodr().unwrap().xml;
        let copy = RoadProject::from_xodr("Drainage", xml).unwrap();
        let section = &copy.layout().roads[0].lane_sections[0];
        assert!(section.right[1].automatic_shoulder());
        assert_eq!(section.right[1].widths[0].a, 0.25);
    }

    #[test]
    fn urban_shoulders_route_through_a_junction_and_survive_exchange() {
        let mut p = RoadProject::blank("Street".into());
        let edits = vec![
            street([-120., 0.], [120., 0.]),
            fill("1"),
            street([0., -120.], [0., 120.]),
            fill("2"),
        ];
        let network = p
            .transact(p.base(), ProjectAction::Apply(edits))
            .unwrap()
            .unwrap();
        let strips = &network.view.road_surfaces;
        assert_eq!(
            strips
                .iter()
                .filter(|s| s.cycle_shoulder == Some(true))
                .count(),
            8
        );
        assert!(
            strips
                .iter()
                .any(|s| s.is_junction_lane && s.kind == "biking")
        );
        let xml = p.export_xodr().unwrap().xml;
        assert!(xml.contains("movara.cycleShoulder"));
        let copy = RoadProject::from_xodr("Street", xml).unwrap();
        assert_eq!(
            copy.layout()
                .roads
                .iter()
                .flat_map(|r| &r.lane_sections)
                .flat_map(|s| s.left.iter().chain(&s.right))
                .filter(|l| l.automatic_shoulder())
                .count(),
            8
        );
        p.transact(p.base(), ProjectAction::Undo).unwrap();
        assert!(p.layout().roads.is_empty());
        p.transact(p.base(), ProjectAction::Redo).unwrap();
        assert_eq!(p.layout().roads.len(), 2);
    }

    #[test]
    fn raising_a_street_closes_only_automatic_strips_to_cycles() {
        let mut p = RoadProject::blank("Deck".into());
        let items = vec![
            street([0., 0.], [120., 0.]),
            fill("1"),
            LayoutEdit::RoadProfile {
                id: "1".into(),
                points: vec![[0., 7., 0.], [120., 7., 0.]],
            },
        ];
        let network = p
            .transact(p.base(), ProjectAction::Apply(items))
            .unwrap()
            .unwrap();
        let strips = &network.view.road_surfaces;
        assert_eq!(strips.iter().filter(|s| s.kind == "shoulder").count(), 2);
        assert!(!strips.iter().any(|s| s.kind == "biking"));
        let restore = LayoutEdit::RoadProfile {
            id: "1".into(),
            points: vec![],
        };
        let n = p
            .transact(p.base(), ProjectAction::Apply(vec![restore]))
            .unwrap()
            .unwrap();
        assert_eq!(
            n.view
                .road_surfaces
                .iter()
                .filter(|s| s.kind == "biking")
                .count(),
            2
        );
    }

    #[test]
    fn backfill_is_one_edit_and_preserves_authored_edges_and_driving_lanes() {
        let mut p = RoadProject::blank("Legacy network".into());
        let items = vec![
            street([0., 0.], [120., 0.]),
            street([240., 0.], [120., 0.]),
            street([0., 90.], [240., 90.]),
            LayoutEdit::RoadCycleways {
                id: "1".into(),
                automatic: None,
                left: Some(2.25),
                right: None,
                median_guardrail: false,
                bike_guardrail: true,
            },
        ];
        p.transact(p.base(), ProjectAction::Apply(items)).unwrap();
        let before = p.layout().roads.clone();
        assert_eq!(before.iter().filter(|r| r.needs_shoulders()).count(), 3);
        let mut imported = before[2].clone();
        imported.auto_junctions = false;
        assert!(!imported.needs_shoulders());
        let edit = || ProjectAction::Apply(vec![LayoutEdit::FillShoulders { width: 1.4 }]);
        p.transact(p.base(), edit()).unwrap();
        let after = p.layout().roads.clone();
        for (old, road) in before.iter().zip(&after) {
            assert!(!road.needs_shoulders());
            assert_eq!(road.geometries, old.geometries);
            let a = &old.lane_sections[0];
            let b = &road.lane_sections[0];
            for (a, b) in [(&a.left, &b.left), (&a.right, &b.right)] {
                assert_eq!(a[0], b[0]);
                if a[1].lane_type == "biking" {
                    assert_eq!(a[1], b[1]);
                    assert_eq!(road.bike_guardrail, old.bike_guardrail);
                } else {
                    assert_eq!(b[1].widths[0].a, 1.4);
                    assert!(b[1].automatic_shoulder());
                }
            }
        }
        // An unchanged batch is rejected without creating an undo entry.
        assert!(p.transact(p.base(), edit()).is_err());
        assert_eq!(p.layout().roads, after);
        p.transact(p.base(), ProjectAction::Undo).unwrap();
        assert_eq!(p.layout().roads, before);
        p.transact(p.base(), ProjectAction::Redo).unwrap();
        assert_eq!(p.layout().roads, after);
    }

    #[test]
    fn circular_lanes_have_inside_and_outside_clearance_and_paved_approaches() {
        for (radius, arms, lanes) in [(20., 4, 1), (30., 5, 2), (12., 3, 1)] {
            let mut p = RoadProject::blank("Island".into());
            let edit = LayoutEdit::CreateRoundabout {
                center: [0., 0.],
                radius,
                width: 3.5,
                arms,
                lanes,
                rotation: 0.,
                length: 50.,
                crossing: true,
            };
            p.transact(p.base(), ProjectAction::Apply(vec![edit]))
                .unwrap();
            let roads = &p.layout().roads;
            assert!(roads.iter().all(|r| !r.needs_shoulders()));
            let ring = &roads[0].lane_sections[0];
            for side in [&ring.left, &ring.right] {
                let edge = side.iter().find(|l| l.automatic_shoulder()).unwrap();
                assert_eq!(edge.lane_type, "shoulder");
                assert_eq!(edge.widths[0].a, 0.5);
            }
            let resize = LayoutEdit::ResizeRoundabout {
                id: roads[0].id.clone(),
                radius: radius + 2.,
                width: Some(3.6),
            };
            p.transact(p.base(), ProjectAction::Apply(vec![resize]))
                .unwrap();
            assert!(p.layout().roads.iter().all(|r| !r.needs_shoulders()));
        }
    }

    #[test]
    fn fill_only_the_missing_side_keep_rail_and_reverse_across_shared_ends() {
        let mut p = RoadProject::blank("Edges".into());
        let items = vec![
            street([0., 0.], [120., 0.]),
            LayoutEdit::RoadCycleways {
                id: "1".into(),
                automatic: None,
                left: Some(2.4),
                right: None,
                median_guardrail: true,
                bike_guardrail: true,
            },
            street([240., 0.], [120., 0.]),
            fill("2"),
            fill("2"),
        ];
        p.transact(p.base(), ProjectAction::Apply(items)).unwrap();
        let a = &p.layout().roads[0];
        let b = &p.layout().roads[1];
        assert!(a.bike_guardrail && a.median_guardrail);
        let x = &a.lane_sections[0];
        let y = &b.lane_sections[0];
        assert_eq!(x.left.len(), 3);
        assert!(!x.left[1].automatic_shoulder());
        assert_eq!(x.left[1].widths[0].a, 2.4);
        assert!(x.right[1].automatic_shoulder());
        assert_eq!(y.right[1].widths[0].a, 2.4);
        assert_eq!(y.left[1].widths[0].a, 1.8);
    }
}
