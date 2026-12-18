//! A mandatory lane change spends longitudinal space on the approach.
//! A shared taper instead follows ordinary directed successors.
use movara_core::{CoreError, LaneKey, OpenWorldTraffic, TrafficFlowConfig};
use movara_scene::{LaneLocation, LayoutEdit, ProjectAction, RoadProject, SceneBuild};
use serde_json::json;
use std::collections::BTreeSet;

fn project(count: usize) -> Result<RoadProject, CoreError> {
    let mut p = RoadProject::blank("Merge".into());
    let road = p.draw_street([0., 0.], None, [240., 0.], false, [count, count])?;
    p.transact(p.base(), ProjectAction::Apply(vec![road]))?;
    Ok(p)
}

fn taper(side: i32, mode: &str) -> LayoutEdit {
    let (wide, tip) = if side < 0 { (100, 140) } else { (140, 100) };
    serde_json::from_value(json!({"kind":"street_tapers","road":"1","lane":2*side,
        "tapers":[{"wide":wide,"tip":tip,"mode":mode}]}))
    .unwrap()
}

fn solid(start: f64, end: f64) -> LayoutEdit {
    LayoutEdit::StreetMarkingRange {
        road: "1".into(),
        lane: -1,
        start,
        end,
        pattern: "solid".into(),
        color: "white".into(),
        width: 0.15,
    }
}

fn at(lane_id: i32, station: f64) -> LaneLocation {
    LaneLocation {
        key: LaneKey {
            opposite: false,
            road_id: "1".into(),
            section_index: 0,
            lane_id,
        },
        station,
    }
}

fn build(p: &mut RoadProject, edits: Vec<LayoutEdit>) -> Result<SceneBuild, CoreError> {
    p.transact_build(p.base(), ProjectAction::Apply(edits))
}

#[test]
fn position_queries_use_the_same_change_permissions_as_traffic() -> Result<(), CoreError> {
    let b = project(3)?.build()?;
    for side in [-1, 1] {
        let pos = |rank, s| at(side * rank, if side < 0 { s } else { 240. - s });
        let path = b.motor_path(&pos(1, 40.), &pos(3, 90.))?.unwrap();
        let net = b.network.as_ref().unwrap();
        assert_eq!(path.len(), 3);
        let entry = path[0];
        let route = net
            .motor_routes_from(entry, 40.)?
            .into_iter()
            .find(|r| r.exit == path[2])
            .unwrap();
        assert_eq!(route.lanes, path);
        assert!(b.motor_path(&pos(1, 40.), &pos(3, 63.))?.is_none());
        assert!(b.motor_path(&pos(1, 40.), &pos(1, 39.))?.is_none());
    }
    let b = build(&mut project(2)?, vec![solid(25., 145.)])?;
    assert!(b.motor_path(&at(-1, 30.), &at(-2, 150.))?.is_none());
    assert!(b.motor_path(&at(-1, 30.), &at(-2, 170.))?.is_some());
    Ok(())
}

#[test]
fn no_upstream_teleport_or_late_launch_on_either_side() -> Result<(), CoreError> {
    for side in [-1, 1] {
        for mode in ["inner", "outer"] {
            let b = build(&mut project(2)?, vec![taper(side, mode)])?;
            let source = if mode == "inner" { 2 } else { 1 };
            let target = 3 - source;
            let loc = |lane, s| at(side * lane, if side < 0 { s } else { 240. - s });
            let path = |a, b_end| b.motor_path(&loc(source, a), &loc(target, b_end));
            assert!(path(95., 20.)?.is_none());
            assert!(path(40., 20.)?.is_none());
            assert!(path(40., 51.)?.is_none());
            assert_eq!(path(40., 53.)?.unwrap().len(), 2);
            assert!(b.motor_path(&loc(source, 95.), &loc(1, 180.))?.is_none());
            assert!(b.motor_path(&loc(source, 87.), &loc(1, 180.))?.is_some());
            assert!(
                b.motor_path(&loc(target, 40.), &loc(source, 80.))?
                    .is_none()
            );
        }
    }
    Ok(())
}

#[test]
fn permission_follows_signed_lane_ids_and_rejects_only_the_wrong_direction() -> Result<(), CoreError>
{
    for side in [-1, 1] {
        for mode in ["inner", "outer"] {
            let mut p = project(2)?;
            let section = &p.layout().roads[0].lane_sections[0];
            let mut marks = (if side < 0 {
                &section.right
            } else {
                &section.left
            })[0]
                .road_marks
                .clone();
            let increasing = (side < 0) == (mode == "inner");
            for accepted in [false, true] {
                marks[0].lane_change = if increasing == accepted {
                    "increase"
                } else {
                    "decrease"
                }
                .into();
                let edit = LayoutEdit::BoundaryMarks {
                    road: "1".into(),
                    lane: side,
                    marks: marks.clone(),
                };
                let out = build(&mut p, vec![edit, taper(side, mode)]);
                assert_eq!(out.is_ok(), accepted, "{mode} on {side}: {:?}", out.err());
            }
        }
    }
    Ok(())
}

#[test]
fn solid_islands_separate_full_sweeps_and_a_terminal_solid_moves_the_last_launch()
-> Result<(), CoreError> {
    let b = build(
        &mut project(2)?,
        vec![solid(32., 50.), solid(79., 100.), taper(-1, "inner")],
    )?;
    let windows = b.topology.merge_windows.values().next().unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[1].first_start, 50.);
    let path = |a, b_end| b.motor_path(&at(-2, a), &at(-1, b_end));
    assert!(path(15., 30.)?.is_some());
    assert!(path(25., 55.)?.is_none());
    assert!(path(25., 65.)?.is_some());
    assert!(path(66., 170.)?.is_some());
    assert!(path(67., 170.)?.is_none());
    Ok(())
}

#[test]
fn each_stage_has_its_own_local_approach_and_a_real_loop_can_return_upstream()
-> Result<(), CoreError> {
    let mut p = project(3)?;
    let stages = serde_json::from_value(json!({"kind":"street_lane_count","road":"1",
        "side":-1,"start":80,"end":180,"count":1,"mode":"inner"}))
    .unwrap();
    let b = build(&mut p, vec![stages])?;
    assert_eq!(b.topology.merge_windows.len(), 2);
    assert!(b.motor_path(&at(-3, 30.), &at(-1, 215.))?.is_some());
    // The second approach spans [120,140] on the authored road.
    assert!(b.motor_path(&at(-2, 123.), &at(-1, 215.))?.is_some());
    assert!(b.motor_path(&at(-2, 134.), &at(-1, 215.))?.is_none());
    let mut p = project(1)?;
    build(
        &mut p,
        vec![LayoutEdit::StreetPath {
            tangents: vec![],
            id: "1".into(),
            points: vec![[0., 0.], [120., 0.], [120., 90.], [0., 90.]],
            radii: vec![Some(18.), Some(15.)],
        }],
    )?;
    let b = build(
        &mut p,
        vec![LayoutEdit::ExtendStreet {
            id: "1".into(),
            end: [0., 0.],
        }],
    )?;
    let path = b.motor_path(&at(-1, 80.), &at(-1, 30.))?.unwrap();
    assert!(path.len() >= 2);
    assert_eq!(path.first(), path.last());
    Ok(())
}

#[test]
fn congested_stream_clears_before_a_terminal_solid() -> Result<(), CoreError> {
    let b = build(&mut project(2)?, vec![solid(68., 100.), taper(-1, "inner")])?;
    let source = *b.topology.merge_windows.keys().next().unwrap();
    let mut net = b.network.unwrap();
    net.entry_lanes
        .retain(|&i| net.driving_lanes[i].key.lane_id < 0);
    let mut world = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 14,
            min_spawn_clearance_m: 8.,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    let mut approaching = BTreeSet::new();
    let mut passed = BTreeSet::new();
    for tick in 0..6000 {
        for v in world.vehicles() {
            if v.lane_index == source {
                assert!(v.s_along_lane < 68., "passed solid at {}", v.s_along_lane);
                if tick < 1200 {
                    approaching.insert(v.id);
                }
            }
            if v.pose.position.x > 145. {
                passed.insert(v.id);
            }
        }
        if tick >= 1200 && approaching.is_subset(&passed) {
            break;
        }
        world.step(0.02)?;
    }
    assert!(approaching.len() >= 4);
    assert!(
        approaching.is_subset(&passed),
        "stuck {:?}",
        approaching.difference(&passed).collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn a_single_feasible_launch_can_be_reached_from_upstream() -> Result<(), CoreError> {
    let b = build(&mut project(2)?, vec![solid(0., 88.), taper(-1, "inner")])?;
    let (&source, windows) = b.topology.merge_windows.first_key_value().unwrap();
    assert_eq!(windows[0].first_start, windows[0].last_start);
    let mut net = b.network.unwrap();
    net.entry_lanes = vec![source];
    let mut world = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 1,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    for _ in 0..1500 {
        let v = &world.vehicles()[0];
        if v.lane_index == source && v.lane_change.is_some() {
            assert!(v.s_along_lane >= 88.);
        }
        if v.pose.position.x > 145. {
            return Ok(());
        }
        world.step(0.02)?;
    }
    panic!("stalled at {} m", world.vehicles()[0].s_along_lane);
}

#[test]
fn reverse_and_curved_approaches_use_physical_lane_distance() -> Result<(), CoreError> {
    let mut mark = solid(140., 165.);
    if let LayoutEdit::StreetMarkingRange { lane, .. } = &mut mark {
        *lane = 1;
    }
    let b = build(&mut project(2)?, vec![mark, taper(1, "inner")])?;
    // [140,165) excludes its upper endpoint, including on this reversed piece.
    assert!(b.motor_path(&at(2, 177.), &at(1, 165.))?.is_some());
    assert!(b.motor_path(&at(2, 176.9), &at(1, 120.))?.is_none());

    let mut p = RoadProject::blank("Curved".into());
    let road = p.draw_street([0., 0.], Some([120., -60.]), [240., 0.], false, [2, 0])?;
    build(&mut p, vec![road])?;
    let b = build(&mut p, vec![taper(-1, "inner")])?;
    let net = b.network.as_ref().unwrap();
    let (&source, windows) = b.topology.merge_windows.first_key_value().unwrap();
    let lane = &net.driving_lanes[source];
    let end = lane.road_station(lane.lane_station(88.)? + 12.)?;
    assert!(end < 100. && windows[0].last_start > 88.);
    assert!(b.motor_path(&at(-2, 88.), &at(-1, end - 0.01))?.is_none());
    assert!(b.motor_path(&at(-2, 88.), &at(-1, end + 0.01))?.is_some());
    Ok(())
}
