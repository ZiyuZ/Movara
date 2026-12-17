use movara_core::CoreError;
use movara_scene::{
    ApproachLayout, JunctionGeometry, LayoutEdit, ProjectAction, RoadProject, SceneBuild,
};
fn edit(p: &mut RoadProject, changes: Vec<LayoutEdit>) -> Result<SceneBuild, CoreError> {
    p.transact_build(p.base(), ProjectAction::Apply(changes))
}
fn grid() -> Result<RoadProject, CoreError> {
    let mut p = RoadProject::blank("Grid".into());
    for (a, b) in [([-100., 0.], [100., 0.]), ([0., -100.], [0., 100.])] {
        let add = p.draw_street(a, None, b, true, [2, 2])?;
        edit(&mut p, vec![add])?;
    }
    Ok(p)
}

#[test]
fn each_circulating_lane_can_reach_all_matching_exits() -> Result<(), CoreError> {
    for lanes in [2, 3] {
        let mut p = RoadProject::blank("Ring".into());
        let scene = edit(
            &mut p,
            vec![LayoutEdit::CreateRoundabout {
                center: [0., 0.],
                radius: 56.,
                arms: 4,
                lanes,
                width: 4.,
                length: 90.,
                rotation: 0.,
                crossing: true,
            }],
        )?;
        let net = scene.network.unwrap();
        assert_eq!(net.entry_lanes.len(), lanes * 4);
        for &start in &net.entry_lanes {
            let mut visited = std::collections::BTreeSet::new();
            let mut pending = vec![start];
            while let Some(i) = pending.pop() {
                if visited.insert(i) {
                    pending.extend(net.driving_lanes[i].successors.iter().copied());
                }
            }
            let reached = net
                .exit_lanes
                .iter()
                .filter(|i| visited.contains(i))
                .collect::<Vec<_>>();
            assert_eq!(reached.len(), 4);
            for &i in reached {
                assert_eq!(
                    net.driving_lanes[i].key.lane_id,
                    -net.driving_lanes[start].key.lane_id
                );
            }
        }
        let updated = edit(
            &mut p,
            vec![LayoutEdit::ResizeRoundabout {
                id: "1".into(),
                radius: 64.,
                width: Some(4.25),
            }],
        )?;
        assert_eq!(updated.network.unwrap().entry_lanes.len(), lanes * 4);
    }
    Ok(())
}

#[test]
fn approach_overrides_and_exact_cut_origins() -> Result<(), CoreError> {
    let mut p = grid()?;
    let id = p.resolved_layout()?.junctions[0].id.clone();
    let old = p.build()?;
    let arm = ApproachLayout {
        road: "1".into(),
        side: -1,
        visit: 0,
        geometry: JunctionGeometry {
            clearance: 10.,
            crossing_offset: 3.,
            stop_gap: 2.,
        },
        crossing: Some(5.),
    };
    let changed = edit(
        &mut p,
        vec![LayoutEdit::JunctionApproaches {
            id: id.clone(),
            approaches: vec![arm],
        }],
    )?;
    assert!(old.resolved(&p).is_err());
    assert!((old.spans["1"].end - changed.spans["1"].end - 4.).abs() < 1e-6);
    assert_eq!(old.spans["1@1"], changed.spans["1@1"]);
    let first = &changed.resolved(&p)?.roads[0];
    let crossing = first
        .objects
        .iter()
        .find(|w| w.object_type == "crosswalk")
        .unwrap();
    assert_eq!(crossing.width, 5.);
    assert!((first.length - crossing.s - 5.5).abs() < 1e-6);
    assert!((first.length - first.signals[0].s - 10.).abs() < 1e-6);
    let split = edit(
        &mut p,
        vec![LayoutEdit::SplitStreet {
            id: "1".into(),
            station: 30.,
            new_id: "3".into(),
        }],
    )?;
    let new_id = &split.resolved(&p)?.junctions[0].id;
    assert_eq!(p.junction_approaches(new_id)[0].road, "3");
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?, changed.network);
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?, old.network);
    Ok(())
}

#[test]
fn paint_is_clipped_to_each_piece_and_undo_restores_the_original() -> Result<(), CoreError> {
    let mut p = grid()?;
    let before = p.clone();
    let range = |start, end| LayoutEdit::StreetMarkingRange {
        road: "1".into(),
        lane: -1,
        start,
        end,
        pattern: "solid".into(),
        color: "yellow".into(),
        width: 0.19,
    };
    assert!(edit(&mut p, vec![range(60., 30.)]).is_err());
    let scene = edit(&mut p, vec![range(30., 170.)])?;
    let marks = &p.layout().roads[0].lane_sections[0].right[0].road_marks;
    assert_eq!(marks.len(), 3);
    assert_eq!(marks[1].lane_change, "none");
    let pieces = scene.resolved(&p)?;
    for id in ["1", "1@1"] {
        let road = pieces.roads.iter().find(|r| r.id == id).unwrap();
        let m = &road.lane_sections[0].right[0].road_marks;
        let station = if id == "1" { 30. } else { 170. };
        let at = station - scene.spans[id].start;
        let change = m
            .iter()
            .position(|v| (v.s_offset - at).abs() < 1e-7)
            .unwrap();
        assert_eq!(m[change - usize::from(id != "1")].color, "yellow");
        assert_eq!(m[change - usize::from(id == "1")].kind, "broken");
        assert!(
            m.iter()
                .all(|v| v.s_offset >= 0. && v.s_offset < road.length)
        );
        if id == "1" {
            assert_eq!(m.last().unwrap().kind, "none");
        }
    }
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(before.layout(), p.layout());
    Ok(())
}

#[test]
fn split_join_and_insert_keep_the_smooth_alignment() -> Result<(), CoreError> {
    use movara_core::road_layout::RoadTangent;
    for mixed in [false, true] {
        let mut p = RoadProject::blank("Smooth".into());
        let add = p.draw_street([0., 0.], None, [160., 0.], true, [2, 2])?;
        edit(&mut p, vec![add])?;
        let mut points = vec![[0., 0.], [80., 20.], [160., 0.]];
        let mut tangents = vec![None, Some(RoadTangent::Linked([0., 25., 25.])), None];
        let mut radii = vec![];
        if mixed {
            points.push([240., 0.]);
            tangents.push(None);
            radii = vec![None, Some(20.)];
        }
        edit(
            &mut p,
            vec![LayoutEdit::StreetPath {
                id: "1".into(),
                points,
                radii,
                tangents,
            }],
        )?;
        let old = p.layout().roads[0].clone();
        let check = |p: &RoadProject| -> Result<(), CoreError> {
            let new = &p.layout().roads[0];
            assert!((new.length - old.length).abs() < 0.02);
            for i in 0..101 {
                let t = i as f64 / 100.;
                let a = old.eval_reference_line(t * old.length)?.position;
                let b = new.eval_reference_line(t * new.length)?.position;
                assert!((a.x - b.x).hypot(a.y - b.y) < 0.01);
            }
            Ok(())
        };
        edit(
            &mut p,
            vec![LayoutEdit::InsertStreetPoint {
                id: "1".into(),
                station: 50.,
            }],
        )?;
        check(&p)?;
        p.transact(p.base(), ProjectAction::Undo)?;
        edit(
            &mut p,
            vec![LayoutEdit::SplitStreet {
                id: "1".into(),
                station: 50.,
                new_id: "2".into(),
            }],
        )?;
        let a = &p.layout().roads[0];
        let b = &p.layout().roads[1];
        assert!((a.eval_reference_line(a.length)?.heading - b.geometries[0].hdg).abs() < 1e-6);
        edit(
            &mut p,
            vec![LayoutEdit::MergeStreets {
                id: "1".into(),
                other: "2".into(),
            }],
        )?;
        check(&p)?;
        for _ in 0..2 {
            p.transact(p.base(), ProjectAction::Undo)?;
        }
        assert_eq!(old, p.layout().roads[0]);
    }
    Ok(())
}

#[test]
fn optional_sidewalks_follow_continuations_turns_and_tapers() -> Result<(), CoreError> {
    for (left, right) in [(false, false), (true, false), (false, true)] {
        let mut p = RoadProject::blank("Walks".into());
        let add = p.draw_street([-150., 0.], None, [0., 0.], true, [2, 1])?;
        edit(&mut p, vec![add])?;
        edit(
            &mut p,
            vec![LayoutEdit::StreetWalks {
                id: "1".into(),
                left,
                right,
            }],
        )?;
        let add = p.draw_street([0., 0.], None, [160., 0.], true, [1, 1])?;
        let scene = edit(&mut p, vec![add])?;
        for part in &scene.resolved(&p)?.roads {
            let s = &part.lane_sections[0];
            assert_eq!(s.left.iter().any(|l| l.lane_type == "sidewalk"), left);
            assert_eq!(s.right.iter().any(|l| l.lane_type == "sidewalk"), right);
        }
        let add = p.draw_street([160., 130.], None, [160., 0.], true, [1, 1])?;
        let scene = edit(&mut p, vec![add])?;
        let net = scene.network.unwrap();
        assert_eq!(net.sidewalks.is_empty(), !left && !right);
        assert!(!net.driving_lanes.is_empty());
    }
    Ok(())
}

#[test]
fn sidewalks_gate_generated_crossings_and_restore_after_undo() -> Result<(), CoreError> {
    let mut p = grid()?;
    let original = p.compile()?;
    let scene = edit(
        &mut p,
        vec![LayoutEdit::StreetWalks {
            id: "1".into(),
            left: false,
            right: true,
        }],
    )?;
    let layout = scene.resolved(&p)?;
    for r in layout
        .roads
        .iter()
        .filter(|r| scene.spans.contains_key(&r.id))
    {
        assert_eq!(
            r.objects.iter().any(|o| o.object_type == "crosswalk"),
            scene.spans[&r.id].road == "2"
        );
    }
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?, original);
    Ok(())
}

#[test]
fn taper_owns_its_narrow_curb_before_and_after_a_split() -> Result<(), CoreError> {
    use movara_core::{
        LaneKey,
        road_layout::{LaneTaper, TaperMode},
    };
    for station in [40., 150.] {
        let mut p = RoadProject::blank("Merge".into());
        let add = p.draw_street([0., 0.], None, [200., 0.], true, [2, 1])?;
        edit(&mut p, vec![add])?;
        let taper = LaneTaper {
            wide: 70.,
            tip: 110.,
            mode: TaperMode::Shared,
        };
        let before = edit(
            &mut p,
            vec![LayoutEdit::StreetTapers {
                road: "1".into(),
                lane: -2,
                tapers: vec![taper],
            }],
        )?;
        let key = LaneKey {
            opposite: false,
            road_id: "1@2".into(),
            section_index: 0,
            lane_id: -1,
        };
        assert_eq!(before.source_marking(&key).lane_id, -2);
        assert_eq!(before.source_lane(&key).lane_id, -1);
        assert_eq!(
            before.source_lane(&LaneKey { lane_id: -2, ..key }).lane_id,
            -3
        );
        let split = |station| LayoutEdit::SplitStreet {
            id: "1".into(),
            new_id: "2".into(),
            station,
        };
        assert!(edit(&mut p, vec![split(90.)]).is_err());
        edit(&mut p, vec![split(station)])?;
        let section = &p.layout().roads[1].lane_sections[0];
        assert_eq!(section.right.len(), if station > 110. { 2 } else { 3 });
        let merged = edit(
            &mut p,
            vec![LayoutEdit::MergeStreets {
                id: "1".into(),
                other: "2".into(),
            }],
        )?;
        assert_eq!(
            p.layout().roads[0].lane_sections[0].right[1].tapers,
            vec![taper]
        );
        assert_eq!(
            before.network.as_ref().unwrap().entry_lanes,
            merged.network.unwrap().entry_lanes
        );
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.transact(p.base(), ProjectAction::Undo)?, before.network);
    }
    Ok(())
}

#[test]
fn reverse_merge_reflects_painted_ranges_and_swaps_sides() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Reverse".into());
    for (a, b) in [(0., 100.), (250., 100.)] {
        let add = p.draw_street([a, 0.], None, [b, 0.], false, [2, 2])?;
        edit(&mut p, vec![add])?;
    }
    edit(
        &mut p,
        vec![LayoutEdit::StreetMarkingRange {
            road: "2".into(),
            lane: 1,
            start: 30.,
            end: 55.,
            pattern: "solid solid".into(),
            color: "yellow".into(),
            width: 0.17,
        }],
    )?;
    let before = p.layout().clone();
    edit(
        &mut p,
        vec![LayoutEdit::MergeStreets {
            id: "1".into(),
            other: "2".into(),
        }],
    )?;
    let section = &p.layout().roads[0].lane_sections[0];
    let marks = &section.right[0].road_marks;
    assert_eq!(
        marks.iter().map(|m| m.s_offset).collect::<Vec<_>>(),
        vec![0., 195., 220.]
    );
    assert_eq!(marks[1].kind, "solid solid");
    assert_eq!(section.left[0].road_marks.len(), 1);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &before);
    Ok(())
}

#[test]
fn resize_moves_the_radial_end_of_a_curved_approach_only() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Ring".into());
    edit(
        &mut p,
        vec![LayoutEdit::CreateRoundabout {
            center: [0., 0.],
            radius: 46.,
            arms: 4,
            lanes: 2,
            width: 4.,
            length: 110.,
            rotation: 0.,
            crossing: true,
        }],
    )?;
    edit(
        &mut p,
        vec![LayoutEdit::StreetPath {
            id: "2".into(),
            points: vec![[156., 10.], [113., 0.], [46., 0.]],
            radii: vec![Some(40.)],
            tangents: vec![],
        }],
    )?;
    let old = p.layout().clone();
    let build = edit(
        &mut p,
        vec![LayoutEdit::ResizeRoundabout {
            id: "1".into(),
            radius: 54.,
            width: Some(4.),
        }],
    )?;
    let r = &p.layout().roads[1];
    assert_eq!(&r.control_points[..2], &old.roads[1].control_points[..2]);
    assert!((r.control_points[2][0] - 54.).abs() < 1e-7);
    assert_eq!(build.network.unwrap().entry_lanes.len(), 8);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &old);
    Ok(())
}

#[test]
fn willow_circle_rebuilds_from_the_project_and_replays_each_edit() -> Result<(), CoreError> {
    let mut p: RoadProject = serde_json::from_str(include_str!(
        "../../../assets/maps/WillowCircle.movara.json"
    ))
    .unwrap();
    let before = p.compile()?.unwrap();
    assert_eq!(before.junction_centers.len(), 5);
    assert_eq!(p.junction_approaches("auto:2+6")[0].crossing, Some(5.));
    let right = &p.layout().roads[4].lane_sections[0].right;
    assert_eq!([right[2].tapers.len(), right[3].tapers.len()], [2, 2]);
    for _ in 0..4 {
        p.transact(p.base(), ProjectAction::Undo)?;
    }
    assert!(p.layout().roads.is_empty());
    for _ in 0..4 {
        p.transact(p.base(), ProjectAction::Redo)?;
    }
    assert_eq!(p.compile()?.unwrap(), before);
    Ok(())
}
