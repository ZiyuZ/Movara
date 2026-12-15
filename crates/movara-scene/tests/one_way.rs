use movara_core::{CoreError, RoadNetwork};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

fn draw(
    p: &mut RoadProject,
    a: [f64; 2],
    b: [f64; 2],
    counts: [usize; 2],
) -> Result<RoadNetwork, CoreError> {
    let edit = p.draw_street(a, None, b, true, counts)?;
    Ok(p.transact(p.base(), ProjectAction::Apply(vec![edit]))?
        .unwrap())
}

fn corners(net: &RoadNetwork, n: usize) {
    assert_eq!(net.crosswalks.len(), n);
    assert_eq!(net.sidewalk_links.len(), n * 2);
    for pair in &net.sidewalk_links {
        let [a, b] = pair.map(|e| {
            let points = &net.sidewalks[e.path];
            if e.at_end {
                *points.last().unwrap()
            } else {
                points[0]
            }
        });
        assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
    }
}

#[test]
fn one_way_crossings_keep_all_corners_but_only_real_approaches() -> Result<(), CoreError> {
    for x in [[1, 0], [0, 1], [1, 1]] {
        for y in [[1, 0], [0, 1]] {
            let mut p = RoadProject::blank("Cross".into());
            draw(&mut p, [-80., 0.], [80., 0.], x)?;
            let net = draw(&mut p, [0., -80.], [0., 80.], y)?;
            corners(&net, 4);
            let approaches = x[0] + x[1] + 1;
            assert_eq!(net.signals.len(), approaches);
            assert_eq!(net.entry_lanes.len(), approaches);
            assert_eq!(net.exit_lanes.len(), approaches);
            assert_eq!(net.signalized_junctions.len(), 1);
            assert_eq!(
                net.driving_lanes
                    .iter()
                    .filter(|l| l.is_junction_lane)
                    .count(),
                if approaches == 2 { 4 } else { 7 }
            );
            for l in &net.driving_lanes {
                if l.is_junction_lane {
                    assert_eq!((l.predecessors.len(), l.successors.len()), (1, 1));
                } else if l.key.road_id.starts_with('2') {
                    assert_eq!(l.key.lane_id, if y[0] == 1 { -1 } else { 1 });
                }
            }
        }
    }
    Ok(())
}

#[test]
fn one_way_tee_routes_an_entire_branch_into_the_available_direction() -> Result<(), CoreError> {
    for side in [[0, 2], [2, 0], [2, 2]] {
        let mut p = RoadProject::blank("Tee".into());
        draw(&mut p, [-100., 0.], [100., 0.], [1, 0])?;
        let net = draw(&mut p, [0., -100.], [0., 0.], side)?;
        corners(&net, 3);
        assert_eq!(net.entry_lanes.len(), 1 + side[0]);
        assert_eq!(net.exit_lanes.len(), 1 + side[1]);
        for lane in &net.driving_lanes {
            if lane.key.road_id == "2" {
                if lane.key.lane_id < 0 {
                    assert_eq!(lane.successors.len(), 1)
                } else {
                    assert_eq!(lane.predecessors.len(), 1)
                }
            }
        }
    }
    Ok(())
}

#[test]
fn one_way_connection_preserves_direction_through_a_bend_and_taper() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Bend".into());
    assert!(
        p.draw_street([0., 0.], None, [100., 0.], false, [0, 0])
            .is_err()
    );
    draw(&mut p, [0., 0.], [100., 0.], [2, 0])?;
    let net = draw(&mut p, [0., 0.], [0., 100.], [1, 1])?;
    assert_eq!(net.entry_lanes.len(), 2);
    assert_eq!(net.sidewalk_links.len(), 4);
    assert_eq!(
        net.driving_lanes
            .iter()
            .filter(|l| l.key.road_id == "2" && l.key.lane_id > 0)
            .count(),
        2
    );
    let transition = |n| p.draw_connection([100., 0.], None, [200., 0.], false, [1, 1], Some(n));
    assert!(transition([1, 1]).is_err());
    let edits = transition([1, 0])?;
    let net = p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap();
    assert_eq!((net.entry_lanes.len(), net.exit_lanes.len()), (2, 1));
    Ok(())
}

#[test]
fn removing_and_restoring_direction_is_atomic() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Resize".into());
    draw(&mut p, [-100., 0.], [0., 0.], [1, 1])?;
    draw(&mut p, [100., 0.], [0., 0.], [1, 1])?;
    let resize = |forward, reverse| {
        ProjectAction::Apply(vec![LayoutEdit::StreetLanes {
            id: "1".into(),
            forward,
            reverse,
        }])
    };
    let net = p.transact(p.base(), resize(0, 1))?.unwrap();
    assert_eq!(net.entry_lanes.len(), 1);
    assert_eq!(net.sidewalk_links.len(), 2);
    assert!(net.road_markings.iter().all(|m| m.spec.color == "white"));
    let before = p.base();
    assert!(p.transact(before, resize(0, 0)).is_err());
    assert_eq!(p.base(), before);
    let net = p.transact(p.base(), resize(2, 1))?.unwrap();
    assert_eq!(net.entry_lanes.len(), 3);
    assert_eq!(
        net.road_markings
            .iter()
            .filter(|m| m.spec.color == "yellow")
            .count(),
        2
    );
    let net = p.transact(p.base(), ProjectAction::Undo)?.unwrap();
    assert_eq!(net.entry_lanes.len(), 1);
    Ok(())
}

fn walks(left: f64, right: f64) -> ProjectAction {
    ProjectAction::Apply(vec![LayoutEdit::StreetSidewalks {
        id: "1".into(),
        left,
        right,
    }])
}

#[test]
fn sidewalks_swap_at_a_reversed_join_and_restore_after_reopen() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Sidewalks".into());
    draw(&mut p, [-100., 0.], [0., 0.], [1, 0])?;
    p.transact(p.base(), walks(3., 1.5))?;
    let net = draw(&mut p, [0., 100.], [0., 0.], [1, 1])?;
    let sides = |p: &RoadProject| {
        p.layout()
            .roads
            .iter()
            .map(|r| {
                let s = &r.lane_sections[0];
                [&s.left, &s.right].map(|side| side.last().unwrap().widths[0].a)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(sides(&p), [[3., 1.5], [1.5, 3.]]);
    assert_eq!(net.sidewalk_links.len(), 4);
    let net = p.transact(p.base(), walks(5., 2.5))?.unwrap();
    assert_eq!(sides(&p), [[5., 2.5], [2.5, 5.]]);
    let mut reopened: RoadProject =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(reopened.compile()?.unwrap(), net);
    reopened.transact(reopened.base(), ProjectAction::Undo)?;
    assert_eq!(sides(&reopened), [[3., 1.5], [1.5, 3.]]);
    let before = reopened.base();
    assert!(reopened.transact(before, walks(0.5, 4.)).is_err());
    assert_eq!(reopened.base(), before);
    Ok(())
}

#[test]
fn pedestrian_corners_match_both_surface_edges_independently_of_traffic() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Corners".into());
    draw(&mut p, [-120., 0.], [120., 0.], [1, 0])?;
    draw(&mut p, [40., -100.], [-40., 100.], [1, 1])?;
    let net = p.transact(p.base(), walks(5., 1.5))?.unwrap();
    corners(&net, 4);
    let mut ends = Vec::new();
    for surface in net.road_surfaces.iter().filter(|s| s.kind == "sidewalk") {
        for i in [0, surface.inner_boundary.len() - 1] {
            let a = surface.inner_boundary[i];
            let b = surface.outer_boundary[i];
            ends.push((a, b));
        }
    }
    let mut linked = 0;
    for (a, b) in &ends {
        let matches = ends
            .iter()
            .filter(|(u, v)| {
                (a.x - u.x).hypot(a.y - u.y) < 1e-5 && (b.x - v.x).hypot(b.y - v.y) < 1e-5
            })
            .count();
        if a.x.abs() < 80. && a.y.abs() < 80. {
            linked += 1;
            assert_eq!(matches, 2);
        }
    }
    assert_eq!(linked, 16);
    let resolved = p.resolved_layout()?;
    let walks: Vec<_> = resolved
        .roads
        .iter()
        .filter(|r| r.junction_id.is_some() && r.lane_sections[0].right[0].lane_type == "sidewalk")
        .collect();
    assert_eq!(walks.len(), 4);
    for r in walks {
        assert!(
            resolved.junctions[0]
                .connections
                .iter()
                .all(|c| c.connecting_road != r.id)
        );
    }
    let mut world = movara_core::OpenWorldTraffic::new_with_clear_junctions(
        net,
        movara_core::TrafficFlowConfig {
            target_vehicle_count: 9,
            target_pedestrian_count: Some(2),
            ..Default::default()
        },
        19,
    )?;
    for _ in 0..600 {
        world.step(0.02)?;
    }
    Ok(())
}
