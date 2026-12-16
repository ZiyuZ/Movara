use super::turns::TurnRules;
use super::{
    Control, JunctionSpec, LinkElementType, RoadLinkTarget, RoadSpec, add_connection, control,
    invalid, setback, trim,
};
use crate::road_project::Road;
use movara_core::CoreError;
use movara_core::road_layout::{ContactPoint, PlanGeometry};
use std::collections::BTreeMap;

struct Cut {
    leg: Leg,
    station: f64,
    radius: f64,
    other: i64,
    junction: String,
}

// Allow for positions from single-precision editors on
// rotated blocks and solve the two axes at their actual intersection.
const ANGLE_TOLERANCE: f64 = 1e-5;

pub(super) fn crossing_stations(a: PlanGeometry, b: PlanGeometry) -> Option<[f64; 2]> {
    let dot = (a.hdg - b.hdg).cos();
    if dot.abs() > ANGLE_TOLERANCE {
        return None;
    }
    let project =
        |g: PlanGeometry, h: PlanGeometry| (h.x - g.x) * g.hdg.cos() + (h.y - g.y) * g.hdg.sin();
    let (s, t) = (project(a, b), project(b, a));
    if dot.abs() <= 1e-10 {
        return Some([s, t]);
    }
    let scale = (1. - dot * dot).recip();
    Some([(s + dot * t) * scale, (t + dot * s) * scale])
}

#[derive(Clone, Copy, PartialEq)]
enum Leg {
    Through,
    Signal,
    BranchStart,
    BranchEnd,
}

impl Cut {
    fn attach(&self, road: &mut RoadSpec, start: bool) {
        let link = Some(RoadLinkTarget {
            element_type: LinkElementType::Junction,
            element_id: self.junction.clone(),
            contact_point: None,
        });
        if start {
            road.predecessor = link;
        } else {
            road.successor = link;
        }
        let kind = match self.leg {
            Leg::Through => return,
            Leg::Signal => Control::Light,
            Leg::BranchStart | Leg::BranchEnd => Control::Stop,
        };
        control(road, kind, start);
    }
}

// Snap small endpoint errors in the compiled reference only. The draft retains
// the original axis, direction, signed lanes and station coordinates.
fn branch_leg(main: PlanGeometry, arm: &mut PlanGeometry) -> Option<Leg> {
    let angle = arm.hdg - main.hdg;
    if (angle.cos() * arm.length).abs() > 0.02 {
        return None;
    }
    let (sin, cos) = main.hdg.sin_cos();
    for (leg, offset) in [(Leg::BranchStart, 0.), (Leg::BranchEnd, arm.length)] {
        let dx = arm.x + offset * arm.hdg.cos() - main.x;
        let dy = arm.y + offset * arm.hdg.sin() - main.y;
        if (dy * cos - dx * sin).abs() > 0.02 {
            continue;
        }
        let station = dx * cos + dy * sin;
        arm.hdg = main.hdg + angle.sin().signum() * std::f64::consts::FRAC_PI_2;
        arm.x = main.x + station * cos - offset * arm.hdg.cos();
        arm.y = main.y + station * sin - offset * arm.hdg.sin();
        return Some(leg);
    }
    None
}

// Test source endpoints directly. Rotated rectangles that share an edge
// may be separated by rounding error in the footprint overlap test.
pub(in crate::road_project) fn continuation(a: &Road, b: &Road) -> Option<(i64, i64)> {
    for (from, to) in [(a, b), (b, a)] {
        if (from.end[0] - to.start[0]).hypot(from.end[1] - to.start[1]) <= 1e-7 {
            return Some((from.id, to.id));
        }
    }
    None
}

fn link_segments(from: &mut RoadSpec, to: &mut RoadSpec) -> Result<(), CoreError> {
    let a = from.geometries[0];
    let b = to.geometries[0];
    let dx = a.x + a.length * a.hdg.cos() - b.x;
    let dy = a.y + a.length * a.hdg.sin() - b.y;
    let angle = a.hdg - b.hdg;
    let before = &mut from.lane_sections[0];
    let after = &mut to.lane_sections[0];
    if from.successor.is_some()
        || to.predecessor.is_some()
        || dx.hypot(dy) > 1e-7
        || angle.cos() < 0.
        || angle.sin().abs() > ANGLE_TOLERANCE
        || before.left.len() != after.left.len()
        || before.right.len() != after.right.len()
    {
        return Err(invalid(format!(
            "Roads {} and {} must join end to start with matching headings and lane counts at an open end",
            from.id, to.id
        )));
    }
    from.successor = Some(RoadLinkTarget {
        element_type: LinkElementType::Road,
        element_id: to.id.clone(),
        contact_point: Some(ContactPoint::Start),
    });
    to.predecessor = Some(RoadLinkTarget {
        element_type: LinkElementType::Road,
        element_id: from.id.clone(),
        contact_point: Some(ContactPoint::End),
    });
    for lane in before.left.iter_mut().chain(&mut before.right) {
        lane.successors = (lane.id).into();
    }
    for lane in after.left.iter_mut().chain(&mut after.right) {
        lane.predecessors = (lane.id).into();
    }
    Ok(())
}

pub(in crate::road_project) fn grid(
    mut sources: BTreeMap<i64, (Option<i64>, RoadSpec)>,
    mut crossings: Vec<(i64, i64)>,
    joins: Vec<(i64, i64)>,
    turns: &TurnRules<'_>,
    roads: &mut Vec<RoadSpec>,
    junctions: &mut Vec<JunctionSpec>,
    grid_mode: bool,
) -> Result<(), CoreError> {
    crossings.sort_unstable();
    let mut branches = BTreeMap::new();
    for &(a, b) in &crossings {
        for (id, other) in [(a, b), (b, a)] {
            let main = sources[&other].1.geometries[0];
            let (parent, road) = sources.get_mut(&id).unwrap();
            let leg = branch_leg(main, &mut road.geometries[0]);
            if *parent == Some(other) && leg != Some(Leg::BranchStart) {
                return Err(invalid(format!(
                    "Branch {id} must start on road {other} at a right angle"
                )));
            }
            if let Some(leg) = leg
                && branches.insert((a, b), (id, other, leg)).is_some()
            {
                return Err(invalid(format!(
                    "Roads {a} and {b} cannot meet at two endpoints"
                )));
            }
        }
    }
    let mut cuts = BTreeMap::<i64, Vec<Cut>>::new();
    for &(a, b) in &crossings {
        let x = sources[&a].1.geometries[0];
        let y = sources[&b].1.geometries[0];
        let Some([s, t]) = crossing_stations(x, y) else {
            return Err(invalid(format!(
                "Roads {a} and {b} overlap. Separate them or connect them at a right angle."
            )));
        };
        let junction = if grid_mode {
            format!("{a}+{b}")
        } else {
            branches[&(a, b)].1.to_string()
        };
        for (id, other, station) in [(a, b, s), (b, a, t)] {
            let leg = match branches.get(&(a, b)) {
                Some(&(branch, _, leg)) if branch == id => leg,
                Some(_) => Leg::Through,
                None => Leg::Signal,
            };
            cuts.entry(id).or_default().push(Cut {
                station,
                radius: setback(&sources[&other].1),
                other,
                leg,
                junction: junction.clone(),
            });
        }
        junctions.push(JunctionSpec {
            context: Default::default(),
            direct: false,
            blocked_entries: Default::default(),
            signal_heading: 0.,
            id: junction,
            name: format!("Junction {a} + {b}"),
            connections: vec![],
        });
    }

    // Keep the segment before an interior cut and the sole segment at a
    // terminal cut. The opposite through segment always occupies the next slot.
    let mut near = BTreeMap::new();
    let mut ends = BTreeMap::new();
    for (id, (_, road)) in sources {
        let begin = roads.len();
        let Some(mut stops) = cuts.remove(&id) else {
            ends.insert(id, (begin, begin));
            roads.push(road);
            continue;
        };
        stops.sort_by(|a, b| a.station.total_cmp(&b.station));
        let first = usize::from(stops[0].leg == Leg::BranchStart);
        let last = stops.len() - usize::from(stops.last().unwrap().leg == Leg::BranchEnd);
        for i in first..=last {
            let prev = i.checked_sub(1).map(|n| &stops[n]);
            let next = stops.get(i);
            let start = prev.map_or(0., |cut| cut.station + cut.radius);
            let end = next.map_or(road.length, |cut| cut.station - cut.radius);
            if end - start < 10. - 1e-8 {
                return Err(invalid(format!(
                    "Road {id} needs at least 10 m of clear road between junctions and at each end"
                )));
            }
            let mut segment = road.clone();
            trim(&mut segment, start, end);
            if i > first {
                segment.id = if grid_mode {
                    format!("{id}:{}", i - first)
                } else {
                    format!("{id}:end")
                };
            }
            if let Some(cut) = prev {
                if cut.leg == Leg::BranchStart {
                    near.insert((id, cut.other), roads.len());
                }
                cut.attach(&mut segment, true);
            }
            if let Some(cut) = next {
                near.insert((id, cut.other), roads.len());
                cut.attach(&mut segment, false);
            }
            roads.push(segment);
        }
        ends.insert(id, (begin, roads.len() - 1));
    }
    for (a, b) in joins {
        let [from, to] = roads.get_disjoint_mut([ends[&a].1, ends[&b].0]).unwrap();
        link_segments(from, to)?;
    }

    let mut connectors = Vec::new();
    for ((a, b), junction) in crossings.into_iter().zip(junctions) {
        if let Some(&(branch, main, leg)) = branches.get(&(a, b)) {
            let i = near[&(main, branch)];
            let j = near[&(branch, main)];
            super::connect_tee(
                junction,
                &mut connectors,
                &roads[i],
                &roads[i + 1],
                &roads[j],
                leg == Leg::BranchStart,
            )?;
            continue;
        }
        for (id, cross) in [(a, b), (b, a)] {
            let i = near[&(id, cross)];
            let j = near[&(cross, id)];
            let allows = |lane, turn: &str| {
                turns
                    .get(&(id, cross, lane))
                    .is_none_or(|rule| rule.iter().any(|name| name == turn))
            };
            let angle = roads[j].geometries[0].hdg - roads[i].geometries[0].hdg;
            for (from, to, sign) in [
                (&roads[i], &roads[i + 1], -1),
                (&roads[i + 1], &roads[i], 1),
            ] {
                let section = &from.lane_sections[0];
                let lanes = if sign < 0 {
                    &section.right
                } else {
                    &section.left
                };
                for lane in lanes {
                    if allows(lane.id, "straight") {
                        add_connection(junction, &mut connectors, from, lane.id, to, lane.id)?;
                    }
                }
                // Left turns use the inside lanes, right turns the outside lanes.
                for (dest, out) in [(&roads[j], 1), (&roads[j + 1], -1)] {
                    let left = (angle.sin() > 0.) == (sign == out);
                    let target = &dest.lane_sections[0];
                    let count = if out < 0 {
                        target.right.len()
                    } else {
                        target.left.len()
                    };
                    let src = if left {
                        sign
                    } else {
                        sign * lanes.len() as i32
                    };
                    let dst = if left { out } else { out * count as i32 };
                    if allows(src, if left { "left" } else { "right" }) {
                        add_connection(junction, &mut connectors, from, src, dest, dst)?;
                    }
                }
            }
        }
    }
    if grid_mode {
        roads.extend(connectors);
    } else {
        // Legacy trials seed traffic in lane order, with connectors first.
        connectors.append(roads);
        *roads = connectors;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::road_project::compile_road_project;
    use movara_core::{OpenDriveSession, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig};
    use serde_json::{Value, json};
    use std::collections::{BTreeMap, BTreeSet};

    fn district() -> Vec<Value> {
        vec![
            json!({"id":4,"start":[72,155],"end":[72,-155],"forward":1,"reverse":1}),
            json!({"id":1,"start":[-180,-56],"end":[180,-56],"forward":2,"reverse":1}),
            json!({"id":2,"start":[180,56],"end":[-180,56],"forward":1,"reverse":2}),
            json!({"id":3,"start":[-72,-155],"end":[-72,155],"forward":1,"reverse":1}),
        ]
    }

    fn build(roads: &[Value]) -> Result<RoadNetwork, movara_core::CoreError> {
        compile_road_project(&json!({"version":1,"grid":true,"roads":roads}).to_string())
    }

    #[test]
    fn mixed_junctions_use_only_available_arms_and_keep_their_inbound_controls() {
        let mut roads = vec![
            json!({"id":1,"start":[-140,0],"end":[140,0],"forward":1,"reverse":2}),
            json!({"id":2,"start":[-80,0],"end":[-80,80],"forward":1,"reverse":2,"branch_of":1}),
            json!({"id":3,"start":[0,-80],"end":[0,80],"forward":1,"reverse":1}),
            json!({"id":4,"start":[80,-80],"end":[80,0],"forward":3,"reverse":2}),
        ];
        let net = build(&roads).unwrap();
        let options = crate::road_project::junction_options(
            &json!({"version":1,"grid":true,"roads":roads}).to_string(),
        )
        .unwrap();
        assert_eq!(options.as_array().unwrap().len(), 1);
        assert_eq!(options[0]["roads"], json!([1, 3]));
        roads.reverse();
        assert_eq!(net, build(&roads).unwrap());
        roads[2].as_object_mut().unwrap().remove("branch_of");
        assert_eq!(net, build(&roads).unwrap());
        assert_eq!(net.signalized_junctions.len(), 1);
        assert_eq!(net.signals.len(), 6);
        assert_eq!(net.pavement_marks.len(), 6);
        let mut stopped = BTreeSet::new();
        for sign in net.signals.iter().filter(|s| !s.dynamic) {
            assert_eq!(sign.sign, Some(movara_core::TrafficSign::Stop));
            for &i in &sign.lane_indices {
                let key = &net.driving_lanes[i].key;
                stopped.insert((key.road_id.as_str(), key.lane_id));
            }
        }
        assert_eq!(
            stopped,
            BTreeSet::from([("2", 1), ("2", 2), ("4", -1), ("4", -2), ("4", -3)])
        );
        assert_eq!(net.entry_lanes.len(), 10);
        assert_eq!(net.exit_lanes.len(), 8);
        for lane in &net.driving_lanes {
            for &i in &lane.successors {
                let a = lane.polyline.last().unwrap();
                let b = net.driving_lanes[i].polyline[0];
                assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
            }
        }
    }

    #[test]
    fn branch_can_join_two_roads_and_cross_a_third() {
        let roads = [
            json!({"id":1,"start":[0,-80],"end":[0,80],"forward":1,"reverse":1}),
            json!({"id":2,"start":[-80,-80],"end":[80,-80],"forward":1,"reverse":1}),
            json!({"id":3,"start":[-80,80],"end":[80,80],"forward":1,"reverse":1}),
            json!({"id":4,"start":[-80,0],"end":[80,0],"forward":1,"reverse":1}),
        ];
        let net = build(&roads).unwrap();
        assert_eq!(net.entry_lanes.len(), 6);
        assert_eq!(net.exit_lanes.len(), 6);
        assert_eq!(net.signals.len(), 6);
        assert_eq!(net.signalized_junctions.len(), 1);
        assert_eq!(
            net.driving_lanes
                .iter()
                .filter(|l| l.is_junction_lane)
                .count(),
            24
        );
    }

    #[test]
    fn continuations_link_signed_lanes_between_split_roads_without_extra_entries() {
        let mut roads = vec![
            json!({"id":5,"start":[-160,0],"end":[0,0],"forward":2,"reverse":1}),
            json!({"id":1,"start":[0,0],"end":[160,0],"forward":2,"reverse":1}),
            json!({"id":2,"start":[-80,0],"end":[-80,80],"forward":1,"reverse":1}),
            json!({"id":3,"start":[80,-80],"end":[80,80],"forward":1,"reverse":1}),
        ];
        let net = build(&roads).unwrap();
        roads.reverse();
        assert_eq!(net, build(&roads).unwrap());
        assert_eq!(net.entry_lanes.len(), 6);
        assert_eq!(net.exit_lanes.len(), 6);
        assert_eq!(net.signals.len(), 5);
        for (from, lane, to) in [("5:1", -1, "1"), ("5:1", -2, "1"), ("1", 1, "5:1")] {
            let source = net
                .driving_lanes
                .iter()
                .find(|l| l.key.road_id == from && l.key.lane_id == lane)
                .unwrap();
            assert_eq!(source.successors.len(), 1);
            let target = &net.driving_lanes[source.successors[0]];
            assert_eq!(target.key.road_id, to);
            assert_eq!(target.key.lane_id, lane);
            assert!(!target.successors.is_empty());
        }
    }

    #[test]
    fn rotated_continuations_require_matching_direction_and_lane_layout() {
        let mut roads = [
            json!({"id":1,"start":[-30,-40],"end":[0,0],"forward":2,"reverse":1}),
            json!({"id":2,"start":[0,0],"end":[60,80],"forward":2,"reverse":1}),
        ];
        let net = build(&roads).unwrap();
        assert_eq!(net.entry_lanes.len(), 3);
        assert!(net.signals.is_empty());
        assert!(net.driving_lanes.iter().all(|l| !l.is_junction_lane));
        roads[1]["forward"] = json!(1);
        assert!(build(&roads).is_err());
        roads[1]["forward"] = json!(2);
        roads[1]["end"] = json!([61, 80]);
        assert!(build(&roads).is_err());
        roads[1]["end"] = json!([-60, -80]);
        assert!(build(&roads).is_err());
    }

    #[test]
    fn four_crossings_bind_inbound_lanes_and_preserve_an_isolated_road() {
        let mut roads = district();
        roads.push(json!({"id":5,"start":[300,0],"end":[330,40],"forward":1,"reverse":1}));
        let net = build(&roads).unwrap();
        roads.reverse();
        assert_eq!(net, build(&roads).unwrap());
        assert_eq!(net.entry_lanes.len(), 12);
        assert_eq!(net.exit_lanes.len(), 12);
        assert_eq!(net.signalized_junctions.len(), 4);
        assert_eq!(net.signals.len(), 16);
        assert_eq!(net.pavement_marks.len(), 16);
        assert!(
            net.signalized_junctions
                .iter()
                .all(|j| j.ew_entrances.len() == 3 && j.ns_entrances.len() == 2)
        );
        let mut controlled = BTreeSet::new();
        for light in &net.signals {
            assert!(light.dynamic && light.signal_group.is_some());
            for &i in &light.lane_indices {
                let lane = &net.driving_lanes[i];
                assert!(controlled.insert(i));
                assert_eq!(light.signal_group, lane.signal_group);
                assert!(lane.signal_junction_id.is_some());
            }
        }
        assert_eq!(controlled.len(), 20);
        assert_eq!(
            net.driving_lanes
                .iter()
                .filter(|lane| lane.is_junction_lane)
                .count(),
            4 * (5 + 8)
        );
        for lane in &net.driving_lanes {
            if lane.is_junction_lane {
                assert_eq!((lane.predecessors.len(), lane.successors.len()), (1, 1));
            }
            for &i in &lane.successors {
                let a = lane.polyline.last().unwrap();
                let b = net.driving_lanes[i].polyline[0];
                assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
            }
        }
    }

    #[test]
    fn rotated_crossing_sends_turns_to_matching_edges() {
        use movara_core::ApproachDirection::{East, North, South, West};
        let roads = [
            json!({"id":1,"start":[-80,-80],"end":[80,80],"forward":4,"reverse":3}),
            json!({"id":2,"start":[80,-80],"end":[-80,80],"forward":2,"reverse":1}),
        ];
        let net = build(&roads).unwrap();
        let lanes = &net.driving_lanes;
        let junction = &net.signalized_junctions[0];
        assert_eq!(junction.ns_entrances.len(), 3);
        assert_eq!(junction.ew_entrances.len(), 7);
        for light in &net.signals {
            for &i in &light.lane_indices {
                let lane = &lanes[i];
                assert_eq!(light.signal_group, lane.signal_group);
                let expected = match lane.key.road_id.as_str() {
                    "1" => West,
                    "1:1" => East,
                    "2" => South,
                    "2:1" => North,
                    other => panic!("Unexpected approach {other}"),
                };
                assert_eq!(lane.approach_direction, Some(expected));
            }
        }
        for (src, expected) in [
            (-1, vec![("1:1", -1), ("2:1", -1)]),
            (-2, vec![("1:1", -2)]),
            (-4, vec![("1:1", -4), ("2", 1)]),
            (1, vec![("1", 1), ("2", 1)]),
            (3, vec![("1", 3), ("2:1", -2)]),
        ] {
            let lane = lanes
                .iter()
                .find(|l| {
                    l.key.road_id == if src < 0 { "1" } else { "1:1" } && l.key.lane_id == src
                })
                .unwrap();
            let actual: BTreeSet<_> = lane
                .successors
                .iter()
                .map(|&i| {
                    let key = &lanes[lanes[i].successors[0]].key;
                    (key.road_id.as_str(), key.lane_id)
                })
                .collect();
            assert_eq!(actual, expected.into_iter().collect());
        }
    }

    #[test]
    fn editor_reports_all_options_even_after_restricting_turns() {
        use crate::road_project::junction_options;
        let mut roads = district();
        roads[1]["turns"] = json!([{"cross":3,"lane":-1,"allowed":["left"]}]);
        let result =
            junction_options(&json!({"version":1,"grid":true,"roads":roads}).to_string()).unwrap();
        assert_eq!(result.as_array().unwrap().len(), 4);
        assert_eq!(
            result[0],
            json!({
                "roads":[1,3], "position":[-72.0,-56.0],
                "lanes":[
                    {"road":1,"lane":-1,"options":["left","straight"]},
                    {"road":1,"lane":-2,"options":["straight","right"]},
                    {"road":1,"lane":1,"options":["left","straight","right"]},
                    {"road":3,"lane":-1,"options":["left","straight","right"]},
                    {"road":3,"lane":1,"options":["left","straight","right"]}
                ]
            })
        );
        assert_eq!(
            junction_options(r#"{"version":1,"grid":true,"roads":[]}"#).unwrap(),
            json!([])
        );
    }

    #[test]
    fn turn_rules_bind_one_signed_lane_at_one_crossing() {
        let mut roads = district();
        roads[1]["turns"] = json!([
            {"cross":3,"lane":-1,"allowed":["left"]},
            {"cross":3,"lane":-2,"allowed":["straight"]},
            {"cross":4,"lane":1,"allowed":["right","straight"]}
        ]);
        let net = build(&roads).unwrap();
        roads.reverse();
        assert_eq!(net, build(&roads).unwrap());
        let lanes = &net.driving_lanes;
        for (road, src, expected) in [
            ("1", -1, vec![("3:1", -1)]),
            ("1", -2, vec![("1:1", -2)]),
            ("1:1", -1, vec![("1:2", -1), ("4:1", 1)]),
            ("1:2", 1, vec![("1:1", 1), ("4:1", 1)]),
            ("1:1", 1, vec![("1", 1), ("3", 1), ("3:1", -1)]),
        ] {
            let approach = lanes
                .iter()
                .find(|l| l.key.road_id == road && l.key.lane_id == src)
                .unwrap();
            assert!(approach.signal_group.is_some());
            let actual: BTreeSet<_> = approach
                .successors
                .iter()
                .map(|&i| {
                    assert!(lanes[i].is_junction_lane);
                    let key = &lanes[lanes[i].successors[0]].key;
                    (key.road_id.as_str(), key.lane_id)
                })
                .collect();
            assert_eq!(actual, expected.into_iter().collect(), "{road} lane {src}");
        }
    }

    #[test]
    fn traffic_obeys_turn_only_approaches_without_new_spawn_points() {
        let mut roads = [
            json!({"id":1,"start":[-80,0],"end":[80,0],"forward":1,"reverse":1}),
            json!({"id":2,"start":[0,-80],"end":[0,80],"forward":1,"reverse":1}),
        ];
        roads[0]["turns"] = json!([{"cross":2,"lane":-1,"allowed":["left"]}]);
        roads[1]["turns"] = json!([
            {"cross":1,"lane":1,"allowed":["straight"]},
            {"cross":1,"lane":-1,"allowed":["straight"]}
        ]);
        let net = build(&roads).unwrap();
        assert_eq!(net.entry_lanes.len(), 4);
        let entry = *net
            .entry_lanes
            .iter()
            .find(|&&i| net.driving_lanes[i].key.road_id == "1")
            .unwrap();
        let config = TrafficFlowConfig {
            target_vehicle_count: 4,
            target_cyclist_count: Some(0),
            ..Default::default()
        };
        let mut session = OpenDriveSession::new(OpenWorldTraffic::new(net, config, 2026).unwrap());
        let car = session
            .traffic()
            .vehicles()
            .iter()
            .find(|v| v.lane_index == entry)
            .unwrap()
            .id;
        let mut turned = false;
        for _ in 0..4000 {
            session.step(0.02).unwrap();
            let traffic = session.traffic();
            for v in traffic.vehicles() {
                let lane = &traffic.network().driving_lanes[v.lane_index];
                assert!(!(lane.key.road_id == "1:1" && lane.key.lane_id < 0));
                if v.id == car && lane.successors.is_empty() {
                    assert_eq!(lane.key.road_id, "2:1");
                    turned = true;
                }
            }
        }
        assert!(turned);
    }

    #[test]
    fn rejects_invalid_turn_rules() {
        let valid = json!({"cross":3,"lane":-1,"allowed":["left"]});
        for rules in [
            json!([valid, valid]),
            json!([{"cross":3,"lane":-1,"allowed":[]}]),
            json!([{"cross":3,"lane":-1,"allowed":["left","left"]}]),
            json!([{"cross":3,"lane":-1,"allowed":["uturn"]}]),
            json!([{"cross":3,"lane":-1,"allowed":["right"]}]),
            json!([{"cross":3,"lane":-2,"allowed":["left"]}]),
            json!([{"cross":3,"lane":2,"allowed":["straight"]}]),
            json!([{"cross":3,"lane":0,"allowed":["straight"]}]),
            json!([{"cross":3,"lane":i32::MIN,"allowed":["straight"]}]),
            json!([{"cross":1,"lane":-1,"allowed":["straight"]}]),
            json!([{"cross":2,"lane":-1,"allowed":["straight"]}]),
            json!([{"cross":9,"lane":-1,"allowed":["straight"]}]),
            json!([[3, -1, ["left"]]]),
        ] {
            let mut roads = district();
            roads[1]["turns"] = rules;
            assert!(build(&roads).is_err(), "{}", roads[1]);
        }
        let mut roads = district();
        roads[1]["turns"] = json!([valid]);
        roads[3]["start"] = json!([-72, 0]);
        assert!(build(&roads).is_err());
        assert!(
            compile_road_project(&json!({"version":1,"roads":[roads[1]]}).to_string()).is_err()
        );
    }

    #[test]
    fn vehicles_reach_a_second_junction() {
        let config = TrafficFlowConfig {
            target_vehicle_count: 10,
            target_cyclist_count: Some(0),
            ..Default::default()
        };
        let mut session = OpenDriveSession::new(
            OpenWorldTraffic::new(build(&district()).unwrap(), config, 2026).unwrap(),
        );
        let mut first = BTreeMap::new();
        for _ in 0..4000 {
            session.step(0.02).unwrap();
            let traffic = session.traffic();
            for car in traffic.vehicles() {
                if let Some(j) = traffic.network().driving_lanes[car.lane_index].junction_id
                    && *first.entry(car.id).or_insert(j) != j
                {
                    return;
                }
            }
        }
        panic!("No vehicle reached a second junction");
    }

    #[test]
    fn rejects_ambiguous_or_cramped_grid_intersections() {
        for (field, value) in [
            ("branch_of", json!(1)),
            ("end", json!([71, -155])),
            ("end", json!([72, -60])),
        ] {
            let mut roads = district();
            roads[0][field] = value;
            assert!(build(&roads).is_err());
        }
        let mut roads = district();
        roads[0]["start"] = json!([-55, 155]);
        roads[0]["end"] = json!([-55, -155]);
        assert!(build(&roads).is_err());
    }
}
