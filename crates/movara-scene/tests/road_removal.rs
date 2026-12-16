use movara_core::CoreError;
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

fn delete(ids: &[&str]) -> ProjectAction {
    ProjectAction::Apply(vec![LayoutEdit::DeleteRoads {
        ids: ids.iter().map(|s| s.to_string()).collect(),
    }])
}

fn verify_history(mut p: RoadProject, original: &RoadProject) -> Result<(), CoreError> {
    let after = p.layout().clone();
    p = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), original.layout());
    p.transact(p.base(), ProjectAction::Redo)?;
    assert_eq!(p.layout(), &after);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), original.layout());
    Ok(())
}

#[test]
fn direct_fork_keeps_the_unselected_exit_and_dissolves_the_last_branch() -> Result<(), CoreError> {
    let original =
        RoadProject::from_xodr("Direct", include_str!("fixtures/direct_fork.xodr").into())?;
    let mut p = original.clone();
    let build = p.transact_build(p.base(), delete(&["2"]))?;
    assert_eq!(build.topology.imported["11"].len(), 1);
    let out = RoadProject::from_xodr("Export", p.export_xodr()?.xml)?;
    let j = &out.layout().junctions[0];
    assert_eq!(j.connections[0].connecting_road, "3");
    assert_eq!(j.connections[0].lane_links[0].overlap_zone, Some(12.));
    verify_history(p, &original)?;
    for ids in [vec!["2", "3"], vec!["1"]] {
        let mut p = original.clone();
        p.transact(p.base(), delete(&ids))?;
        assert!(p.layout().junctions.is_empty());
        assert!(
            p.layout()
                .roads
                .iter()
                .all(|r| r.successor.is_none() && r.predecessor.is_none())
        );
        verify_history(p, &original)?;
    }
    Ok(())
}

#[test]
fn ordinary_fork_only_loses_the_dependent_connector() -> Result<(), CoreError> {
    let original = RoadProject::from_xodr(
        "Connector",
        include_str!("fixtures/connector_fork.xodr").into(),
    )?;
    for id in ["A", "B", "C"] {
        let mut p = original.clone();
        p.transact(p.base(), delete(&[id]))?;
        let l = p.layout();
        assert_eq!(l.roads.len(), if id == "C" { 2 } else { 1 });
        assert!(l.junctions.is_empty());
        assert!(
            l.roads
                .iter()
                .all(|r| r.id != "C" && r.successor.is_none() && r.predecessor.is_none())
        );
        RoadProject::from_xodr("Export", p.export_xodr()?.xml)?;
        verify_history(p, &original)?;
    }
    Ok(())
}

#[test]
fn missing_road_rejects_the_entire_set() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Direct", include_str!("fixtures/direct_fork.xodr").into())?;
    let original = p.clone();
    assert!(p.transact(p.base(), delete(&["1", "missing"])).is_err());
    assert_eq!(p, original);
    Ok(())
}

#[test]
fn unlink_one_end_preserves_internal_section_links_and_other_contact() -> Result<(), CoreError> {
    let mut xml = String::from("<OpenDRIVE><header revMajor=\"1\" revMinor=\"4\"/>");
    for i in 1..=3 {
        let prior = if i > 1 {
            format!(
                r#"<predecessor elementType="road" elementId="{}" contactPoint="end"/>"#,
                i - 1
            )
        } else {
            String::new()
        };
        let next = if i < 3 {
            format!(
                r#"<successor elementType="road" elementId="{}" contactPoint="start"/>"#,
                i + 1
            )
        } else {
            String::new()
        };
        let mut sections = String::new();
        for s in [0, 30] {
            let pred = if s == 30 || i > 1 {
                r#"<predecessor id="-1"/>"#
            } else {
                ""
            };
            let succ = if s == 0 || i < 3 {
                r#"<successor id="-1"/>"#
            } else {
                ""
            };
            sections += &format!(
                r#"<laneSection s="{s}"><center><lane id="0" type="none"/></center><right>
                <lane id="-1" type="driving"><link>{pred}{succ}</link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection>"#
            );
        }
        xml += &format!(
            r#"<road id="{i}" length="60" junction="-1"><link>{prior}{next}</link>
          <planView><geometry s="0" x="{}" y="0" hdg="0" length="60"><line/></geometry></planView>
          <lanes>{sections}</lanes></road>"#,
            (i - 1) * 60
        );
    }
    xml += "</OpenDRIVE>";
    let original = RoadProject::from_xodr("Chain", xml)?;
    for end in ["1", "3"] {
        let mut p = original.clone();
        p.transact(p.base(), delete(&[end]))?;
        let exported = RoadProject::from_xodr("Export", p.export_xodr()?.xml)?;
        for layout in [p.layout(), exported.layout()] {
            let road = layout.roads.iter().find(|r| r.id == "2").unwrap();
            assert_eq!(road.predecessor.is_none(), end == "1");
            assert_eq!(road.successor.is_none(), end == "3");
            let first = &road.lane_sections[0].right[0];
            let last = &road.lane_sections[1].right[0];
            assert_eq!(first.predecessors.is_empty(), end == "1");
            assert_eq!(last.successors.is_empty(), end == "3");
            assert_eq!(first.successors.permanent, [-1]);
            assert_eq!(last.predecessors.permanent, [-1]);
        }
        verify_history(p, &original)?;
    }
    Ok(())
}

#[test]
fn direct_branch_undo_restores_explicit_turn_restrictions() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Direct", include_str!("fixtures/direct_fork.xodr").into())?;
    let b = p.build()?;
    let m = &b.topology.imported["11"][0];
    let net = b.network.unwrap();
    let via = net.driving_lanes[m.to].key.clone();
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::ImportedTurn {
            id: "11".into(),
            from: net.driving_lanes[m.from].key.clone(),
            via: via.clone(),
            allowed: false,
        }]),
    )?;
    let blocked = p.clone();
    let result = p.transact_build(p.base(), delete(&[&via.road_id]))?;
    assert_eq!(result.topology.imported["11"].len(), 1);
    assert!(result.topology.imported["11"][0].allowed);
    assert!(p.layout().junctions[0].blocked_entries.is_empty());
    verify_history(p, &blocked)?;
    Ok(())
}
