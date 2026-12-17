use movara_core::{CoreError, RoadNetwork, road_layout::LaneSpeed};
use movara_scene::{JunctionControl, LayoutEdit, ProjectAction, RoadProject, straight_street};
use serde_json::{Value, json};

fn apply(p: &mut RoadProject, edits: Value) -> Result<RoadNetwork, CoreError> {
    Ok(p.transact(
        p.base(),
        ProjectAction::Apply(serde_json::from_value(edits).unwrap()),
    )?
    .unwrap())
}
fn add(p: &mut RoadProject, id: i64, a: [f64; 2], b: [f64; 2]) -> Result<(), CoreError> {
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::AddRoad {
            road: Box::new(straight_street(id, a, b, false)?),
            index: None,
        }]),
    )?;
    Ok(())
}
fn split(at: f64) -> Value {
    json!([{"kind":"split_street","id":"1","station":at,"new_id":"3"}])
}
fn merge() -> Value {
    json!([{"kind":"merge_streets","id":"1","other":"3"}])
}

#[test]
fn split_reassigns_crossings_limits_and_junction_rules_then_merges() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Corridor".into());
    add(&mut p, 1, [0., 0.], [300., 0.])?;
    add(&mut p, 2, [220., -80.], [220., 80.])?;
    apply(
        &mut p,
        json!([
            {"kind":"lane_widths","road":"1","lane":-1,"points":[[0,3.5],[120,3.5],[135,5],[150,3.5]]},
            {"kind":"lane_speeds","road":"1","section":0,"lane":1,"speeds":[{"s_offset":0,"mps":14},{"s_offset":125,"mps":9}]},
            {"kind":"street_crosswalks","id":"1","auto_width":null,"crossings":[[40,3],[180,4]]},
            {"kind":"junction_control","id":"auto:1+2","control":"all_stop"},
            {"kind":"junction_turns","id":"auto:1+2","prohibited":["1:0:-1:Right"]}
        ]),
    )?;
    let old = p.clone();
    for at in [40., 130., 219., 299.9] {
        assert!(apply(&mut p, split(at)).is_err());
        assert_eq!(old, p);
    }
    let network = apply(&mut p, split(100.))?;
    assert_eq!(
        network
            .driving_lanes
            .iter()
            .filter(|l| l.is_junction_lane)
            .count(),
        11
    );
    assert_eq!(
        p.junction_control("auto:3+2"),
        Some(JunctionControl::AllStop)
    );
    let r = &p.layout().roads[1];
    assert_eq!(r.id, "3");
    assert_eq!(r.objects[0].s, 80.);
    assert_eq!(
        r.lane_sections[0].left[0].speeds[1],
        LaneSpeed {
            s_offset: 25.,
            mps: 9.
        }
    );
    assert_eq!(r.lane_sections[0].right[0].widths[2].s0, 35.);
    let split_layout = p.layout().clone();
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), old.layout());
    assert_eq!(
        p.junction_control("auto:1+2"),
        Some(JunctionControl::AllStop)
    );
    p.transact(p.base(), ProjectAction::Redo)?;
    assert_eq!(p.layout(), &split_layout);
    let net = apply(&mut p, merge())?;
    assert_eq!(
        net.driving_lanes
            .iter()
            .filter(|l| l.is_junction_lane)
            .count(),
        11
    );
    assert_eq!(
        p.junction_control("auto:1+2"),
        Some(JunctionControl::AllStop)
    );
    let r = &p.layout().roads[0];
    assert_eq!(r.objects, old.layout().roads[0].objects);
    assert_eq!(
        r.lane_sections[0].left[0].speeds,
        old.layout().roads[0].lane_sections[0].left[0].speeds
    );
    assert_eq!(r.length, 300.);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &split_layout);
    Ok(())
}

#[test]
fn insert_preserves_fillets_and_can_become_a_split() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Curve".into());
    add(&mut p, 1, [0., 0.], [90., 0.])?;
    apply(
        &mut p,
        json!([{"kind":"street_path","id":"1","points":[[0,0],[90,0],[90,100]]}]),
    )?;
    let original = p.layout().roads[0].clone();
    apply(
        &mut p,
        json!([{"kind":"insert_street_point","id":"1","station":50}]),
    )?;
    let edited = &p.layout().roads[0];
    assert_eq!(edited.control_points[1], [50., 0.]);
    assert_eq!(edited.geometries[2..], original.geometries[1..]);
    apply(&mut p, split(50.))?;
    apply(&mut p, merge())?;
    assert!((p.layout().roads[0].length - original.length).abs() < 1e-7);
    Ok(())
}

#[test]
fn detach_moves_only_one_road_and_undo_recovers_the_connection() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Bend".into());
    add(&mut p, 1, [0., 0.], [80., 0.])?;
    add(&mut p, 3, [80., 0.], [80., 90.])?;
    let original = p.layout().clone();
    let network = apply(
        &mut p,
        json!([{"kind":"detach_street_end","id":"1","start":false,"point":[60,0]}]),
    )?;
    assert_eq!(network.driving_lanes.len(), 4);
    assert_eq!(p.layout().roads[1], original.roads[1]);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &original);
    Ok(())
}

#[test]
fn merge_keeps_selected_direction_for_all_four_endpoint_pairs() -> Result<(), CoreError> {
    for front in [true, false] {
        for reverse in [true, false] {
            let mut p = RoadProject::blank("Bend".into());
            let (a, b, c) = ([0., 0.], [80., 0.], [80., 90.]);
            let (s, t) = if reverse { (c, b) } else { (b, c) };
            add(&mut p, 3, s, t)?;
            let (s, t) = if front { (b, a) } else { (a, b) };
            add(&mut p, 1, s, t)?;
            apply(
                &mut p,
                json!([
                    {"kind":"lane_speeds","road":"3","section":0,"lane":1,"speeds":[{"s_offset":0,"mps":5},{"s_offset":45,"mps":9}]},
                    {"kind":"street_crosswalks","id":"3","auto_width":null,"crossings":[[40,3]]}
                ]),
            )?;
            let original = p.layout().clone();
            apply(&mut p, merge())?;
            let r = &p.layout().roads[0];
            assert_eq!(r.id, "1");
            for (p, q) in r
                .control_points
                .iter()
                .zip(if front { [c, b, a] } else { [a, b, c] })
            {
                assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 1e-7);
            }
            assert_eq!(r.corner_radii, [Some(10.)]);
            let side = if front == reverse {
                &r.lane_sections[0].left
            } else {
                &r.lane_sections[0].right
            };
            assert!(side[0].speeds.iter().any(|v| v.mps == 5.));
            let d = if reverse { 50. } else { 40. };
            assert!(
                (r.objects[0].s - if front { 90. - d } else { r.length - 90. + d }).abs() < 1e-6
            );
            p.transact(p.base(), ProjectAction::Undo)?;
            assert_eq!(p.layout(), &original);
        }
    }
    Ok(())
}

#[test]
fn add_and_remove_imported_controls_preserves_the_original_curve() -> Result<(), CoreError> {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="4"/><road id="1" length="40" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="40"><arc curvature="0.02"/></geometry></planView>
    <lanes><laneSection s="0"><center><lane id="0" type="none"/></center><right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes></road></OpenDRIVE>"#;
    let mut p = RoadProject::from_xodr("Arc", xml.into())?;
    let original = p.layout().clone();
    apply(
        &mut p,
        json!([{"kind":"insert_street_point","id":"1","station":10}]),
    )?;
    let r = &p.layout().roads[0];
    assert_eq!(r.reference_controls.len(), 2);
    for s in [0., 5., 10., 17., 40.] {
        assert_eq!(
            r.eval_reference_line(s)?,
            original.roads[0].eval_reference_line(s)?
        );
    }
    apply(
        &mut p,
        json!([{"kind":"move_reference_point","id":"1","index":0,"offset":[0,1]}]),
    )?;
    let moved = p.clone();
    apply(
        &mut p,
        json!([{"kind":"insert_street_point","id":"1","station":14}]),
    )?;
    let r = &p.layout().roads[0];
    assert_eq!(r.reference_controls.len(), 3);
    assert_eq!(r.geometries, moved.layout().roads[0].geometries);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), moved.layout());
    apply(
        &mut p,
        json!([{"kind":"remove_reference_point","id":"1","index":0}]),
    )?;
    assert_eq!(p.layout(), &original);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), moved.layout());
    Ok(())
}

#[test]
fn arrows_follow_all_permitted_turn_combinations() -> Result<(), CoreError> {
    use movara_core::road_layout::PavementKind::*;
    let mut p = RoadProject::blank("Arrows".into());
    add(&mut p, 1, [-80., 0.], [80., 0.])?;
    add(&mut p, 2, [0., -80.], [0., 80.])?;
    let kinds = [
        ArrowLeft,
        ArrowThrough,
        ArrowLeftThrough,
        ArrowRight,
        ArrowLeftRight,
        ArrowThroughRight,
        ArrowLeftThroughRight,
    ];
    for (mask, kind) in (1..=7).zip(kinds) {
        let prohibited: Vec<_> = ["Left", "Through", "Right"]
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) == 0)
            .map(|(_, d)| format!("1:0:-1:{d}"))
            .collect();
        let net = apply(
            &mut p,
            json!([{"kind":"junction_turns","id":"auto:1+2","prohibited":prohibited}]),
        )?;
        let arrow = net
            .pavement_marks
            .iter()
            .find(|m| m.id == "guide:1:-1")
            .unwrap();
        assert_eq!(arrow.kind, kind);
        let lane = &net.driving_lanes[arrow.lane_index.unwrap()];
        assert_eq!(lane.key.lane_id, -1);
        assert_eq!(lane.successors.len(), (mask as u32).count_ones() as usize);
        for m in net
            .pavement_marks
            .iter()
            .filter(|m| m.id.starts_with("guide:"))
        {
            let l = &net.driving_lanes[m.lane_index.unwrap()];
            let (a, b) = (l.polyline[0], l.polyline[1]);
            assert!((b.x - a.x) * m.heading.cos() + (b.y - a.y) * m.heading.sin() > 0.);
        }
    }
    Ok(())
}

#[test]
fn split_and_merge_a_manual_arc_keeps_its_curvature() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Arc".into());
    apply(
        &mut p,
        json!([{"kind":"draw_curve","id":1,"start":[0,0],"through":[50,15],"end":[100,0],"crossing":false}]),
    )?;
    let before = p.layout().roads[0].clone();
    apply(&mut p, split(34.))?;
    apply(&mut p, merge())?;
    let after = &p.layout().roads[0];
    for s in [0., 12., 33., 34., 35., 75., 100.] {
        let a = before.eval_reference_line(s)?;
        let b = after.eval_reference_line(s)?;
        assert!((a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 1e-7);
        assert!((a.curvature - b.curvature).abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn merging_opposite_arcs_reverses_the_second_geometry() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Arc".into());
    apply(
        &mut p,
        json!([
            {"kind":"draw_curve","id":1,"start":[0,0],"through":[50,15],"end":[100,0],"crossing":false},
            {"kind":"draw_curve","id":3,"start":[200,0],"through":[150,-15],"end":[100,0],"crossing":false}
        ]),
    )?;
    let before = p.layout().roads[1].clone();
    apply(&mut p, merge())?;
    let after = &p.layout().roads[0];
    for s in [0., 15., 55., 100.] {
        let a = before.eval_reference_line(s)?;
        let b = after.eval_reference_line(after.length - s)?;
        assert!((a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 1e-7);
        assert!((a.curvature + b.curvature).abs() < 1e-9);
    }
    Ok(())
}

fn lanes(id: &str, forward: usize, reverse: usize) -> Value {
    json!({"kind":"street_lanes","id":id,"forward":forward,"reverse":reverse})
}

#[test]
fn asymmetric_streets_route_each_lane_and_span_the_crossing() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Avenue".into());
    add(&mut p, 1, [-120., 0.], [120., 0.])?;
    add(&mut p, 2, [0., -120.], [0., 120.])?;
    let baseline = p.layout().clone();
    let net = apply(
        &mut p,
        json!([
            lanes("1",3,2),lanes("2",1,4),
            {"kind":"street_crossing","id":"1","crossing":true},
            {"kind":"street_crossing","id":"2","crossing":true}
        ]),
    )?;
    assert_eq!(net.crosswalks.len(), 4);
    assert_eq!(net.sidewalk_links.len(), 8);
    assert_eq!(net.entry_lanes.len(), 10);
    assert_eq!(
        net.driving_lanes
            .iter()
            .filter(|l| l.is_junction_lane)
            .count(),
        18
    );
    for lane in &net.driving_lanes {
        if lane.is_junction_lane {
            let before = &net.driving_lanes[lane.predecessors[0]];
            let after = &net.driving_lanes[lane.successors[0]];
            for (a, b) in [(before, lane), (lane, after)] {
                let pos = a.polyline.last().unwrap();
                let end = b.polyline.first().unwrap();
                assert!((pos.x - end.x).hypot(pos.y - end.y) < 1e-6);
            }
        }
    }
    for lane in [-1, -2, -3] {
        let l = net
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == "1" && l.key.lane_id == lane)
            .unwrap();
        assert_eq!(l.successors.len(), if lane == -2 { 1 } else { 2 });
        assert!(
            net.signals
                .iter()
                .any(|s| s.dynamic && s.lane_indices.contains(&l.index))
        );
        assert!(
            net.pavement_marks
                .iter()
                .any(|m| m.id.starts_with("guide:") && m.lane_index == Some(l.index))
        );
    }
    let layout = p.resolved_layout()?;
    let road = &layout.roads[0];
    let walk = road
        .objects
        .iter()
        .find(|o| o.object_type == "crosswalk")
        .unwrap();
    assert_eq!((walk.length, walk.t), (17.5, -1.75));
    drop(layout);
    let before = p.clone();
    assert!(apply(&mut p, json!([lanes("1", 5, 1)])).is_err());
    assert_eq!(before, p);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &baseline);
    Ok(())
}

#[test]
fn lane_counts_follow_reversed_joins_and_survive_merge_and_split() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Avenue".into());
    add(&mut p, 1, [-120., 0.], [0., 0.])?;
    add(&mut p, 3, [0., 120.], [0., 0.])?;
    let net = apply(&mut p, json!([lanes("1", 3, 1)]))?;
    let other = &p.layout().roads[1].lane_sections[0];
    assert_eq!((other.left.len(), other.right.len()), (4, 2));
    assert_eq!(net.entry_lanes.len(), 4);
    assert_eq!(net.sidewalk_links.len(), 4);
    apply(
        &mut p,
        json!([
            {"kind":"lane_speeds","road":"3","section":0,"lane":3,"speeds":[{"s_offset":0,"mps":7}]},
            {"kind":"lane_widths","road":"3","lane":3,"points":[[0,3.5],[45,4.5],[65,3.5]]}
        ]),
    )?;
    let net = apply(&mut p, merge())?;
    assert_eq!(net.driving_lanes.len(), 4);
    let r = &p.layout().roads[0].lane_sections[0].right[2];
    assert_eq!(r.speeds.last().unwrap().mps, 7.);
    assert!(r.widths.iter().any(|w| w.a == 4.5));
    let net = apply(&mut p, split(55.))?;
    assert_eq!(net.entry_lanes.len(), 4);
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let original = p.layout().clone();
    apply(&mut p, json!([lanes("3", 1, 1)]))?;
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &original);
    Ok(())
}

#[test]
fn right_turn_restrictions_follow_the_curb_lane() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Avenue".into());
    add(&mut p, 1, [-120., 0.], [120., 0.])?;
    add(&mut p, 2, [0., -120.], [0., 120.])?;
    apply(
        &mut p,
        json!([{"kind":"junction_turns","id":"auto:1+2","prohibited":["1:0:-1:Right"]}]),
    )?;
    for n in [2, 4, 1] {
        let net = apply(&mut p, json!([lanes("1", n, 1)]))?;
        let l = net
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == "1" && l.key.lane_id == -(n as i32))
            .unwrap();
        assert_eq!(l.successors.len(), if n == 1 { 2 } else { 1 });
        assert_eq!(net.sidewalk_links.len(), 8);
    }
    Ok(())
}

#[test]
fn every_branch_lane_has_a_turn_and_both_curbs_connect() -> Result<(), CoreError> {
    for n in 2..=4 {
        let mut p = RoadProject::blank("Tee".into());
        add(&mut p, 1, [-120., 0.], [120., 0.])?;
        add(&mut p, 2, [0., -120.], [0., 0.])?;
        let net = apply(&mut p, json!([lanes("2", n, n)]))?;
        assert_eq!(net.sidewalk_links.len(), 6);
        for l in net.driving_lanes.iter().filter(|l| l.key.road_id == "2") {
            assert!(!l.successors.is_empty() || !l.predecessors.is_empty());
        }
    }
    Ok(())
}

#[test]
fn mixed_widths_reach_the_stop_line_and_turn_without_a_step() -> Result<(), CoreError> {
    use movara_core::{OpenWorldTraffic, SidewalkPosition, TrafficFlowConfig};
    let mut p = RoadProject::blank("Mixed widths".into());
    add(&mut p, 1, [-140., 0.], [140., 0.])?;
    add(&mut p, 2, [0., -140.], [0., 140.])?;
    let net = apply(
        &mut p,
        json!([
            lanes("1",3,2),lanes("2",2,2),
            {"kind":"lane_widths","road":"1","lane":-1,"points":[[0,3.1]]},
            {"kind":"lane_widths","road":"1","lane":-2,"points":[[0,3.2]]},
            {"kind":"lane_widths","road":"1","lane":-3,"points":[[0,4.2]]},
            {"kind":"lane_widths","road":"2","lane":2,"points":[[0,3.2]]},
            {"kind":"street_crossing","id":"1","crossing":true},
            {"kind":"street_crossing","id":"2","crossing":true}
        ]),
    )?;
    let resolved = p.resolved_layout()?;
    let road = &resolved.roads[0];
    let stop = road
        .objects
        .iter()
        .find(|m| m.pavement == Some(movara_core::road_layout::PavementKind::StopLine))
        .unwrap();
    assert!((stop.length - 10.5).abs() < 1e-7);
    assert!((stop.t + 5.25).abs() < 1e-7);
    let connector = resolved
        .roads
        .iter()
        .find(|r| r.id.starts_with("1:-3>2:"))
        .unwrap();
    let last = connector.eval_lane_center(0, -1, connector.length)?;
    assert!((last.width - 3.2).abs() < 1e-7);
    assert!((connector.eval_lane_center(0, -1, 0.)?.width - 4.2).abs() < 1e-7);
    for lane in &net.driving_lanes {
        for &next in &lane.successors {
            let a = lane.polyline.last().unwrap();
            let b = net.driving_lanes[next].polyline[0];
            assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
        }
    }
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 24,
            target_pedestrian_count: Some(2),
            ..Default::default()
        },
        42,
    )?;
    let point = |sidewalk| SidewalkPosition { sidewalk, s: 3. };
    for i in 1..8 {
        world.pedestrian_route(point(0), point(i))?;
    }
    let mut exited = false;
    for _ in 0..2000 {
        world.step(0.02)?;
        exited |= world.vehicles().iter().any(|v| {
            let lane = &world.network().driving_lanes[v.lane_index];
            !lane.is_junction_lane && !lane.predecessors.is_empty() && v.s_along_lane > 3.
        });
    }
    assert!(exited);
    Ok(())
}

#[test]
fn drawing_from_a_wide_street_matches_the_join_in_either_direction() -> Result<(), CoreError> {
    for reverse in [false, true] {
        let mut p = RoadProject::blank("Continuation".into());
        add(&mut p, 1, [-100., 0.], [0., 0.])?;
        apply(
            &mut p,
            json!([lanes("1",2,1),{"kind":"lane_widths","road":"1","lane":-2,"points":[[0,4.]]}]),
        )?;
        let mut ends = [[0., 0.], [0., 120.]];
        if reverse {
            ends.reverse();
        }
        let edit = p.draw_street(ends[0], None, ends[1], false, [4, 1])?;
        let net = p
            .transact(p.base(), ProjectAction::Apply(vec![edit]))?
            .unwrap();
        assert_eq!(net.entry_lanes.len(), 3);
        let section = &p.layout().roads[1].lane_sections[0];
        let side = if reverse {
            &section.left
        } else {
            &section.right
        };
        assert_eq!(side[1].widths[0].a, 4.);
        apply(
            &mut p,
            json!([{"kind":"merge_streets","id":"1","other":"2"}]),
        )?;
        let net = apply(&mut p, split(35.))?;
        assert_eq!(net.entry_lanes.len(), 3);
        assert_eq!(
            p.layout().roads[1].lane_sections[0].right[1].widths[0].a,
            4.
        );
    }
    Ok(())
}

#[test]
fn bezier_handles_are_independent_and_round_trip_through_undo() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Tangent handles".into());
    add(&mut p, 1, [-100., 0.], [100., 0.])?;
    let initial = p.layout().clone();
    let edit = |h: f64, incoming: f64, outgoing: f64| {
        json!([{
            "kind":"street_path","id":"1","points":[[-100,0],[0,25],[100,0]],
            "tangents":[null,[h,incoming,outgoing],null]
        }])
    };
    apply(&mut p, edit(0.12, 30., 18.))?;
    let r = &p.layout().roads[0];
    let at = r
        .geometries
        .iter()
        .position(|g| g.x.hypot(g.y - 25.) < 1e-8)
        .unwrap();
    assert!((r.geometries[at].hdg - 0.12).abs() < 1e-8);
    let before = r.geometries[..at].to_vec();
    let length = r.length;
    let curve = p.layout().clone();
    apply(&mut p, edit(0.12, 30., 36.))?;
    let r = &p.layout().roads[0];
    assert_eq!(before, r.geometries[..at]);
    assert!((length - r.length).abs() > 0.01);
    let adjusted = p.layout().clone();
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p.layout(), &adjusted);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &curve);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &initial);
    p.transact(p.base(), ProjectAction::Redo)?;
    assert_eq!(p.layout(), &curve);
    for edit in [edit(0.0, 0., 18.), edit(0.0, 30., 180.), edit(3., 30., 18.)] {
        assert!(apply(&mut p, edit).is_err());
        assert_eq!(p.layout(), &curve);
    }
    for station in [45., 154., 75.] {
        apply(
            &mut p,
            json!([{"kind":"insert_street_point","id":"1","station":station}]),
        )?;
        let road = &p.layout().roads[0];
        let old = &curve.roads[0];
        assert!((road.length - old.length).abs() < 0.01);
        for i in 0..=200 {
            let s = f64::from(i);
            let a = road.eval_reference_line(s)?.position;
            let b = old.eval_reference_line(s)?.position;
            assert!((a.x - b.x).hypot(a.y - b.y) < 0.006);
        }
    }
    add(&mut p, 2, [0., -80.], [0., 100.])?;
    assert_eq!(
        p.compile()?
            .unwrap()
            .driving_lanes
            .iter()
            .filter(|lane| lane.is_junction_lane)
            .count(),
        12
    );
    Ok(())
}

#[test]
fn independent_guide_keeps_the_opposite_road_and_shared_heading() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Independent handles".into());
    add(&mut p, 1, [-100., 0.], [100., 0.])?;
    let edit = |a: f64, b: f64| {
        json!([{
            "kind":"street_path","id":"1","points":[[-100,0],[0,25],[100,0]],
            "tangents":[null,[0,32,34,a,b],null]
        }])
    };
    apply(&mut p, edit(0., 0.))?;
    let original = p.layout().roads[0].clone();
    apply(&mut p, edit(0., 0.27))?;
    let modified = p.layout().roads[0].clone();
    let joint = |r: &movara_core::road_layout::RoadSpec| {
        r.geometries
            .iter()
            .position(|g| g.x.hypot(g.y - 25.) < 1e-7)
            .unwrap()
    };
    let idx = joint(&original);
    assert_eq!(joint(&modified), idx);
    assert_eq!(original.geometries[..idx], modified.geometries[..idx]);
    assert!((original.length - modified.length).abs() > 0.01);
    assert!(modified.geometries[idx].hdg.abs() < 1e-8);
    apply(&mut p, edit(-0.31, 0.27))?;
    let edited = p.layout().roads[0].clone();
    let s = edited.geometries[joint(&edited)].s;
    let old_s = modified.geometries[idx].s;
    for i in 0..100 {
        let a = edited.eval_reference_line(s + f64::from(i))?.position;
        let b = modified.eval_reference_line(old_s + f64::from(i))?.position;
        assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
    }
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout().roads[0], modified);
    p.transact(p.base(), ProjectAction::Redo)?;
    assert_eq!(p.layout().roads[0], edited);
    apply(
        &mut p,
        json!([{"kind":"insert_street_point","id":"1","station":176}]),
    )?;
    let split = &p.layout().roads[0];
    for i in 0..201 {
        let a = edited.eval_reference_line(f64::from(i))?.position;
        let b = split.eval_reference_line(f64::from(i))?.position;
        assert!((a.x - b.x).hypot(a.y - b.y) < 0.006);
    }
    Ok(())
}

#[test]
fn dividers_end_at_the_incoming_stop_bar_only() -> Result<(), CoreError> {
    use movara_core::road_layout::PavementKind;
    for walk in [None, Some(3.), Some(5.25)] {
        let mut p = RoadProject::blank("Stop bars".into());
        add(&mut p, 1, [-110., 0.], [110., 0.])?;
        add(&mut p, 2, [0., -110.], [0., 110.])?;
        let net = apply(
            &mut p,
            json!([
                lanes("1",2,2), lanes("2",2,2),
                {"kind":"street_crosswalks","id":"1","auto_width":walk,"crossings":[]},
                {"kind":"street_crosswalks","id":"2","auto_width":walk,"crossings":[]}
            ]),
        )?;
        let resolved = p.resolved_layout()?;
        let mut checked = 0;
        for r in &resolved.roads {
            for stop in r
                .objects
                .iter()
                .filter(|o| o.pavement == Some(PavementKind::StopLine))
            {
                let start = stop.t > 0.;
                let incoming = if start { 1 } else { -1 };
                let painted = |id| {
                    net.road_markings
                        .iter()
                        .find(|m| {
                            m.key.road_id == r.id && m.key.lane_id == id && m.spec.kind != "none"
                        })
                        .unwrap()
                };
                let edge = if start {
                    stop.s + stop.width * 0.5
                } else {
                    stop.s - stop.width * 0.5
                };
                let endpoint = |id| {
                    let line = painted(id);
                    if start {
                        line.stations[0]
                    } else {
                        *line.stations.last().unwrap()
                    }
                };
                assert!((endpoint(incoming) - edge).abs() < 1e-7);
                assert!((endpoint(0) - edge).abs() < 1e-7);
                let gap = walk.map_or(0., |w| w + 1.);
                let outbound = if start { gap } else { r.length - gap };
                assert!((endpoint(-incoming) - outbound).abs() < 1e-7);
                assert!((painted(incoming * 2).length - r.length).abs() < 1e-7);
                checked += 1;
            }
        }
        assert_eq!(checked, 4);
    }
    Ok(())
}

#[test]
fn marking_style_survives_history_resize_and_split() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Avenue".into());
    add(&mut p, 1, [0., 0.], [240., 0.])?;
    apply(&mut p, json!([lanes("1", 2, 1)]))?;
    let before = p.layout().clone();
    let style = |lane, width| json!({"kind":"street_marking","road":"1","lane":lane,"pattern":"solid solid","color":"yellow","width":width});
    let net = apply(
        &mut p,
        json!([style(-1, 0.18), style(0, 0.2), style(-2, 0.22)]),
    )?;
    let mark = net
        .road_markings
        .iter()
        .find(|m| m.key.lane_id == -1)
        .unwrap();
    assert_eq!(mark.spec.kind, "solid solid");
    assert_eq!(mark.spec.lane_change, "none");
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &before);
    p.transact(p.base(), ProjectAction::Redo)?;
    let old = p.clone();
    for bad in [style(-1, 0.), style(2, 0.15), style(-3, 0.15)] {
        assert!(apply(&mut p, json!([bad])).is_err());
        assert_eq!(p, old);
    }
    apply(&mut p, json!([lanes("1", 3, 1)]))?;
    apply(&mut p, split(100.))?;
    for r in &p.layout().roads {
        let s = &r.lane_sections[0];
        assert_eq!(s.center.as_ref().unwrap().road_marks[0].width, 0.2);
        assert_eq!(s.right[0].road_marks[0].width, 0.18);
        assert_eq!(s.right[1].road_marks[0].kind, "broken");
        assert_eq!(s.right[2].road_marks[0].width, 0.22);
    }
    apply(&mut p, json!([style(-1, 0.15)]))?;
    apply(&mut p, merge())?;
    let marks = &p.layout().roads[0].lane_sections[0].right[0].road_marks;
    assert_eq!(
        marks
            .iter()
            .map(|m| (m.s_offset, m.width))
            .collect::<Vec<_>>(),
        [(0., 0.15), (100., 0.18)]
    );
    p.transact(p.base(), ProjectAction::Undo)?;
    p.transact(p.base(), ProjectAction::Undo)?;
    apply(&mut p, merge())?;
    assert_eq!(
        p.layout().roads[0].lane_sections[0].right[0]
            .road_marks
            .len(),
        1
    );
    Ok(())
}

#[test]
fn junction_geometry_moves_the_boundaries_walks_and_stop_lines_as_one_edit() -> Result<(), CoreError>
{
    let mut p = RoadProject::blank("Junction".into());
    for (id, start, end) in [(1, [-100., 0.], [100., 0.]), (2, [0., -100.], [0., 100.])] {
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::AddRoad {
                road: Box::new(straight_street(id, start, end, true)?),
                index: None,
            }]),
        )?;
    }
    let id = "auto:1+2";
    let edit = |clearance| json!([{"kind":"junction_geometry","id":id,"geometry":{"clearance":clearance,"crossing_offset":2.,"stop_gap":3.}}]);
    let network = apply(&mut p, edit(8.))?;
    assert_eq!(network.crosswalks.len(), 4);
    assert_eq!(network.signals.len(), 4);
    {
        let resolved = p.resolved_layout()?;
        for r in resolved.roads.iter().filter(|r| r.junction_id.is_none()) {
            assert!((r.length - 88.5).abs() < 1e-7);
            let walk = r
                .objects
                .iter()
                .find(|o| o.object_type == "crosswalk")
                .unwrap();
            let line = r.objects.iter().find(|o| o.name == "Stop line").unwrap();
            assert!((walk.s.min(r.length - walk.s) - walk.width / 2. - 2.).abs() < 1e-7);
            assert!(((line.s - walk.s).abs() - walk.width / 2. - 3.).abs() < 1e-7);
            assert_eq!(r.signals[0].s, line.s);
        }
    }
    let before = p.clone();
    assert!(apply(&mut p, edit(-1.)).is_err());
    assert_eq!(before, p);
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::RemoveRoad { id: "2".into() }]),
    )?;
    assert!(p.junction_geometry(id).is_none());
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.junction_geometry(id), before.junction_geometry(id));
    apply(
        &mut p,
        json!([{"kind":"junction_geometry","id":id,"geometry":null}]),
    )?;
    assert!(p.junction_geometry(id).is_none());
    Ok(())
}

#[test]
fn a_lane_change_between_junctions_only_moves_the_downstream_curb_rule() -> Result<(), CoreError> {
    use movara_scene::TurnAdjustment;
    let mut p = RoadProject::blank("Two junctions".into());
    add(&mut p, 1, [-320., 0.], [320., 0.])?;
    add(&mut p, 2, [-160., -120.], [-160., 120.])?;
    add(&mut p, 3, [160., -120.], [160., 120.])?;
    let before = apply(
        &mut p,
        json!([
            {"kind":"junction_turns","id":"auto:1+2","prohibited":["1:0:-1:Right"]},
            {"kind":"junction_turns","id":"auto:1+3","prohibited":["1:0:-1:Right"]}
        ]),
    )?;
    let edit:LayoutEdit=serde_json::from_value(json!({"kind":"street_lane_count","road":"1","side":-1,"start":220,"end":355,"count":3,"mode":"shared"})).unwrap();
    let review = p.review_lanes(p.base(), vec![edit.clone()])?;
    assert_eq!(review.len(), 2);
    assert_eq!(review[0].rules[0].status, movara_scene::RuleStatus::Kept);
    assert_eq!(
        review[1].rules[0].status,
        movara_scene::RuleStatus::Remapped
    );
    assert_eq!(review[1].rules[0].suggested.as_ref().unwrap().lane, -3);
    let result = p.transact_build(p.base(), ProjectAction::Apply(vec![edit]))?;
    let [
        TurnAdjustment::RightTurnRestriction {
            junction,
            previous,
            current,
        },
    ] = result.turn_adjustments.as_slice()
    else {
        panic!("Expected one updated restriction")
    };
    assert_eq!(junction, "auto:1+3");
    assert_eq!((previous.lane, current.lane), (-1, -3));
    for (j, key) in result
        .resolved(&p)?
        .junctions
        .iter()
        .zip(["1:0:-1:Right", "1:0:-3:Right"])
    {
        let connection = j.connections.iter().find(|c| c.id == key).unwrap();
        assert!(connection.lane_links.is_empty());
    }
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p.compile()?, result.network);
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), before);
    assert_eq!(p.transact(p.base(), ProjectAction::Redo)?, result.network);
    Ok(())
}
