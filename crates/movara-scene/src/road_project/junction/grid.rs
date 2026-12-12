use super::{
    Control, JunctionSpec, LinkElementType, RoadLinkTarget, RoadSpec, add_connection, control,
    invalid, setback, trim,
};
use movara_core::CoreError;
use std::collections::BTreeMap;

struct Cut {
    station: f64,
    radius: f64,
    other: i64,
    junction: String,
}

pub(in crate::road_project) fn grid(
    sources: BTreeMap<i64, (Option<i64>, RoadSpec)>,
    mut crossings: Vec<(i64, i64)>,
    roads: &mut Vec<RoadSpec>,
    junctions: &mut Vec<JunctionSpec>,
) -> Result<(), CoreError> {
    crossings.sort_unstable();
    let mut cuts = BTreeMap::<i64, Vec<Cut>>::new();
    for &(a, b) in &crossings {
        let x = sources[&a].1.geometries[0];
        let y = sources[&b].1.geometries[0];
        if (x.hdg - y.hdg).cos().abs() > 1e-10 {
            return Err(invalid(format!(
                "Grid roads {a} and {b} must cross at a right angle"
            )));
        }
        for (id, other, g, h) in [(a, b, x, y), (b, a, y, x)] {
            // The other road's origin projects onto this axis at their intersection.
            cuts.entry(id).or_default().push(Cut {
                station: (h.x - g.x) * g.hdg.cos() + (h.y - g.y) * g.hdg.sin(),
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
        for (i, j) in [
            (near[&(a, b)], near[&(b, a)]),
            (near[&(b, a)], near[&(a, b)]),
        ] {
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
                    add_connection(&mut junction, &mut connectors, from, lane.id, to, lane.id)?;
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
                    add_connection(&mut junction, &mut connectors, from, src, dest, dst)?;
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
