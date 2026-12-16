use super::*;
use crate::{LayoutEdit, ProjectAction, RoadProject, straight_street};
use movara_core::{OpenWorldTraffic, RoadNetwork, SidewalkPosition, TrafficFlowConfig};

fn add(
    p: &mut RoadProject,
    a: [f64; 2],
    b: [f64; 2],
    walk: bool,
) -> Result<RoadNetwork, CoreError> {
    let road = straight_street(p.layout().roads.len() as i64 + 1, a, b, walk)?;
    Ok(p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::AddRoad {
            road: Box::new(road),
            index: None,
        }]),
    )?
    .unwrap())
}

#[test]
fn unreachable_exit_does_not_spawn_traffic_in_the_junction() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Dead exit".into());
    add(&mut p, [-80., 0.], [80., 0.], false)?;
    add(&mut p, [0., -80.], [0., 80.], false)?;
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::JunctionTurns {
                id: "auto:1+2".into(),
                prohibited: ["1:0:-1:Through", "2:0:-1:Right", "2:0:1:Left"]
                    .map(String::from)
                    .into(),
            }]),
        )?
        .unwrap();
    let east = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "1@1" && l.key.lane_id == -1)
        .unwrap();
    assert!(east.predecessors.is_empty());
    assert!(!net.entry_lanes.contains(&east.index));
    assert_eq!(net.entry_lanes.len(), 4);
    Ok(())
}

#[test]
fn closing_a_turn_keeps_the_sidewalk_and_survives_history() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Turns".into());
    add(&mut p, [-80., 0.], [80., 0.], true)?;
    add(&mut p, [0., -80.], [0., 80.], true)?;
    let id = p.resolved_layout()?.junctions[0].id.clone();
    let block = |dirs: &[&str]| {
        ProjectAction::Apply(vec![LayoutEdit::JunctionTurns {
            id: id.clone(),
            prohibited: dirs.iter().map(|d| format!("1:0:-1:{d}")).collect(),
        }])
    };
    let net = p.transact(p.base(), block(&["Right"]))?.unwrap();
    let lane = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "1" && l.key.lane_id == -1)
        .unwrap();
    assert_eq!(lane.successors.len(), 2);
    let resolved = p.resolved_layout()?;
    assert_eq!(
        resolved.junctions[0]
            .connections
            .iter()
            .map(|c| c.lane_links.len())
            .sum::<usize>(),
        11
    );
    assert_eq!(net.driving_lanes.len(), 19);
    assert_eq!(net.sidewalk_links.len(), 8);
    assert_eq!(net.crosswalks.len(), 4);
    assert_eq!(net.signalized_junctions.len(), 1);
    assert!(
        p.transact(p.base(), block(&["Through", "Left", "Right"]))
            .is_err()
    );
    assert!(p.transact(p.base(), block(&["Unknown"])).is_err());
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p.compile()?.unwrap().driving_lanes.len(), 19);
    assert_eq!(
        p.transact(p.base(), ProjectAction::Undo)?
            .unwrap()
            .driving_lanes
            .len(),
        20
    );
    assert_eq!(
        p.transact(p.base(), ProjectAction::Redo)?
            .unwrap()
            .driving_lanes
            .len(),
        19
    );
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::RemoveRoad { id: "2".into() }]),
    )?;
    assert_eq!(
        p.transact(p.base(), ProjectAction::Undo)?
            .unwrap()
            .driving_lanes
            .len(),
        19
    );
    Ok(())
}

#[test]
fn shared_endpoint_keeps_the_other_roads_radius_and_controls() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Corner".into());
    add(&mut p, [-90., 0.], [0., 0.], false)?;
    add(&mut p, [0., 0.], [80., 0.], true)?;
    let path = |id: &str, points, radii| {
        ProjectAction::Apply(vec![LayoutEdit::StreetPath {
            tangents: vec![],
            id: id.into(),
            points,
            radii,
        }])
    };
    p.transact(
        p.base(),
        path("2", vec![[0., 0.], [80., 0.], [80., 80.]], vec![Some(18.)]),
    )?;
    p.transact(p.base(), path("1", vec![[-90., 0.], [5., -20.]], vec![]))?;
    let r = &p.layout().roads[1];
    assert_eq!(r.corner_radii, [Some(18.)]);
    assert_eq!(r.control_points, [[5., -20.], [80., 0.], [80., 80.]]);
    assert_eq!(r.junction_crosswalk_width, Some(3.));
    Ok(())
}

#[test]
fn shared_endpoint_reshapes_both_streets_in_one_edit() -> Result<(), CoreError> {
    for front in [false, true] {
        for reverse in [false, true] {
            let mut p = RoadProject::blank("Shared".into());
            let (a, b, c) = ([-90., 0.], [0., 0.], [0., 90.]);
            let (start, end) = if front { (b, a) } else { (a, b) };
            add(&mut p, start, end, false)?;
            let (s, t) = if reverse { (c, b) } else { (b, c) };
            add(&mut p, s, t, true)?;
            let old = p.layout().clone();
            let reshape = |q| {
                ProjectAction::Apply(vec![LayoutEdit::StreetPath {
                    tangents: vec![],
                    id: "1".into(),
                    points: if front { vec![q, a] } else { vec![a, q] },
                    radii: vec![],
                }])
            };
            assert!(p.transact(p.base(), reshape(c)).is_err());
            assert_eq!(p.layout(), &old);
            let q = [15., 10.];
            let net = p.transact(p.base(), reshape(q))?.unwrap();
            assert_eq!(net.driving_lanes.len(), 6);
            let neighbor = &p.layout().roads[1];
            let pos = neighbor
                .eval_reference_line(if reverse { neighbor.length } else { 0. })?
                .position;
            assert!((pos.x - q[0]).hypot(pos.y - q[1]) < 1e-7);
            let moved = p.layout().clone();
            p.transact(p.base(), ProjectAction::Undo)?;
            assert_eq!(p.layout(), &old);
            p.transact(p.base(), ProjectAction::Redo)?;
            assert_eq!(p.layout(), &moved);
        }
    }
    Ok(())
}

#[test]
fn self_crossing_has_two_passages_and_one_junction() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Loop".into());
    add(&mut p, [-80., -80.], [80., 80.], true)?;
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::StreetPath {
                tangents: vec![],
                id: "1".into(),
                points: vec![[-80., -80.], [80., 80.], [-80., 80.], [80., -80.]],
                radii: vec![],
            }]),
        )?
        .unwrap();
    assert_eq!(p.layout().roads.len(), 1);
    assert_eq!(net.junction_centers.len(), 1);
    assert_eq!(net.signalized_junctions.len(), 1);
    assert_eq!(net.crosswalks.len(), 4);
    assert_eq!(net.sidewalk_links.len(), 8);
    let connectors: Vec<_> = net
        .driving_lanes
        .iter()
        .filter(|l| l.is_junction_lane)
        .collect();
    assert_eq!(connectors.len(), 12);
    for lane in connectors {
        assert_eq!(lane.predecessors.len(), 1);
        assert_eq!(lane.successors.len(), 1);
        assert!(lane.length < 40.);
    }
    assert_eq!(
        net.driving_lanes
            .iter()
            .filter(|l| l.successors.len() == 3)
            .count(),
        4
    );
    assert!(
        p.transact(p.base(), ProjectAction::Undo)?
            .unwrap()
            .junction_centers
            .is_empty()
    );
    assert_eq!(
        p.transact(p.base(), ProjectAction::Redo)?
            .unwrap()
            .junction_centers
            .len(),
        1
    );
    Ok(())
}

#[test]
fn crossing_is_one_edit_with_driving_and_walking_connections() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Cross".into());
    let original = add(&mut p, [-80., 0.], [80., 0.], true)?;
    let net = add(&mut p, [0., -80.], [0., 80.], true)?;
    assert_eq!(p.layout().roads.len(), 2);
    assert_eq!(net.junction_centers.len(), 1);
    assert_eq!(net.sidewalk_links.len(), 8);
    assert_eq!(net.crosswalks.len(), 4);
    let yellow = net
        .road_markings
        .iter()
        .filter(|m| m.spec.color == "yellow" && m.spec.kind == "solid")
        .collect::<Vec<_>>();
    assert_eq!(yellow.len(), 4);
    assert!(yellow.iter().all(|m| (m.length - 65.8).abs() < 1e-6));
    assert_eq!(net.signalized_junctions.len(), 1);
    assert_eq!(net.driving_lanes.len(), 20);
    let mut inbound = 0;
    for lane in &net.driving_lanes {
        if lane.is_junction_lane {
            assert_eq!(lane.predecessors.len(), 1);
            assert_eq!(lane.successors.len(), 1);
        } else if !lane.successors.is_empty() {
            inbound += 1;
            assert_eq!(lane.successors.len(), 3);
        }
    }
    assert_eq!(inbound, 4);
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 18,
            target_pedestrian_count: Some(1),
            ..Default::default()
        },
        42,
    )?;
    let point = |sidewalk| SidewalkPosition { sidewalk, s: 3. };
    for i in 1..8 {
        world.pedestrian_route(point(0), point(i))?;
    }
    assert!(
        world
            .vehicles()
            .iter()
            .all(|v| !world.network().driving_lanes[v.lane_index].is_junction_lane)
    );
    let mut entered = false;
    let mut exited = false;
    for _ in 0..2000 {
        world.step(0.02)?;
        for v in world.vehicles() {
            let lane = &world.network().driving_lanes[v.lane_index];
            entered |= lane.is_junction_lane;
            exited |=
                !lane.is_junction_lane && !lane.predecessors.is_empty() && v.s_along_lane > 3.;
        }
    }
    assert!(entered && exited);
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let undone = p.transact(p.base(), ProjectAction::Undo)?.unwrap();
    assert_eq!(undone.driving_lanes.len(), original.driving_lanes.len());
    assert!(undone.crosswalks.is_empty());
    assert!(undone.junction_centers.is_empty());
    assert_eq!(
        p.transact(p.base(), ProjectAction::Redo)?
            .unwrap()
            .crosswalks
            .len(),
        4
    );
    Ok(())
}

#[test]
fn angles_and_tees_have_continuous_paths() -> Result<(), CoreError> {
    for (a, b, legs) in [
        ([-60., -60.], [60., 60.], 4),
        ([0., 0.], [0., 80.], 3),
        ([40., -80.], [0., 0.], 3),
    ] {
        let mut p = RoadProject::blank("Test".into());
        add(&mut p, [-80., 0.], [80., 0.], false)?;
        let net = add(&mut p, a, b, false)?;
        assert_eq!(net.sidewalk_links.len(), legs * 2);
        assert_eq!(net.driving_lanes.len(), legs * (legs + 1));
        assert!(net.crosswalks.is_empty());
        if legs == 4 {
            let j = &net.signalized_junctions[0];
            assert_eq!((j.ns_entrances.len(), j.ew_entrances.len()), (2, 2));
            for light in &net.signals {
                assert_eq!(
                    light.signal_group,
                    net.driving_lanes[light.lane_indices[0]].signal_group
                );
            }
        }
        for l in &net.driving_lanes {
            for &i in &l.successors {
                let a = l.polyline.last().unwrap();
                let b = net.driving_lanes[i].polyline[0];
                assert!((b.x - a.x).hypot(b.y - a.y) < 1e-6);
            }
        }
        for pair in net.sidewalk_links {
            let [a, b] = pair.map(|e| {
                let path = &net.sidewalks[e.path];
                if e.at_end {
                    *path.last().unwrap()
                } else {
                    path[0]
                }
            });
            assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
        }
    }
    Ok(())
}

#[test]
fn joining_keeps_lane_speed_overrides_and_explicit_topology_is_protected() -> Result<(), CoreError>
{
    let mut p = RoadProject::blank("Limits".into());
    add(&mut p, [-60., 0.], [60., 0.], false)?;
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::LaneSpeeds {
            road: "1".into(),
            section: 0,
            lane: -1,
            speeds: vec![
                movara_core::road_layout::LaneSpeed {
                    s_offset: 0.,
                    mps: 8.,
                },
                movara_core::road_layout::LaneSpeed {
                    s_offset: 90.,
                    mps: 12.,
                },
            ],
        }]),
    )?;
    let net = add(&mut p, [0., -60.], [0., 60.], false)?;
    let far = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "1@1" && l.key.lane_id == -1)
        .unwrap();
    assert_eq!(far.speed_limit_at(0.), 8.);
    assert_eq!(far.speed_limit_at(25.), 12.);
    let mut p = RoadProject::blank("Explicit".into());
    let mut explicit = straight_street(1, [-60., 0.], [60., 0.], false)?;
    explicit.auto_junctions = false;
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::AddRoad {
            road: Box::new(explicit),
            index: None,
        }]),
    )?;
    let before = p.clone();
    assert!(add(&mut p, [0., -60.], [0., 60.], false).is_err());
    assert_eq!(before, p);
    Ok(())
}

#[test]
fn multiple_junctions_and_rejected_overlap_are_atomic() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Multiple".into());
    add(&mut p, [0., -60.], [0., 60.], true)?;
    add(&mut p, [60., -60.], [60., 60.], true)?;
    let net = add(&mut p, [-80., 0.], [120., 0.], true)?;
    assert_eq!(net.junction_centers.len(), 2);
    assert_eq!(net.crosswalks.len(), 8);
    let snapshot = p.clone();
    assert!(add(&mut p, [15., -60.], [15., 60.], true).is_err());
    assert!(add(&mut p, [0., -30.], [0., 30.], true).is_err());
    assert_eq!(p, snapshot);
    Ok(())
}
