use movara_core::{CoreError, RoadNetwork};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

fn apply(p: &mut RoadProject, edits: Vec<LayoutEdit>) -> Result<RoadNetwork, CoreError> {
    Ok(p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap())
}
fn draw(
    p: &mut RoadProject,
    a: [f64; 2],
    b: [f64; 2],
    counts: [usize; 2],
) -> Result<RoadNetwork, CoreError> {
    let edits = p.draw_connection(a, None, b, false, counts, None)?;
    apply(p, edits)
}
fn width(road: &str, lane: i32, w: f64) -> LayoutEdit {
    LayoutEdit::LaneWidths {
        road: road.into(),
        lane,
        points: vec![[0., w]],
    }
}

fn check_seams(net: &RoadNetwork) {
    for pair in &net.sidewalk_links {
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
    for l in &net.driving_lanes {
        for &to in &l.successors {
            let a = l.polyline.last().unwrap();
            let b = net.driving_lanes[to].polyline[0];
            if l.key.lane_id.abs() == 1 && net.driving_lanes[to].key.lane_id.abs() == 1 {
                assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
            }
        }
    }
}
#[test]
fn connect_different_sidewalks_from_either_end() -> Result<(), CoreError> {
    for reverse in [false, true] {
        let mut p = RoadProject::blank("Widths".into());
        draw(&mut p, [-100., 0.], [0., 0.], [1, 1])?;
        draw(&mut p, [240., 0.], [140., 0.], [1, 1])?;
        apply(
            &mut p,
            vec![LayoutEdit::StreetSidewalks {
                id: "2".into(),
                left: 5.,
                right: 1.5,
            }],
        )?;
        let original = p.layout().roads.clone();
        let mut ends = [[0., 0.], [140., 0.]];
        if reverse {
            ends.reverse();
        }
        let net = draw(&mut p, ends[0], ends[1], [1, 1])?;
        assert_eq!(p.layout().roads[..2], original);
        assert_eq!(net.sidewalk_links.len(), 4);
        check_seams(&net);
        let new = &p.layout().roads[2];
        let r = new.lane_sections[0].right.last().unwrap();
        let ends = [r.widths[0].a, r.widths.last().unwrap().a];
        assert_eq!(ends, if reverse { [1.5, 2.] } else { [2., 5.] });
        let mut saved: RoadProject =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(saved.compile()?.unwrap(), net);
        saved.transact(saved.base(), ProjectAction::Undo)?;
        assert_eq!(saved.layout().roads, original);
    }
    Ok(())
}

#[test]
fn changing_a_single_lane_blends_only_the_compiled_join() -> Result<(), CoreError> {
    for end in [[100., 0.], [0., 100.]] {
        for flip in [false, true] {
            let mut p = RoadProject::blank("Link".into());
            draw(&mut p, [-100., 0.], [0., 0.], [1, 1])?;
            let (a, b) = if flip {
                (end, [0., 0.])
            } else {
                ([0., 0.], end)
            };
            let before = draw(&mut p, a, b, [1, 1])?;
            let other = p.layout().roads[1].clone();
            let after = apply(&mut p, vec![width("1", -1, 4.5), width("1", 2, 5.)])?;
            assert_eq!(p.layout().roads[1], other);
            check_seams(&after);
            let merged = apply(
                &mut p,
                serde_json::from_value(
                    serde_json::json!([{"kind":"merge_streets","id":"1","other":"2"}]),
                )
                .unwrap(),
            )?;
            assert_eq!(merged.sidewalks.len(), 2);
            let s = &p.layout().roads[0].lane_sections[0];
            assert_eq!(s.right[0].widths.last().unwrap().a, 3.5);
            assert_eq!(s.left[1].widths.last().unwrap().a, 2.);
            assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), after);
            assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), before);
        }
    }
    Ok(())
}

#[test]
fn sidewalks_and_motor_lanes_transition_together_across_multiple_stages() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Taper".into());
    draw(&mut p, [-100., 0.], [0., 0.], [1, 1])?;
    draw(&mut p, [160., 0.], [260., 0.], [3, 2])?;
    apply(
        &mut p,
        vec![width("2", -4, 5.), width("2", 3, 3.5), width("2", -1, 4.)],
    )?;
    let net = draw(&mut p, [0., 0.], [160., 0.], [1, 1])?;
    check_seams(&net);
    assert_eq!(p.layout().roads.len(), 4);
    assert_eq!(
        p.layout().roads[2].lane_sections[0]
            .right
            .last()
            .unwrap()
            .widths
            .last()
            .unwrap()
            .a,
        3.5
    );
    Ok(())
}
