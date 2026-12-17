//! End-to-end checks for the three interconnected interchanges, including every ramp.
use movara_core::{
    CoreError, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficModelPreset,
};
use movara_scene::RoadProject;
const SOURCE: &str = include_str!("../../../assets/maps/Interchanges.xodr");

fn project() -> Result<RoadProject, CoreError> {
    RoadProject::from_xodr("Interchange Circuit", SOURCE.into())
}

fn lane(net: &RoadNetwork, road: i32, id: i32) -> usize {
    let road_id = road.to_string();
    net.driving_lanes
        .iter()
        .position(|l| l.key.road_id == road_id && l.key.lane_id == id)
        .unwrap_or_else(|| panic!("missing {road}:{id}"))
}

#[test]
fn contacts_are_continuous_and_levels_stay_disconnected_after_exchange() -> Result<(), CoreError> {
    let p = project()?;
    assert!(p.import_warnings().is_empty());
    let exported = RoadProject::from_xodr("Reopened", p.export_xodr()?.xml)?;
    for scene in [&p, &exported] {
        let layout = scene.layout();
        assert_eq!(layout.roads.len(), 70);
        assert_eq!(
            layout
                .roads
                .iter()
                .map(|r| r.infrastructure.structures.len())
                .sum::<usize>(),
            6
        );
        assert_eq!(layout.junctions.iter().filter(|j| j.direct).count(), 26);
        assert_eq!(layout.junctions.iter().filter(|j| !j.direct).count(), 2);
        let net = scene.compile()?.unwrap();
        assert_eq!(net.entry_lanes.len(), 13);
        assert_eq!(net.exit_lanes.len(), 13);
        assert_eq!(net.driving_lanes.len(), 134);
        assert_eq!(
            net.pavement_marks
                .iter()
                .filter(|m| m.kind == movara_core::road_layout::PavementKind::StopLine)
                .count(),
            6
        );
        assert_eq!(net.signalized_junctions.len(), 2);
        assert_eq!(layout.context.controllers.len(), 2);
        assert!(
            layout
                .junctions
                .iter()
                .filter(|j| !j.direct)
                .all(|j| j.context.controllers.len() == 1)
        );
        for j in &net.signalized_junctions {
            assert_eq!(j.ns_entrances.len() + j.ew_entrances.len(), 7);
            assert!(!j.ns_entrances.is_empty() && !j.ew_entrances.is_empty());
        }
        assert_eq!(net.signals.len(), 6);
        for exit in [50, 51, 53, 55, 61, 63] {
            let idx = lane(&net, exit, -1);
            assert!(
                net.signals
                    .iter()
                    .any(|s| s.dynamic && s.lane_indices.contains(&idx))
            );
        }
        for id in (10..=16)
            .chain(20..=26)
            .chain(30..=34)
            .chain(40..=44)
            .chain(50..=55)
            .chain(90..=91)
        {
            for strip in [-1, -2, -3] {
                lane(&net, id, strip);
            }
        }
        for l in &net.driving_lanes {
            for &idx in &l.successors {
                let next = &net.driving_lanes[idx];
                let a = l.polyline.last().unwrap();
                let b = next.polyline.first().unwrap();
                assert!(
                    (a.x - b.x).hypot(a.y - b.y) < 1e-5 && (a.z - b.z).abs() < 1e-5,
                    "{:?} -> {:?}: {a:?} != {b:?}",
                    l.key,
                    next.key
                );
                assert!(next.predecessors.contains(&l.index));
            }
        }
        // Reference stations of the three bridge decks and the carriageways beneath them.
        for (top, bottom, x, y) in [
            (11, 51, -500., 0.),
            (25, 53, -500., 0.),
            (32, 14, 500., 0.),
            (32, 22, 500., 0.),
            (42, 14, 500., 0.),
            (42, 22, 500., 0.),
            (301, 52, 5., 800.),
            (302, 52, -5., 800.),
            (301, 91, 5., 800.),
            (302, 91, -5., 800.),
        ] {
            let z = |road: i32| {
                let r = layout
                    .roads
                    .iter()
                    .find(|r| r.id == road.to_string())
                    .unwrap();
                let s = match road {
                    301 | 302 => r.infrastructure.structures[0].s + 24.,
                    52 => r.length - 51. + x,
                    91 => 225. - x,
                    _ => r.length / 2.,
                };
                let at = r.eval_reference_line(s).unwrap().position;
                assert!((at.x - x).hypot(at.y - y) < 16.);
                at.z
            };
            assert!((z(top) - z(bottom) - 6.5).abs() < 1e-5);
            for over in net
                .driving_lanes
                .iter()
                .filter(|l| l.key.road_id == top.to_string())
            {
                for under in net
                    .driving_lanes
                    .iter()
                    .filter(|l| l.key.road_id == bottom.to_string())
                {
                    assert!(!over.successors.contains(&under.index));
                    // The trumpet loop leaves road 52 east of the deck before crossing back over it.
                    assert_eq!(
                        under.successors.contains(&over.index),
                        (top, bottom, under.key.lane_id) == (301, 52, -3)
                    );
                    assert!(
                        net.lane_conflicts(over.index)
                            .iter()
                            .all(|c| c.other_lane != under.index),
                        "{top} {bottom} {:?}",
                        net.lane_conflicts(over.index)
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn paint_leaves_every_branch_open_but_protects_the_adjacent_divider() -> Result<(), CoreError> {
    let source = project()?;
    let exported = RoadProject::from_xodr("Reopened", source.export_xodr()?.xml)?;
    for scene in [&source, &exported] {
        let net = scene.compile()?.unwrap();
        let gores = net
            .pavement_marks
            .iter()
            .filter(|m| m.kind == movara_core::road_layout::PavementKind::Gore)
            .collect::<Vec<_>>();
        assert_eq!(gores.len(), 26);
        for paint in gores {
            assert!(paint.lane_index.is_none());
            assert!(paint.contours.len() >= 3);
            assert!(paint.contours.iter().all(|ring| ring.len() == 6));
        }
        assert_eq!(
            net.road_surfaces
                .iter()
                .filter(|s| s.kind == "shoulder")
                .count(),
            100
        );
        let openings = net
            .road_markings
            .iter()
            .filter(|m| m.spec.kind == "none")
            .collect::<Vec<_>>();
        assert_eq!(openings.len(), 52);
        for m in openings {
            assert!(m.length > 15. && m.length < 50.);
            let road = &m.key.road_id;
            if m.key.lane_id == -3 {
                let next = net
                    .road_markings
                    .iter()
                    .find(|other| {
                        other.key.road_id == *road
                            && other.key.lane_id == -2
                            && other.spec.s_offset <= m.spec.s_offset
                            && other.spec.s_offset + other.length
                                >= m.spec.s_offset + m.length - 1e-6
                    })
                    .unwrap_or_else(|| panic!("unprotected branch on {road}"));
                assert_eq!(next.spec.kind, "solid");
                assert_eq!(next.spec.lane_change, "none");
            }
        }
        // The two northern entrances were once painted shut while their lanes were connected.
        for (through, ramp, target) in [(91, 304, 55), (90, 302, 40)] {
            let dest = lane(&net, target, -3);
            for (id, strip, edge) in [(through, -3, -3), (ramp, -1, 0)] {
                assert!(
                    net.driving_lanes[lane(&net, id, strip)]
                        .successors
                        .contains(&dest)
                );
                let last = net
                    .road_markings
                    .iter()
                    .filter(|m| m.key.road_id == id.to_string() && m.key.lane_id == edge)
                    .max_by(|a, b| a.spec.s_offset.total_cmp(&b.spec.s_offset))
                    .unwrap();
                assert_eq!(last.spec.kind, "none");
            }
        }
    }
    Ok(())
}

// Negative road numbers select the median lane before or after a left turn.
fn trace(net: &RoadNetwork, itinerary: &[i32]) -> Result<(), CoreError> {
    let route = itinerary
        .iter()
        .map(|&id| {
            lane(
                net,
                id.abs(),
                match id {
                    10..=44 | 50..=55 | 90 | 91 => -3,
                    _ => -1,
                },
            )
        })
        .collect::<Vec<_>>();
    assert!(net.entry_lanes.contains(&route[0]));
    assert!(net.exit_lanes.contains(route.last().unwrap()));
    let mut map = net.clone();
    map.entry_lanes = vec![route[0]];
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        map,
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::CarlaTm,
            target_vehicle_count: 1,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    let mut who = None;
    let mut index = 0;
    for _ in 0..22000 {
        world.step(0.02)?;
        let Some(v) = world.vehicles().first() else {
            continue;
        };
        assert!(v.accident_contact_id().is_none());
        if let Some(id) = who {
            assert_eq!(v.id, id, "respawned before completing {itinerary:?}");
            if v.lane_index != route[index] {
                index += 1;
                assert_eq!(
                    v.lane_index, route[index],
                    "deviated on {itinerary:?} at {index}"
                );
            }
            if index == route.len() - 1 && v.s_along_lane > 20. {
                return Ok(());
            }
        } else {
            who = Some(v.id);
            assert_eq!(v.lane_index, route[0]);
            world.set_tm_route(v.id, &route[1..])?;
        }
    }
    panic!("stalled on {itinerary:?} at {index}");
}
#[test]
fn drive_all_ramps_and_both_mainline_directions() -> Result<(), CoreError> {
    let net = project()?.compile()?.unwrap();
    for route in [
        &[10, 11, 12, 13, 14, 15, 16][..],
        &[20, 21, 22, 23, 24, 25, 26],
        &[10, 61, 73, 54],
        &[20, 21, 22, 23, 24, 63, 80, -53, 103, -54],
        &[50, 71, 51, 78, 52, 301, 92],
        &[50, 75, 62, 12, 13, 14, 201, 32, 33, 34, 303, 92],
        &[30, 31, 32, 202, 22, 23, 24, 25, 26],
        &[20, 21, 22, 203, 42, 43, 44],
        &[93, 302, 40, 41, 42, 204, 14, 15, 16],
        &[10, 11, 12, 211, 44],
        &[30, 212, 16],
        &[20, 213, 34, 303, 92],
        &[93, 304, 55, 81, 64, 26],
        // Complete circuits in opposite directions, via all three interchanges.
        &[
            50, 75, 62, 12, 13, 14, 201, 32, 33, 34, 91, 55, 77, 53, 72, 54,
        ],
        &[20, 21, 22, 23, 24, 63, 79, 52, 90, 40, 214, 24, 25, 26],
        &[10, 61, 74, -51, 82, 64, 26],
    ] {
        trace(&net, route)?;
    }
    Ok(())
}
#[test]
fn simultaneous_traffic_on_both_levels() -> Result<(), CoreError> {
    let net = project()?.compile()?.unwrap();
    for traffic_model in [TrafficModelPreset::IdmStandard, TrafficModelPreset::CarlaTm] {
        let mut world = OpenWorldTraffic::new_with_clear_junctions(
            net.clone(),
            TrafficFlowConfig {
                traffic_model,
                target_vehicle_count: 18,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )?;
        let mut roads = std::collections::BTreeSet::new();
        for tick in 0..6000 {
            world.step(0.02)?;
            for v in world.vehicles() {
                let id = &net.driving_lanes[v.lane_index].key.road_id;
                roads.insert(id.as_str());
                assert!(
                    v.accident_contact_id().is_none(),
                    "{traffic_model:?} at {tick} road {id} {:?}",
                    v.pose
                );
            }
        }
        for id in ["11", "25", "32", "34", "52", "55", "304"] {
            assert!(roads.contains(id), "{traffic_model:?} did not reach {id}");
        }
        assert!(world.total_despawned() > 0);
    }
    Ok(())
}
