use movara_core::{CoreError, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject, StreetLink};

fn edit(p: &mut RoadProject, e: LayoutEdit) -> Result<RoadNetwork, CoreError> {
    Ok(p.transact(p.base(), ProjectAction::Apply(vec![e]))?
        .unwrap())
}
fn cross() -> Result<RoadProject, CoreError> {
    let mut p = RoadProject::blank("Link".into());
    for (a, b) in [([-130., 0.], [130., 0.]), ([0., -130.], [0., 130.])] {
        let r = p.draw_street(a, None, b, true, [2, 2])?;
        edit(&mut p, r)?;
    }
    Ok(p)
}
fn link(lane: i32, to: &str, target: i32) -> StreetLink {
    StreetLink {
        visits: [0; 2],
        from: "1".into(),
        lane,
        to: to.into(),
        target,
    }
}
fn links(added: Vec<StreetLink>) -> LayoutEdit {
    LayoutEdit::JunctionLinks {
        id: "auto:1+2".into(),
        links: added.into_iter().collect(),
    }
}
#[test]
fn drawing_links_changes_real_routes_and_keeps_walking_space() -> Result<(), CoreError> {
    let mut p = cross()?;
    let before = p.compile()?.unwrap();
    let net = edit(
        &mut p,
        links(vec![link(-2, "1", -1), link(-2, "2", -2), link(1, "1", 2)]),
    )?;
    assert_eq!(net.sidewalks, before.sidewalks);
    assert_eq!(net.driving_lanes.len(), before.driving_lanes.len() + 3);
    let resolved = p.resolved_layout()?;
    let mut paths = 0;
    for c in &resolved.junctions[0].connections {
        if !c.id.contains(":manual") {
            continue;
        }
        paths += 1;
        let road = resolved
            .roads
            .iter()
            .find(|r| r.id == c.connecting_road)
            .unwrap();
        for (edge, at, id) in [
            (
                road.predecessor.as_ref().unwrap(),
                0.,
                road.lane_sections[0].right[0].predecessor_id.unwrap(),
            ),
            (
                road.successor.as_ref().unwrap(),
                road.length,
                road.lane_sections[0].right[0].successor_id.unwrap(),
            ),
        ] {
            let other = resolved
                .roads
                .iter()
                .find(|r| r.id == edge.element_id)
                .unwrap();
            let src = road.eval_lane_center(0, -1, at)?;
            let dst = other.eval_lane_center(
                0,
                id,
                if (id < 0) == (at == 0.) {
                    other.length
                } else {
                    0.
                },
            )?;
            assert!(
                (src.position.x - dst.position.x).hypot(src.position.y - dst.position.y) < 1e-6
            );
            assert!((src.heading - dst.heading).cos() > 0.999999);
        }
    }
    assert_eq!(paths, 3);
    let mut reopened: RoadProject =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(reopened.compile()?.unwrap(), net);
    assert_eq!(
        reopened
            .transact(reopened.base(), ProjectAction::Undo)?
            .unwrap(),
        before
    );
    assert_eq!(
        reopened
            .transact(reopened.base(), ProjectAction::Redo)?
            .unwrap(),
        net
    );
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 20,
            ..Default::default()
        },
        42,
    )?;
    for _ in 0..900 {
        world.step(0.02)?;
    }
    Ok(())
}
#[test]
fn invalid_links_do_not_change_the_revision() -> Result<(), CoreError> {
    let mut p = cross()?;
    let base = p.base();
    for bad in [
        link(-1, "1", -1),
        link(-1, "1", 2),
        link(-2, "2", 3),
        link(-2, "missing", 1),
    ] {
        assert!(edit(&mut p, links(vec![bad])).is_err());
        assert_eq!(p.base(), base);
    }
    edit(&mut p, links(vec![link(-2, "1", -1)]))?;
    let base = p.base();
    let error = edit(
        &mut p,
        LayoutEdit::StreetLanes {
            id: "1".into(),
            forward: 1,
            reverse: 2,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("1 (-2) → 1 (-1) at junction auto:1+2"),
        "{error}"
    );
    assert_eq!(p.base(), base);
    edit(&mut p, links(vec![]))?;
    edit(
        &mut p,
        LayoutEdit::StreetLanes {
            id: "1".into(),
            forward: 1,
            reverse: 2,
        },
    )?;
    Ok(())
}
#[test]
fn custom_links_remap_both_ends_when_splitting_an_axis() -> Result<(), CoreError> {
    let mut p = cross()?;
    let net = edit(&mut p, links(vec![link(-2, "1", -1), link(-2, "2", -2)]))?;
    edit(
        &mut p,
        LayoutEdit::SplitStreet {
            id: "1".into(),
            station: 50.,
            new_id: "3".into(),
        },
    )?;
    let resolved = p.resolved_layout()?;
    assert_eq!(
        resolved.junctions[0]
            .connections
            .iter()
            .filter(|c| c.incoming_road == "3" && c.id.contains(":manual"))
            .count(),
        2
    );
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), net);
    Ok(())
}

#[test]
fn a_branch_can_use_only_its_new_exit_and_restore_after_removal() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Branch".into());
    for (a, b) in [([-130., 0.], [130., 0.]), ([0., -130.], [0., 0.])] {
        let r = p.draw_street(a, None, b, true, [2, 2])?;
        edit(&mut p, r)?;
    }
    let id = "auto:1+2".to_string();
    let prohibited = p.resolved_layout()?.junctions[0]
        .connections
        .iter()
        .filter(|c| c.id.starts_with("2:0:-1:"))
        .map(|c| c.id.clone())
        .collect();
    let manual = StreetLink {
        visits: [0; 2],
        from: "2".into(),
        lane: -1,
        to: "1".into(),
        target: -2,
    };
    edit(&mut p, links(vec![manual]))?;
    let net = edit(&mut p, LayoutEdit::JunctionTurns { id, prohibited })?;
    let entry = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "2" && l.key.lane_id == -1)
        .unwrap();
    assert_eq!(entry.successors.len(), 1);
    let via = &net.driving_lanes[entry.successors[0]];
    assert_eq!(via.successors.len(), 1);
    assert_eq!(net.driving_lanes[via.successors[0]].key.lane_id, -2);
    assert!(edit(&mut p, links(vec![])).is_err());
    edit(&mut p, LayoutEdit::RemoveRoad { id: "2".into() })?;
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), net);
    Ok(())
}

#[test]
fn self_crossing_distinguishes_lane_ends_before_and_after_a_split() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Loop".into());
    let points = vec![[-100., -100.], [100., 100.], [-100., 100.], [100., -100.]];
    let road = p.draw_street(points[0], None, points[1], true, [2, 2])?;
    edit(&mut p, road)?;
    edit(
        &mut p,
        LayoutEdit::StreetPath {
            id: "1".into(),
            points,
            radii: vec![],
            tangents: vec![],
        },
    )?;
    let add = |visits| LayoutEdit::JunctionLinks {
        id: "auto:1+1".into(),
        links: [StreetLink {
            visits,
            ..link(-2, "1", -1)
        }]
        .into_iter()
        .collect(),
    };
    let before = p.compile()?.unwrap();
    assert!(edit(&mut p, add([2, 2])).is_err());
    for visits in [[0, 0], [1, 1], [0, 1], [1, 0]] {
        let net = edit(&mut p, add(visits))?;
        assert_eq!(net.driving_lanes.len(), before.driving_lanes.len() + 1);
        let resolved = p.resolved_layout()?;
        let c = resolved.junctions[0]
            .connections
            .iter()
            .find(|c| c.id.contains(":manual"))
            .unwrap();
        assert_eq!(c.visits, visits);
        assert_eq!(c.incoming_road, ["1", "1@1"][visits[0]]);
        let via = resolved
            .roads
            .iter()
            .find(|r| r.id == c.connecting_road)
            .unwrap();
        assert_eq!(
            via.successor.as_ref().unwrap().element_id,
            ["1@1", "1@2"][visits[1]]
        );
        assert_eq!(net.sidewalks, before.sidewalks);
    }
    let old = p.layout().clone();
    edit(
        &mut p,
        LayoutEdit::SplitStreet {
            id: "1".into(),
            station: 350.,
            new_id: "2".into(),
        },
    )?;
    let resolved = p.resolved_layout()?;
    let c = resolved.junctions[0]
        .connections
        .iter()
        .find(|c| c.id.contains(":manual"))
        .unwrap();
    assert_eq!(c.visits, [0, 0]);
    assert_eq!(c.incoming_road, "2");
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &old);
    assert!(
        p.resolved_layout()?.junctions[0]
            .connections
            .iter()
            .any(|c| c.visits == [1, 0] && c.id.contains(":manual"))
    );
    Ok(())
}

#[test]
fn resize_coalesces_an_explicit_turn_that_becomes_automatic() -> Result<(), CoreError> {
    let mut p = cross()?;
    let before = edit(&mut p, links(vec![link(-1, "2", 2)]))?;
    let resize = LayoutEdit::StreetLanes {
        id: "1".into(),
        forward: 1,
        reverse: 2,
    };
    let after = edit(&mut p, resize.clone())?;
    let baseline = edit(&mut cross()?, resize)?;
    assert_eq!(after, baseline);
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), before);
    assert_eq!(p.transact(p.base(), ProjectAction::Redo)?.unwrap(), after);
    Ok(())
}

#[test]
fn a_local_merge_coalesces_only_the_matching_manual_turn() -> Result<(), CoreError> {
    let mut p = cross()?;
    let old = link(-1, "2", 2);
    let before = edit(&mut p, links(vec![old.clone()]))?;
    let e = LayoutEdit::StreetLaneCount {
        road: "1".into(),
        side: -1,
        start: 25.,
        end: 72.,
        count: 1,
        mode: movara_core::road_layout::TaperMode::Shared,
    };
    let build = p.transact_build(p.base(), ProjectAction::Apply(vec![e.clone()]))?;
    assert_eq!(
        build.turn_adjustments,
        [movara_scene::TurnAdjustment::AutomaticConnection {
            junction: "auto:1+2".into(),
            link: old
        }]
    );
    assert_eq!(build.network.unwrap(), edit(&mut cross()?, e)?);
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), before);
    Ok(())
}
