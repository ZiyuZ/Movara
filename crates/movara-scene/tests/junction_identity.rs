//! One road crosses the same avenue twice. Scan order changes as it is reshaped.
use movara_core::CoreError;
use movara_scene::{JunctionControl, LayoutEdit, ProjectAction, RoadProject, straight_street};

const WEST: &str = "auto:1+2";
const EAST: &str = "auto:1+2:1";

fn path(points: Vec<[f64; 2]>) -> LayoutEdit {
    LayoutEdit::StreetPath {
        id: "2".into(),
        points,
        radii: vec![],
        tangents: vec![],
    }
}

fn both() -> LayoutEdit {
    path(vec![
        [-140., -115.],
        [-140., 90.],
        [100., 90.],
        [100., -115.],
    ])
}

fn one(x: f64) -> LayoutEdit {
    path(vec![[x, 90.], [x, -115.]])
}

fn apply(project: &mut RoadProject, edits: Vec<LayoutEdit>) -> Result<(), CoreError> {
    project.transact(project.base(), ProjectAction::Apply(edits))?;
    Ok(())
}

fn project() -> Result<RoadProject, CoreError> {
    let mut p = RoadProject::blank("Market Street".into());
    let mut edits = vec![];
    for (id, a, b) in [
        (1, [-246., 0.], [210., 0.]),
        (2, [100., 90.], [100., -115.]),
    ] {
        edits.push(LayoutEdit::AddRoad {
            road: Box::new(straight_street(id, a, b, true)?),
            index: None,
        });
    }
    edits.push(both());
    for (id, control) in [
        (WEST, JunctionControl::AllStop),
        (EAST, JunctionControl::Uncontrolled),
    ] {
        edits.push(LayoutEdit::JunctionControl {
            id: id.into(),
            control: Some(control),
        });
    }
    apply(&mut p, edits)?;
    Ok(p)
}

fn reopen(p: &RoadProject) -> RoadProject {
    serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap()
}

fn assert_east(p: &RoadProject) -> Result<(), CoreError> {
    assert_eq!(p.junction_control(WEST), None);
    assert_eq!(
        p.junction_control(EAST),
        Some(JunctionControl::Uncontrolled)
    );
    let layout = p.resolved_layout()?;
    assert_eq!(layout.junctions.len(), 1);
    assert_eq!(layout.junctions[0].id, EAST);
    let build = p.build()?;
    assert!(build.topology.arms.contains_key(EAST));
    assert!(!build.topology.arms.contains_key(WEST));
    Ok(())
}

#[test]
fn removing_first_crossing_keeps_second_even_when_moved() -> Result<(), CoreError> {
    for x in [100., 100.25] {
        let mut p = project()?;
        apply(&mut p, vec![one(x)])?;
        assert_east(&p)?;
        assert_east(&p.clone_project())?;
        let mut p = reopen(&p);
        assert_east(&p)?;
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.junction_control(WEST), Some(JunctionControl::AllStop));
        assert_eq!(
            p.junction_control(EAST),
            Some(JunctionControl::Uncontrolled)
        );
        let mut p = reopen(&p);
        p.transact(p.base(), ProjectAction::Redo)?;
        assert_east(&p)?;
    }
    Ok(())
}

#[test]
fn inserting_before_existing_site_never_reuses_deleted_identity() -> Result<(), CoreError> {
    let mut p = project()?;
    apply(&mut p, vec![one(100.)])?;
    let mut p = reopen(&p);
    apply(&mut p, vec![both()])?;
    let resolved = p.resolved_layout()?;
    assert_eq!(resolved.junctions[0].id, "auto:1+2:2");
    assert_eq!(resolved.junctions[1].id, EAST);
    assert_eq!(p.junction_control("auto:1+2:2"), None);
    assert_eq!(
        p.junction_control(EAST),
        Some(JunctionControl::Uncontrolled)
    );
    drop(resolved);
    let saved = p.clone();
    assert!(
        apply(
            &mut p,
            vec![LayoutEdit::JunctionControl {
                id: WEST.into(),
                control: Some(JunctionControl::AllStop)
            }]
        )
        .is_err()
    );
    assert_eq!(p, saved);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_east(&p)?;
    Ok(())
}

#[test]
fn legacy_layout_gets_ids_before_its_first_reshape() -> Result<(), CoreError> {
    let mut value = serde_json::to_value(project()?).unwrap();
    value.as_object_mut().unwrap().remove("junction_ids");
    value["history"] = serde_json::json!({"undo":[],"redo":[]});
    let mut p: RoadProject = serde_json::from_value(value).unwrap();
    apply(&mut p, vec![one(100.)])?;
    assert_east(&p)?;
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.junction_control(WEST), Some(JunctionControl::AllStop));
    let mut p = reopen(&p);
    p.transact(p.base(), ProjectAction::Redo)?;
    assert_east(&p)
}

#[test]
fn ambiguous_reshape_is_atomic() -> Result<(), CoreError> {
    let mut p = project()?;
    let before = p.clone();
    let error = apply(&mut p, vec![one(-20.)]).unwrap_err();
    assert!(
        error.to_string().contains("Ambiguous junction identities"),
        "{error}"
    );
    assert_eq!(p, before);
    Ok(())
}

#[test]
fn lane_review_uses_the_same_surviving_site_as_the_compiler() -> Result<(), CoreError> {
    let mut p = project()?;
    apply(
        &mut p,
        vec![LayoutEdit::JunctionTurns {
            id: EAST.into(),
            prohibited: ["1:0:-1:Right".to_owned()].into(),
        }],
    )?;
    apply(&mut p, vec![one(100.)])?;
    let edits = vec![LayoutEdit::StreetLanes {
        id: "1".into(),
        forward: 2,
        reverse: 1,
    }];
    let (review, batch) = p.prepare_lane_edits(p.base(), edits, Default::default())?;
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].junction, EAST);
    apply(&mut p, batch.unwrap())?;
    assert_east(&p)?;
    assert!(
        p.build()?.topology.movements[EAST]
            .iter()
            .any(|m| m.via.is_none() && m.link.lane == -2)
    );
    Ok(())
}

#[test]
fn unconfigured_crossings_survive_scan_reversal_and_complete_removal() -> Result<(), CoreError> {
    let mut p = project()?;
    apply(
        &mut p,
        [WEST, EAST]
            .into_iter()
            .map(|id| LayoutEdit::JunctionControl {
                id: id.into(),
                control: None,
            })
            .collect(),
    )?;
    let reversed = path(vec![
        [100., -115.],
        [100., 90.],
        [-140., 90.],
        [-140., -115.],
    ]);
    apply(&mut p, vec![reversed])?;
    let ordering = |p: &RoadProject| {
        p.resolved_layout()
            .unwrap()
            .junctions
            .iter()
            .map(|j| j.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ordering(&p), [EAST, WEST]);
    apply(&mut p, vec![one(280.)])?;
    assert!(ordering(&p).is_empty());
    let mut p = reopen(&p);
    apply(&mut p, vec![one(100.)])?;
    assert_eq!(ordering(&p), ["auto:1+2:2"]);
    p.transact(p.base(), ProjectAction::Undo)?;
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(ordering(&p), [EAST, WEST]);
    Ok(())
}

#[test]
fn competing_nearest_matches_are_not_assigned_in_scan_order() -> Result<(), CoreError> {
    let mut p = project()?;
    let before = p.clone();
    // Both new contacts are closest to the eastern crossing.
    let edit = path(vec![[0., -115.], [0., 90.], [120., 90.], [120., -115.]]);
    let error = apply(&mut p, vec![edit]).unwrap_err();
    assert!(
        error.to_string().contains("Ambiguous junction identities"),
        "{error}"
    );
    assert_eq!(p, before);
    Ok(())
}

#[test]
fn a_stale_or_duplicate_identity_in_saved_data_cannot_bind_a_control() -> Result<(), CoreError> {
    for (field, value) in [
        ("number", serde_json::json!(0)),
        ("xy", serde_json::json!([99., 0.])),
    ] {
        let mut data = serde_json::to_value(project()?).unwrap();
        data["junction_ids"][WEST]["active"][1][field] = value;
        let p: RoadProject = serde_json::from_value(data).unwrap();
        assert!(p.resolved_layout().is_err());
        assert!(p.build().is_err());
    }
    Ok(())
}
