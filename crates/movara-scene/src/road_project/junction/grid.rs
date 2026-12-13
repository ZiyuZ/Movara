use super::turns::TurnRules;
use super::{
    Control, JunctionSpec, LinkElementType, RoadLinkTarget, RoadSpec, add_connection, control,
    invalid, setback, trim,
};
use movara_core::CoreError;
use movara_core::opendrive::PlanGeometry;
use std::collections::BTreeMap;

struct Cut {
    station: f64,
    radius: f64,
    other: i64,
    junction: String,
}

// A perpendicular road's origin projects onto this axis at the crossing.
pub(super) fn crossing_stations(a: PlanGeometry, b: PlanGeometry) -> Option<[f64; 2]> {
    if (a.hdg - b.hdg).cos().abs() > 1e-10 {
        return None;
    }
    let project =
        |g: PlanGeometry, h: PlanGeometry| (h.x - g.x) * g.hdg.cos() + (h.y - g.y) * g.hdg.sin();
    Some([project(a, b), project(b, a)])
}

pub(in crate::road_project) fn grid(
    sources: BTreeMap<i64, (Option<i64>, RoadSpec)>,
    mut crossings: Vec<(i64, i64)>,
    turns: &TurnRules<'_>,
    roads: &mut Vec<RoadSpec>,
    junctions: &mut Vec<JunctionSpec>,
) -> Result<(), CoreError> {
    crossings.sort_unstable();
    let mut cuts = BTreeMap::<i64, Vec<Cut>>::new();
    for &(a, b) in &crossings {
        let x = sources[&a].1.geometries[0];
        let y = sources[&b].1.geometries[0];
        let Some([s, t]) = crossing_stations(x, y) else {
            return Err(invalid(format!(
                "Grid roads {a} and {b} must cross at a right angle"
            )));
        };
        for (id, other, station) in [(a, b, s), (b, a, t)] {
            cuts.entry(id).or_default().push(Cut {
                station,
                radius: setback(&sources[&other].1),
                other,
                junction: format!("{a}+{b}"),
            });
        }
    }

    // At each cut the two adjoining segments occupy consecutive slots.
    let mut near = BTreeMap::new();
    for (id, (_, road)) in sources {
        let Some(mut stops) = cuts.remove(&id) else {
            roads.push(road);
            continue;
        };
        stops.sort_by(|a, b| a.station.total_cmp(&b.station));
        let mut start = 0.;
        let mut predecessor = None;
        for i in 0..=stops.len() {
            let next = stops.get(i);
            let end = next.map_or(road.length, |cut| cut.station - cut.radius);
            if end - start < 10. - 1e-8 {
                return Err(invalid(format!(
                    "Grid road {id} needs at least 10 m of clear road between junctions and at each end"
                )));
            }
            let mut segment = road.clone();
            trim(&mut segment, start, end);
            if i > 0 {
                segment.id = format!("{id}:{i}");
                segment.predecessor = predecessor.take();
                control(&mut segment, Control::LightAtStart);
            }
            if let Some(cut) = next {
                near.insert((id, cut.other), roads.len());
                let link = RoadLinkTarget {
                    element_type: LinkElementType::Junction,
                    element_id: cut.junction.clone(),
                    contact_point: None,
                };
                segment.successor = Some(link.clone());
                predecessor = Some(link);
                control(&mut segment, Control::LightAtEnd);
                start = cut.station + cut.radius;
            }
            roads.push(segment);
        }
    }

    let mut connectors = Vec::new();
    for (a, b) in crossings {
        let mut junction = JunctionSpec {
            id: format!("{a}+{b}"),
            name: format!("Junction {a} + {b}"),
            connections: vec![],
        };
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
                        add_connection(&mut junction, &mut connectors, from, lane.id, to, lane.id)?;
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
                        add_connection(&mut junction, &mut connectors, from, src, dest, dst)?;
                    }
                }
            }
        }
        junctions.push(junction);
    }
    roads.extend(connectors);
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
