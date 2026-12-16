use movara_core::CoreError;
use movara_scene::{
    LayoutEdit, ProjectAction, RoadProject, RuleStatus, StreetLink, TurnAdjustment,
};

const CROSS: &str = "auto:1+2";

fn junction(restrictions: &[&str]) -> Result<RoadProject, CoreError> {
    let mut p = RoadProject::blank("Review".into());
    for (a, b) in [([-130., 0.], [130., 0.]), ([0., -130.], [0., 130.])] {
        let road = p.draw_street(a, None, b, true, [2, 2])?;
        p.transact(p.base(), ProjectAction::Apply(vec![road]))?;
    }
    let rules = LayoutEdit::JunctionTurns {
        id: CROSS.into(),
        prohibited: restrictions.iter().map(|key| key.to_string()).collect(),
    };
    p.transact(p.base(), ProjectAction::Apply(vec![rules]))?;
    Ok(p)
}

fn widen() -> Vec<LayoutEdit> {
    vec![LayoutEdit::StreetLanes {
        id: "1".into(),
        forward: 3,
        reverse: 2,
    }]
}

fn through(lane: i32) -> StreetLink {
    StreetLink {
        visits: [0, 0],
        from: "1".into(),
        lane,
        to: "1".into(),
        target: lane,
    }
}

#[test]
fn last_exit_is_diagnosed_before_commit_and_repairs_are_atomic() -> Result<(), CoreError> {
    let project = junction(&["1:0:-2:Through"])?;
    let mut p = project.clone();
    let base = p.base();
    let (review, batch) = p.prepare_lane_edits(base, widen(), Default::default())?;
    let row = &review[0].rules[0];
    assert_eq!(row.status, RuleStatus::Invalid);
    assert_eq!(row.issue, Some("Keep at least one exit open per approach"));
    assert!(batch.is_none());
    let failed = p.transact(base, ProjectAction::Apply(widen())).unwrap_err();
    assert!(failed.to_string().contains(row.issue.unwrap()));
    assert_eq!(project, p);

    for (choice, status) in [
        (None, RuleStatus::Removed),
        (Some(through(-1)), RuleStatus::Remapped),
    ] {
        let mut p = project.clone();
        let choices = [(CROSS.into(), vec![choice.clone()])].into();
        let (review, batch) = p.prepare_lane_edits(base, widen(), choices)?;
        let row = &review[0].rules[0];
        assert_eq!(row.status, status);
        assert_eq!(row.suggested, choice);
        assert_eq!(project, p);
        let build = p.transact_build(base, ProjectAction::Apply(batch.unwrap()))?;
        assert_eq!(build.base.revision, base.revision + 1);
        let open = &build.topology.movements[CROSS];
        assert!(
            open.iter()
                .any(|m| m.via.is_some() && m.link == through(-2))
        );
        assert_eq!(
            open.iter()
                .any(|m| m.via.is_some() && m.link == through(-1)),
            choice.is_none()
        );
        assert!(
            p.prepare_lane_edits(base, widen(), Default::default())
                .is_err()
        );
        assert_eq!(
            p.transact(p.base(), ProjectAction::Undo)?,
            project.compile()?
        );
    }
    Ok(())
}

#[test]
fn restrictions_follow_destination_even_when_movement_id_is_unchanged() -> Result<(), CoreError> {
    let mut p = junction(&["1:0:-2:Right"])?;
    let base = p.base();
    let edits = vec![LayoutEdit::StreetLanes {
        id: "2".into(),
        forward: 2,
        reverse: 3,
    }];
    let (review, batch) = p.prepare_lane_edits(base, edits, Default::default())?;
    let row = &review[0].rules[0];
    assert_eq!(row.status, RuleStatus::Remapped);
    assert_eq!(row.before.target, 2);
    let to = row.suggested.as_ref().unwrap();
    assert_eq!(to.target, 3);
    let build = p.transact_build(base, ProjectAction::Apply(batch.unwrap()))?;
    assert_eq!(
        build.turn_adjustments,
        [TurnAdjustment::RightTurnRestriction {
            junction: CROSS.into(),
            previous: row.before.clone(),
            current: to.clone(),
        }]
    );
    Ok(())
}

#[test]
fn invalid_choices_are_never_turned_into_a_submit_batch() -> Result<(), CoreError> {
    let p = junction(&["1:0:-2:Through", "1:0:-1:Left"])?;
    let base = p.base();
    for (proposed, issue) in [
        (through(-1), "Two rules use this movement"),
        (through(-4), "Choose the missing lane"),
        (
            StreetLink {
                target: 1,
                ..through(-1)
            },
            "Choose another arm",
        ),
        (
            StreetLink {
                target: -2,
                ..through(-1)
            },
            "Choose an automatic movement",
        ),
    ] {
        let choices = [(CROSS.into(), vec![Some(proposed), Some(through(-1))])].into();
        let (review, batch) = p.prepare_lane_edits(base, widen(), choices)?;
        assert!(batch.is_none());
        assert_eq!(review[0].rules[0].issue, Some(issue));
    }
    for id in [CROSS, "unknown"] {
        assert!(
            p.prepare_lane_edits(base, widen(), [(id.into(), vec![])].into())
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn a_coalescing_manual_link_cannot_disappear_under_a_moved_restriction() -> Result<(), CoreError> {
    let mut p = junction(&["1:0:-2:Right"])?;
    let custom = StreetLink {
        to: "2".into(),
        target: 2,
        ..through(-1)
    };
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::JunctionLinks {
            id: CROSS.into(),
            links: [custom.clone()].into(),
        }]),
    )?;
    let shrink = vec![LayoutEdit::StreetLanes {
        id: "1".into(),
        forward: 1,
        reverse: 2,
    }];
    let base = p.base();
    let (review, batch) = p.prepare_lane_edits(base, shrink.clone(), Default::default())?;
    assert!(batch.is_none());
    assert!(
        review[0]
            .rules
            .iter()
            .all(|row| row.issue == Some("Two rules use this movement"))
    );
    assert!(
        p.transact(base, ProjectAction::Apply(shrink.clone()))
            .is_err()
    );
    assert_eq!(p.base(), base);
    // Keep either side by removing just the other row in the diagram.
    let keep_ban = [(
        CROSS.into(),
        vec![review[0].rules[0].suggested.clone(), None],
    )]
    .into();
    let (_, batch) = p.prepare_lane_edits(base, shrink.clone(), keep_ban)?;
    let restricted = p
        .clone()
        .transact_build(base, ProjectAction::Apply(batch.unwrap()))?;
    assert!(
        restricted.topology.movements[CROSS]
            .iter()
            .any(|m| m.link == custom && m.via.is_none())
    );
    let choices = [(CROSS.into(), vec![None, Some(custom.clone())])].into();
    let (_, batch) = p.prepare_lane_edits(base, shrink, choices)?;
    let final_build = p.transact_build(base, ProjectAction::Apply(batch.unwrap()))?;
    assert!(
        final_build.topology.movements[CROSS]
            .iter()
            .any(|m| m.link == custom && m.via.is_some() && !m.manual)
    );
    Ok(())
}

#[test]
fn manual_alternative_keeps_the_approach_open_until_removed() -> Result<(), CoreError> {
    let mut p = junction(&["1:0:-2:Through"])?;
    let alternative = StreetLink {
        target: -1,
        ..through(-2)
    };
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::JunctionLinks {
            id: CROSS.into(),
            links: [alternative.clone()].into(),
        }]),
    )?;
    let base = p.base();
    let (review, batch) = p.prepare_lane_edits(base, widen(), Default::default())?;
    assert!(
        review[0]
            .rules
            .iter()
            .all(|row| row.status == RuleStatus::Kept)
    );
    let remove_alt = [(CROSS.into(), vec![Some(through(-2)), None])].into();
    let (review, missing) = p.prepare_lane_edits(base, widen(), remove_alt)?;
    assert!(missing.is_none());
    assert_eq!(
        review[0].rules[0].issue,
        Some("Keep at least one exit open per approach")
    );
    assert_eq!(review[0].rules[1].status, RuleStatus::Removed);
    let build = p.transact_build(base, ProjectAction::Apply(batch.unwrap()))?;
    assert!(
        build.topology.movements[CROSS]
            .iter()
            .any(|m| m.link == alternative && m.manual && m.via.is_some())
    );
    Ok(())
}
