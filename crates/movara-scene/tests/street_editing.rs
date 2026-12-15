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
    assert!(
        apply(
            &mut p,
            json!([{"kind":"insert_street_point","id":"1","station":14}])
        )
        .is_err()
    );
    assert_eq!(p, moved);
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
