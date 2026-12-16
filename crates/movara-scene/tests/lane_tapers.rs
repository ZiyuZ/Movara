use movara_core::{CoreError, OpenWorldTraffic, RoadNetwork, SidewalkPosition, TrafficFlowConfig};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject, straight_street};
use serde_json::{Value, json};

fn change(p: &mut RoadProject, edits: Value) -> Result<RoadNetwork, CoreError> {
    Ok(p.transact(
        p.base(),
        ProjectAction::Apply(serde_json::from_value(edits).unwrap()),
    )?
    .unwrap())
}
fn taper(lane: i32, wide: f64, tip: f64, mode: &str) -> Value {
    json!({"kind":"street_tapers","road":"1","lane":lane,"tapers":[{"wide":wide,"tip":tip,"mode":mode}]})
}
fn project() -> Result<RoadProject, CoreError> {
    let mut p = RoadProject::blank("Taper".into());
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::AddRoad {
            road: Box::new(straight_street(1, [0., 0.], [240., 0.], true)?),
            index: None,
        }]),
    )?;
    change(
        &mut p,
        json!([{"kind":"street_lanes","id":"1","forward":2,"reverse":2}]),
    )?;
    Ok(p)
}
fn index(net: &RoadNetwork, road: &str, lane: i32) -> usize {
    net.driving_lanes
        .iter()
        .position(|l| l.key.road_id == road && l.key.lane_id == lane)
        .unwrap()
}
fn check_seams(net: &RoadNetwork) -> Result<(), CoreError> {
    for lane in &net.driving_lanes {
        for &to in &lane.successors {
            let a = net.sample_lane_geometry(lane.index, lane.length)?;
            let b = net.sample_lane_geometry(to, 0.)?;
            assert!(
                (a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 1e-6,
                "{:?} to {:?}",
                lane.key,
                net.driving_lanes[to].key
            );
            assert!((a.heading - b.heading).cos() > 0.999999);
            assert!((a.width - b.width).abs() < 1e-6);
        }
    }
    Ok(())
}

#[test]
fn tapered_routes_in_both_directions() -> Result<(), CoreError> {
    for mode in ["shared", "inner", "outer"] {
        for (wide, tip) in [(100., 140.), (140., 100.)] {
            let mut p = project()?;
            let initial = p.layout().clone();
            let net = change(
                &mut p,
                json!([taper(-2, wide, tip, mode), taper(2, wide, tip, mode)]),
            )?;
            assert_eq!(net.entry_lanes.len(), 3);
            assert_eq!(net.exit_lanes.len(), 3);
            assert_eq!(net.sidewalk_links.len(), 4);
            assert!(net.junction_centers.is_empty());
            assert!(net.signals.is_empty());
            let (wide_id, narrow_id, sign) = if wide < tip {
                ("1", "1@2", -1)
            } else {
                ("1@2", "1", 1)
            };
            let build = p.build()?;
            let location = |rank, station| movara_scene::LaneLocation {
                key: movara_core::LaneKey {
                    opposite: false,
                    road_id: "1".into(),
                    section_index: 0,
                    lane_id: sign * rank,
                },
                station,
            };
            let (a, b) = if sign < 0 { (30., 185.) } else { (185., 30.) };
            let walk = location(3, b);
            let sidewalk = build.topology.at(&walk).next().unwrap();
            assert!(sidewalk.walk.is_some());
            assert_eq!(sidewalk.inner.lane_id, 2 * sign);
            assert_eq!(sidewalk.physical.lane_id, 2 * sign);
            assert!(build.topology.at(&location(2, tip)).next().is_none());
            assert!(build.motor_path(&location(2, a), &location(2, b)).is_err());
            for rank in [1, 2] {
                let path = build
                    .motor_path(&location(rank, a), &location(1, b))?
                    .unwrap();
                assert_eq!(path[0], index(&net, wide_id, sign * rank));
                assert_eq!(path.last(), Some(&index(&net, narrow_id, sign)));
            }
            let joined = &net.driving_lanes[index(&net, narrow_id, sign)];
            let splitting = &net.driving_lanes[index(&net, narrow_id, -sign)];
            let n = if mode == "shared" { 2 } else { 1 };
            assert_eq!(joined.predecessors.len(), n);
            assert_eq!(splitting.successors.len(), n);
            for rank in [1, 2] {
                let i = index(&net, wide_id, sign * rank);
                let l = &net.driving_lanes[i];
                let ends = mode == "inner" && rank == 2 || mode == "outer" && rank == 1;
                assert_eq!(l.successors.is_empty(), ends);
                if ends {
                    assert_eq!(l.merge_into, Some(index(&net, wide_id, sign * (3 - rank))));
                    assert!(!net.exit_lanes.contains(&i));
                }
            }
            check_seams(&net)?;
            let world = OpenWorldTraffic::new_with_clear_junctions(
                net,
                TrafficFlowConfig {
                    target_vehicle_count: 0,
                    target_pedestrian_count: Some(0),
                    ..Default::default()
                },
                42,
            )?;
            let point = |sidewalk| SidewalkPosition { sidewalk, s: 3. };
            world.pedestrian_route(point(0), point(4))?;
            world.pedestrian_route(point(1), point(5))?;
            let mut saved: RoadProject =
                serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
            saved.transact(saved.base(), ProjectAction::Undo)?;
            assert_eq!(saved.layout(), &initial);
            saved.transact(saved.base(), ProjectAction::Redo)?;
            assert_eq!(saved.layout(), p.layout());
        }
    }
    Ok(())
}

#[test]
fn vehicles_use_both_approaches_without_exiting_mid_street() -> Result<(), CoreError> {
    use movara_core::TrafficModelPreset::*;
    for traffic_model in [
        IdmStandard,
        IdmCautious,
        IdmAggressive,
        Krauss,
        Gipps,
        CarlaTm,
        MovaraNative,
    ] {
        for mode in ["shared", "inner", "outer"] {
            let mut p = project()?;
            let net = change(&mut p, json!([taper(-2, 100., 140., mode)]))?;
            let mut world = OpenWorldTraffic::new_with_clear_junctions(
                net,
                TrafficFlowConfig {
                    traffic_model,
                    target_vehicle_count: 4,
                    target_pedestrian_count: Some(0),
                    target_cyclist_count: Some(0),
                    ..Default::default()
                },
                42,
            )?;
            let starts = world
                .vehicles()
                .iter()
                .filter(|v| v.pose.position.x < 20.)
                .map(|v| v.id)
                .collect::<Vec<_>>();
            assert_eq!(starts.len(), 2);
            let mut crossed = std::collections::BTreeSet::new();
            for _ in 0..1800 {
                world.step(0.02)?;
                let pair = world
                    .vehicles()
                    .iter()
                    .filter(|v| starts.contains(&v.id))
                    .collect::<Vec<_>>();
                if let [a, b] = pair.as_slice() {
                    let a = a.pose.position;
                    let b = b.pose.position;
                    assert!(
                        (a.x - b.x).abs() >= 4.39 || (a.y - b.y).abs() >= 1.90,
                        "{traffic_model:?} {mode} overlap {a:?} {b:?}"
                    );
                }
                for car in world.vehicles().iter().filter(|v| starts.contains(&v.id)) {
                    if car.pose.position.x > 152. {
                        crossed.insert(car.id);
                    }
                }
                if crossed.len() == 2 {
                    break;
                }
            }
            assert_eq!(
                crossed.len(),
                2,
                "{traffic_model:?} {mode} starts {starts:?}, remaining {:?}",
                world
                    .vehicles()
                    .iter()
                    .map(|v| (v.id, v.lane_index, v.pose.position.x, v.speed))
                    .collect::<Vec<_>>()
            );
        }
    }
    Ok(())
}

#[test]
fn narrow_end_connects_to_normal_junction_and_refuses_conflicting_edits() -> Result<(), CoreError> {
    let mut p = project()?;
    change(
        &mut p,
        json!([taper(-2, 55., 95., "shared"), taper(2, 55., 95., "shared")]),
    )?;
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::AddRoad {
                road: Box::new(straight_street(2, [175., -65.], [175., 65.], true)?),
                index: None,
            }]),
        )?
        .unwrap();
    assert_eq!(net.junction_centers.len(), 1);
    assert_eq!(
        net.driving_lanes[index(&net, "1@2", -1)].successors.len(),
        3
    );
    let initial = p.layout().clone();
    for edits in [
        json!([taper(-2, 130., 190., "shared")]),
        json!([taper(-2, 65., 115., "shared")]),
        json!([taper(-1, 65., 115., "inner")]),
        json!([taper(-2, 50., 51., "inner")]),
        json!([{"kind":"street_crosswalks","id":"1","auto_width":3,"crossings":[[74.,3.]]}]),
    ] {
        assert!(change(&mut p, edits).is_err());
        assert_eq!(p.layout(), &initial);
    }
    Ok(())
}

#[test]
fn two_sides_can_change_independently_and_continue_at_the_narrow_end() -> Result<(), CoreError> {
    let mut p = project()?;
    let solid = json!({"kind":"street_marking","road":"1","lane":-1,"pattern":"solid","color":"white","width":0.15});
    change(
        &mut p,
        json!([
            solid,
            taper(-2, 50., 90., "shared"),
            taper(2, 130., 170., "outer")
        ]),
    )?;
    let initial = p.layout().clone();
    assert!(change(&mut p, json!([taper(-2, 50., 90., "inner")])).is_err());
    assert_eq!(p.layout(), &initial);
    let edit = p.draw_street([240., 0.], None, [345., 0.], true, [2, 2])?;
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![edit]))?
        .unwrap();
    assert_eq!(
        net.driving_lanes
            .iter()
            .filter(|l| l.key.road_id == "2")
            .count(),
        2
    );
    let exit = index(&net, "2", -1);
    assert_eq!(
        net.driving_lanes[exit].predecessors,
        [index(&net, "1@4", -1)]
    );
    assert_eq!(
        net.driving_lanes[index(&net, "2", 1)].successors,
        [index(&net, "1@4", 1)]
    );
    assert_eq!(
        net.driving_lanes
            .iter()
            .filter(|l| l.taper_lane.is_some())
            .count(),
        3
    );
    Ok(())
}

#[test]
fn unequal_widths_follow_a_curved_axis_in_both_directions() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Bend".into());
    let edit = p.draw_street([0., 0.], Some([120., 35.]), [240., 0.], true, [3, 2])?;
    p.transact(p.base(), ProjectAction::Apply(vec![edit]))?;
    let net = change(
        &mut p,
        json!([
            {"kind":"lane_widths","road":"1","lane":-1,"points":[[0,3.5],[105,3.5],[130,4],[160,4]]},
            {"kind":"lane_widths","road":"1","lane":-2,"points":[[0,3.1]]},
            {"kind":"lane_widths","road":"1","lane":-3,"points":[[0,4.2]]},
            taper(-3,90.,155.,"shared"),taper(2,90.,155.,"shared")
        ]),
    )?;
    check_seams(&net)?;
    let l = &net.driving_lanes[index(&net, "1@1", -3)];
    assert!((net.sample_lane_geometry(l.index, 0.)?.width - 4.2).abs() < 1e-6);
    assert!((net.sample_lane_geometry(l.index, l.length)?.width - 3.1).abs() < 1e-6);
    Ok(())
}

#[test]
fn connect_existing_roads_from_either_end_without_resizing() -> Result<(), CoreError> {
    for reverse in [false, true] {
        let mut p = RoadProject::blank("Link".into());
        let mut edits = vec![];
        for (id, a, b) in [(1, 0., 100.), (2, 300., 200.)] {
            edits.push(LayoutEdit::AddRoad {
                road: Box::new(straight_street(id, [a, 0.], [b, 0.], true)?),
                index: None,
            });
        }
        p.transact(p.base(), ProjectAction::Apply(edits))?;
        change(
            &mut p,
            json!([{"kind":"street_lanes","id":"2","forward":2,"reverse":2},{"kind":"lane_widths","road":"2","lane":-1,"points":[[0,3.2]]}]),
        )?;
        let old = p.layout().clone();
        let (a, b) = if reverse { (200., 100.) } else { (100., 200.) };
        let edit = p.draw_street([a, 0.], None, [b, 0.], true, [1, 1])?;
        let net = p
            .transact(p.base(), ProjectAction::Apply(vec![edit]))?
            .unwrap();
        check_seams(&net)?;
        assert_eq!(&p.layout().roads[..2], old.roads.as_slice());
        assert_eq!(net.entry_lanes.len(), 3);
        assert_eq!(net.exit_lanes.len(), 3);
        assert_eq!(net.sidewalk_links.len(), 8);
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.layout(), &old);
    }
    Ok(())
}

#[test]
fn extend_from_narrow_end_adds_several_stages_in_one_edit() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Extend".into());
    let edit = p.draw_street([0., 0.], None, [80., 0.], false, [1, 1])?;
    p.transact(p.base(), ProjectAction::Apply(vec![edit]))?;
    let original = p.layout().clone();
    for through in [None, Some([160., 20.])] {
        let edits =
            p.draw_connection([80., 0.], through, [240., 0.], true, [1, 1], Some([4, 2]))?;
        assert_eq!(edits.len(), 1);
        let net = p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap();
        check_seams(&net)?;
        assert_eq!(net.entry_lanes.len(), 3);
        assert_eq!(net.exit_lanes.len(), 5);
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.layout(), &original);
    }
    Ok(())
}

#[test]
fn harbor_avenue_connects_ferry_road_to_south_quay_in_one_action() -> Result<(), CoreError> {
    let mut p: RoadProject = serde_json::from_str(include_str!(
        "../../../assets/maps/HarborAvenue.movara.json"
    ))
    .unwrap();
    let before = p.layout().clone();
    let initial = p.compile()?.unwrap();
    assert_eq!(initial.junction_centers.len(), 12);
    let edits = p.draw_connection([12., -125.], None, [82., -125.], true, [1, 1], None)?;
    assert_eq!(edits.len(), 1);
    let net = p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap();
    assert_eq!(net.entry_lanes.len() + 3, initial.entry_lanes.len());
    assert_eq!(net.exit_lanes.len() + 4, initial.exit_lanes.len());
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 42,
            ..Default::default()
        },
        42,
    )?;
    for _ in 0..150 {
        world.step(0.02)?;
    }
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &before);
    Ok(())
}

#[test]
fn changing_outer_width_is_preserved_through_a_merge_or_split() -> Result<(), CoreError> {
    for (wide, tip) in [(90., 150.), (150., 90.)] {
        let mut p = project()?;
        change(
            &mut p,
            json!([
                {"kind":"lane_widths","road":"1","lane":-2,"points":[[0,4],[110,3],[240,2.7]]},
                {"kind":"lane_widths","road":"1","lane":-1,"points":[[0,3.2],[240,3.8]]},
                {"kind":"lane_widths","road":"1","lane":-3,"points":[[0,2],[240,4]]}
            ]),
        )?;
        let before = p.layout().clone();
        let net = change(&mut p, json!([taper(-2, wide, tip, "shared")]))?;
        check_seams(&net)?;
        let layout = p.resolved_layout()?;
        let outer = &layout.roads[1].lane_sections[0].right[1];
        let eval = |polys: &[movara_core::road_layout::CubicPoly], s: f64| {
            polys[polys.partition_point(|q| q.s0 <= s) - 1].eval(s)
        };
        for i in 0..=600 {
            let at = i as f64 / 10.;
            let u = (at + 90. - tip) / (wide - tip);
            let w = eval(&before.roads[0].lane_sections[0].right[1].widths, at + 90.);
            assert!((eval(&outer.widths, at) - w * u * u * (3. - 2. * u)).abs() < 1.01e-5);
        }
        let net = change(
            &mut p,
            json!([{"kind":"lane_widths","road":"1","lane":-2,"points":[[0,3.6],[120,3.1],[240,2.6]]}]),
        )?;
        check_seams(&net)?;
        let mut saved: RoadProject =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        check_seams(&saved.compile()?.unwrap())?;
        saved.transact(saved.base(), ProjectAction::Undo)?;
        saved.transact(saved.base(), ProjectAction::Undo)?;
        assert_eq!(saved.layout(), &before);
    }
    Ok(())
}

#[test]
fn narrow_tip_can_end_at_the_street_boundary_and_connect_in_either_orientation()
-> Result<(), CoreError> {
    for (wide, tip, end) in [(180., 240., 350.), (60., 0., -110.)] {
        for mode in ["shared", "inner", "outer"] {
            for flip in [false, true] {
                let mut p = project()?;
                let net = change(
                    &mut p,
                    json!([
                        {"kind":"lane_widths","road":"1","lane":-2,"points":[[0,3.6],[240,2.8]]},
                        taper(-2,wide,tip,mode),taper(2,wide,tip,mode)
                    ]),
                )?;
                check_seams(&net)?;
                assert_eq!(p.resolved_layout()?.roads.len(), 2);
                let (a, b) = if flip { (end, tip) } else { (tip, end) };
                let next = p.draw_street([a, 0.], None, [b, 0.], false, [2, 2])?;
                let net = p
                    .transact(p.base(), ProjectAction::Apply(vec![next]))?
                    .unwrap();
                check_seams(&net)?;
                let incoming = index(&net, "2", if flip { -1 } else { 1 });
                let outgoing = index(&net, "2", if flip { 1 } else { -1 });
                let count = if mode == "shared" { 2 } else { 1 };
                assert_eq!(net.driving_lanes[incoming].successors.len(), count);
                assert_eq!(net.driving_lanes[outgoing].predecessors.len(), count);
                assert_eq!(net.sidewalk_links.len(), 4);
            }
        }
    }
    Ok(())
}

#[test]
fn alternating_transitions_preserve_routes_and_the_authored_axis() -> Result<(), CoreError> {
    for reverse in [false, true] {
        let mut p = project()?;
        let transitions = |lane: i32| {
            let mut spans = [[40, 75], [155, 115], [195, 240]];
            if reverse {
                spans = [[75, 40], [115, 155], [225, 195]];
            }
            let tapers = spans
                .into_iter()
                .zip(["shared", "outer", "shared"])
                .map(|([wide, tip], mode)| json!({"wide":wide,"tip":tip,"mode":mode}))
                .collect::<Vec<_>>();
            json!({"kind":"street_tapers","road":"1","lane":lane,"tapers":tapers})
        };
        let before = p.layout().clone();
        let net = change(
            &mut p,
            json!([
                {"kind":"lane_widths","road":"1","lane":-2,"points":[[0,3.5],[123,4.5],[240,3.5]]},
                transitions(-2),transitions(2)
            ]),
        )?;
        assert_eq!(p.layout().roads.len(), 1);
        assert_eq!(net.entry_lanes.len(), 3);
        assert_eq!(net.exit_lanes.len(), 3);
        assert!(net.junction_centers.is_empty());
        check_seams(&net)?;
        let last = if reverse { 12 } else { 10 };
        let mut world = OpenWorldTraffic::new_with_clear_junctions(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 4,
                target_pedestrian_count: Some(0),
                ..Default::default()
            },
            42,
        )?;
        let point = |sidewalk| SidewalkPosition { sidewalk, s: 3. };
        for i in [0, 1] {
            world.pedestrian_route(point(i), point(last + i))?;
        }
        let mut arrivals = std::collections::BTreeSet::new();
        for _ in 0..2500 {
            world.step(0.02)?;
            for v in world.vehicles() {
                let x = v.pose.position.x;
                if x > 220. && v.pose.yaw.cos() > 0. {
                    arrivals.insert(1);
                }
                if x < 20. && v.pose.yaw.cos() < 0. {
                    arrivals.insert(-1);
                }
            }
            if arrivals.len() == 2 {
                break;
            }
        }
        assert_eq!(arrivals.len(), 2);
        let mut saved: RoadProject =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        saved.transact(saved.base(), ProjectAction::Undo)?;
        assert_eq!(saved.layout(), &before);
        saved.transact(saved.base(), ProjectAction::Redo)?;
        assert_eq!(saved.layout(), p.layout());
        for (wide, tip) in [(120, 160), (90, 55), (40, 0)] {
            let bad = json!({"kind":"street_tapers","road":"1","lane":-2,"tapers":[
                {"wide":40,"tip":75,"mode":"shared"},{"wide":wide,"tip":tip,"mode":"shared"}
            ]});
            assert!(change(&mut p, json!([bad])).is_err());
            assert_eq!(p.layout(), saved.layout());
        }
    }
    Ok(())
}

#[test]
fn alternating_lane_counts_share_one_road_and_keep_the_curb_identity() -> Result<(), CoreError> {
    for (side, reverse) in [(-1, false), (1, true)] {
        let mut p = RoadProject::blank("Corridor".into());
        let draw = p.draw_street([0., 0.], None, [440., 0.], true, [1, 1])?;
        p.transact(p.base(), ProjectAction::Apply(vec![draw]))?;
        let base = p.layout().clone();
        let point = |s: f64| if reverse { 440. - s } else { s };
        let set = |a: f64, b: f64, n: usize| json!({"kind":"street_lane_count","road":"1","side":side,"start":point(a),"end":point(b),"count":n,"mode":"shared"});
        let specs = json!([set(40., 180., 4), set(240., 380., 1)]);
        let net = change(&mut p, specs)?;
        assert_eq!(p.layout().roads.len(), 1);
        assert_eq!(net.entry_lanes.len(), 2);
        assert_eq!(net.exit_lanes.len(), 2);
        assert!(net.junction_centers.is_empty());
        check_seams(&net)?;
        let build = p.build()?;
        let layout = build.resolved(&p)?;
        let mut counts = vec![];
        for r in &layout.roads {
            let cross = &r.lane_sections[0];
            let lanes = if side > 0 { &cross.left } else { &cross.right };
            let n = lanes.len() - 1;
            let key = movara_core::LaneKey {
                opposite: false,
                road_id: r.id.clone(),
                section_index: 0,
                lane_id: side * (n as i32 + 1),
            };
            assert_eq!(build.source_lane(&key).lane_id, side * 5);
            let curb = movara_core::LaneKey {
                lane_id: side * n as i32,
                ..key
            };
            assert_eq!(build.source_marking(&curb).lane_id, side * 4);
            if counts.last() != Some(&n) {
                counts.push(n);
            }
        }
        assert_eq!(counts, [1, 2, 3, 4, 3, 2, 1]);
        let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(p.compile()?.unwrap(), net);
        let old = p.clone();
        assert!(change(&mut p, json!([set(0., 15., 4)])).is_err());
        assert_eq!(p, old);
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.layout(), &base);
        assert_eq!(p.transact(p.base(), ProjectAction::Redo)?.unwrap(), net);
        let split = json!({"kind":"split_street","id":"1","new_id":"2","station":220.});
        check_seams(&change(&mut p, json!([split]))?)?;
        check_seams(&change(
            &mut p,
            json!([{"kind":"merge_streets","id":"1","other":"2"}]),
        )?)?;
    }
    Ok(())
}

#[test]
fn dense_traffic_clears_successive_merges_without_losing_waiting_vehicles() -> Result<(), CoreError>
{
    use std::collections::BTreeSet;
    for mode in ["shared", "inner", "outer"] {
        let mut p = RoadProject::blank("Queue".into());
        let draw = p.draw_street([0., 0.], None, [370., 0.], false, [4, 0])?;
        p.transact(p.base(), ProjectAction::Apply(vec![draw]))?;
        let net = change(
            &mut p,
            json!([{"kind":"street_lane_count","road":"1","side":-1,"start":120,"end":270,"count":1,"mode":mode}]),
        )?;
        check_seams(&net)?;
        let mut world = OpenWorldTraffic::new_with_clear_junctions(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 24,
                min_spawn_clearance_m: 8.,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )?;
        let shape = movara_core::Footprint::Rectangle {
            length: 4.4,
            width: 1.9,
        };
        let mut waiting = BTreeSet::new();
        let mut passed = BTreeSet::new();
        let mut entered = BTreeSet::new();
        for step in 0..12000 {
            // Keep replenishing the four entry lanes for two minutes,
            // then verify that the entire queue clears via the exit.
            if step == 6000 {
                let mut params = world.traffic_model_params();
                params.target_vehicle_count = Some(2);
                world.set_traffic_params(params)?;
            }
            let cars = world.vehicles();
            for (i, v) in cars.iter().enumerate() {
                let a = v.pose.position;
                if step <= 6000 {
                    entered.insert(v.id);
                }
                if a.x > 40. && a.x < 270. && v.speed < 1. {
                    waiting.insert(v.id);
                }
                if a.x > 283. {
                    passed.insert(v.id);
                }
                for w in &cars[..i] {
                    if (a.x - w.pose.position.x).abs() < 5. {
                        assert!(
                            !movara_core::contact::footprints_overlap(shape, v.pose, shape, w.pose),
                            "{mode} step {step} cars {} and {}",
                            v.id,
                            w.id
                        );
                    }
                }
            }
            if step >= 6000
                && entered.is_subset(&passed)
                && cars.iter().all(|v| !entered.contains(&v.id))
            {
                break;
            }
            world.step(0.02)?;
        }
        assert!(entered.len() > 24 && !waiting.is_empty(), "{mode}");
        assert!(
            entered.is_subset(&passed),
            "{mode} vehicles must cross the last merge: {:?}",
            entered.difference(&passed).collect::<Vec<_>>()
        );
        assert!(
            world.vehicles().iter().all(|v| !entered.contains(&v.id)),
            "{mode} queue failed to clear"
        );
    }
    Ok(())
}

#[test]
fn merge_clearance_uses_local_width_and_the_approach_marking() -> Result<(), CoreError> {
    let mut p = project()?;
    let solid = |a, b| json!({"kind":"street_marking_range","road":"1","lane":-1,"start":a,"end":b,"pattern":"solid","color":"white","width":0.15});
    // The wider bay and the solid line end well before the merge.
    change(
        &mut p,
        json!([
            {"kind":"lane_widths","road":"1","lane":-2,"points":[[0,6],[20,6],[40,3.5]]},
            solid(0,50)
        ]),
    )?;
    let spec = json!({"kind":"street_lane_count","road":"1","side":-1,"start":100,"end":114,"count":1,"mode":"inner"});
    let net = change(&mut p, json!([spec]))?;
    check_seams(&net)?;
    // One solid patch still leaves usable upstream and downstream strips.
    change(&mut p, json!([solid(82, 86)]))?;
    let accepted = p.clone();
    assert!(change(&mut p, json!([solid(60, 92)])).is_err());
    assert_eq!(accepted, p);
    Ok(())
}

#[test]
fn only_lane_intervals_touching_an_arm_supply_its_drivers_and_landings() -> Result<(), CoreError> {
    for json in [
        include_str!("../../../assets/maps/HarborAvenue.movara.json"),
        include_str!("../../../assets/maps/WillowCircle.movara.json"),
        include_str!("../../../assets/maps/RoadLab.movara.json"),
    ] {
        let project: RoadProject = serde_json::from_str(json).unwrap();
        let build = project.build()?;
        let net = build.network.as_ref().unwrap();
        for arm in build.topology.arms.values().flatten() {
            for idx in arm.incoming.iter().chain(&arm.outgoing) {
                let key = build.source_lane(&net.driving_lanes[*idx].key);
                assert_eq!(key.road_id, arm.key.road);
                let contact = movara_scene::LaneLocation {
                    key,
                    station: arm.station,
                };
                assert!(
                    build.topology.at(&contact).any(|i| i.drive == Some(*idx)),
                    "{:?} has a spurious lane {idx}",
                    arm.key
                );
            }
            if let Some(id) = arm.crossing {
                let pair = net.crosswalks[id].landings.unwrap();
                assert_eq!(arm.sidewalks.len(), 2);
                assert!(pair.iter().all(|i| arm.sidewalks.contains(i)));
            }
        }
    }
    Ok(())
}
