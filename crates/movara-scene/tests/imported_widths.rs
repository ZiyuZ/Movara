use movara_core::{CoreError, road_layout::CubicPoly};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

fn project() -> Result<RoadProject, CoreError> {
    RoadProject::from_xodr("width",r#"<OpenDRIVE><header revMajor="1" revMinor="4"/>
    <road id="r" length="100" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
    <lanes><laneSection s="0"><center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving"><link><successor id="-1"/></link><width sOffset="0" a="3" b="0" c="0" d="0"/></lane></right>
    </laneSection><laneSection s="40"><center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving"><link><predecessor id="-1"/></link>
    <width sOffset="0" a="3" b="0.02" c="0.001" d="-0.00001"/>
    <width sOffset="20" a="3.72" b="0.048" c="-0.0006" d="0"/>
    <roadMark sOffset="0" type="solid" width="0.15" color="white"/></lane>
    <lane id="-2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane></right>
    </laneSection></lanes></road></OpenDRIVE>"#.into())
}
fn widths(lane: i32, points: Vec<[f64; 2]>) -> LayoutEdit {
    LayoutEdit::ImportedLaneWidths {
        road: "r".into(),
        section: 1,
        lane,
        points,
    }
}
fn at(ps: &[CubicPoly], s: f64) -> (f64, f64) {
    let p = ps[ps.partition_point(|p| p.s0 <= s) - 1];
    (p.eval(s), p.deriv(s))
}
#[test]
fn edit_imported_profiles_without_changing_seams_or_source() -> Result<(), CoreError> {
    let mut p = project()?;
    let before = p.layout().clone();
    let original = &before.roads[0].lane_sections[1].right[0].widths;
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![
                widths(-1, vec![[15., 4.8], [36., 3.1]]),
                widths(-2, vec![[15., 2.5]]),
            ]),
        )?
        .unwrap();
    assert_eq!(net.driving_lanes[0].successors, [1]);
    let walk = net
        .road_surfaces
        .iter()
        .find(|s| s.key.lane_id == -2)
        .unwrap();
    let i = walk.stations.iter().position(|&s| s == 15.).unwrap();
    assert!((walk.inner_boundary[i].y + 4.8).abs() < 1e-8);
    assert!((walk.outer_boundary[i].y + 7.3).abs() < 1e-8);
    assert!(
        net.road_markings
            .iter()
            .any(|m| m.polyline.iter().any(|p| (p.y + 4.8).abs() < 1e-8))
    );
    assert_eq!(
        &p.layout().roads[0].lane_sections[1].right[0].widths,
        original
    );
    let resolved = p.resolved_layout()?;
    let sections = &resolved.roads[0].lane_sections;
    assert_eq!(sections[0], before.roads[0].lane_sections[0]);
    let edited = &sections[1].right[0].widths;
    assert!(edited.iter().any(|p| p.s0 == 20.));
    for (s, w) in [(0., 3.), (15., 4.8), (36., 3.1), (60., at(original, 60.).0)] {
        let (value, slope) = at(edited, s);
        assert!((value - w).abs() < 1e-9);
        assert!((slope - at(original, s).1).abs() < 1e-9);
    }
    let mut saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(saved.compile()?.unwrap().road_surfaces, net.road_surfaces);
    saved.transact(saved.base(), ProjectAction::Undo)?;
    assert_eq!(saved.layout(), &before);
    saved.transact(saved.base(), ProjectAction::Redo)?;
    assert_eq!(saved.layout(), p.layout());
    saved.transact(
        saved.base(),
        ProjectAction::Apply(vec![widths(-1, vec![]), widths(-2, vec![])]),
    )?;
    assert_eq!(saved.layout(), &before);
    Ok(())
}

#[test]
fn invalid_section_edits_are_atomic() -> Result<(), CoreError> {
    let mut p = project()?;
    let before = p.clone();
    for bad in [
        vec![[0., 3.]],
        vec![[60., 3.]],
        vec![[20., 4.], [20.05, 3.]],
        vec![[15., -2.]],
    ] {
        assert!(
            p.transact(
                p.base(),
                ProjectAction::Apply(vec![widths(-2, vec![[22., 3.]]), widths(-1, bad)])
            )
            .is_err()
        );
        assert_eq!(p, before);
    }
    Ok(())
}

#[test]
fn one_seam_target_edits_both_sides_and_preserves_local_overrides() -> Result<(), CoreError> {
    let mut p = project()?;
    let set = |width| LayoutEdit::ImportedSeamWidth {
        road: "r".into(),
        section: 0,
        lane: -1,
        width,
    };
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![widths(-1, vec![[15., 4.5]])]),
    )?;
    let before = p.layout().clone();
    let change = || ProjectAction::Apply(vec![set(Some(4.2))]);
    let net = p.transact(p.base(), change())?;
    let resolved = p.resolved_layout()?;
    let lanes = &resolved.roads[0].lane_sections;
    for (i, s, slope) in [(0, 40., 0.), (1, 0., 0.02)] {
        let (value, derivative) = at(&lanes[i].right[0].widths, s);
        assert!((value - 4.2).abs() < 1e-9);
        assert!((derivative - slope).abs() < 1e-9);
        assert_eq!(
            before.roads[0].lane_sections[i].right[0].widths,
            p.layout().roads[0].lane_sections[i].right[0].widths
        );
    }
    assert!((at(&lanes[1].right[0].widths, 15.).0 - 4.5).abs() < 1e-9);
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p.compile()?, net);
    let accepted = p.clone();
    for invalid in [
        set(Some(0.)),
        LayoutEdit::ImportedSeamWidth {
            road: "r".into(),
            section: 1,
            lane: -2,
            width: Some(3.),
        },
    ] {
        assert!(
            p.transact(p.base(), ProjectAction::Apply(vec![invalid]))
                .is_err()
        );
        assert_eq!(p, accepted);
    }
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &before);
    p.transact(p.base(), change())?;
    p.transact(p.base(), ProjectAction::Apply(vec![set(None)]))?;
    assert_eq!(p.layout(), &before);
    Ok(())
}

#[test]
fn seams_require_a_unique_reciprocal_link_and_matching_widths() -> Result<(), CoreError> {
    let mut road = project()?.layout().roads[0].clone();
    let seams = |road: &movara_core::road_layout::RoadSpec| movara_scene::width_seams(road).len();
    assert_eq!(seams(&road), 1);
    road.lane_sections[1].right[0].predecessors = Default::default();
    assert_eq!(seams(&road), 0);
    road.lane_sections[1].right[0].predecessors = (-1).into();
    road.lane_sections[1].right[1].predecessors = (-1).into();
    assert_eq!(seams(&road), 0);
    road.lane_sections[1].right[1].predecessors = Default::default();
    road.lane_sections[1].right[0].widths[0].a += 0.2;
    assert_eq!(seams(&road), 0);
    Ok(())
}
