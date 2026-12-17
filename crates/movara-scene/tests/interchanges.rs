//! End-to-end checks for the three interconnected interchanges, including every ramp.
use movara_core::{
    CoreError, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficModelPreset,
};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};
const SOURCE: &str = include_str!("../../../assets/maps/Interchanges.xodr");

fn project() -> Result<RoadProject, CoreError> {
    RoadProject::from_xodr("Interchange Circuit", SOURCE.into())
}

fn lane(net: &RoadNetwork, road: i32, id: i32) -> usize {
    let road_id = road.to_string();
    net.driving_lanes
        .iter()
        .position(|l| l.key.road_id == road_id && l.key.lane_id == id)
        .unwrap_or_else(|| panic!("missing {road}:{id}"))
}

#[test]
fn contacts_are_continuous_and_levels_stay_disconnected_after_exchange() -> Result<(), CoreError> {
    let p = project()?;
    assert!(p.import_warnings().is_empty());
    let exported = RoadProject::from_xodr("Reopened", p.export_xodr()?.xml)?;
    for scene in [&p, &exported] {
        let layout = scene.layout();
        assert_eq!(layout.roads.len(), 70);
        assert_eq!(
            layout
                .roads
                .iter()
                .map(|r| r.infrastructure.structures.len())
                .sum::<usize>(),
            6
        );
        assert_eq!(layout.junctions.iter().filter(|j| j.direct).count(), 26);
        assert_eq!(layout.junctions.iter().filter(|j| !j.direct).count(), 2);
        let net = scene.compile()?.unwrap();
        assert_eq!(net.entry_lanes.len(), 13);
        assert_eq!(net.exit_lanes.len(), 13);
        assert_eq!(net.driving_lanes.len(), 134);
        assert_eq!(
            net.pavement_marks
                .iter()
                .filter(|m| m.kind == movara_core::road_layout::PavementKind::StopLine)
                .count(),
            6
        );
        assert_eq!(net.signalized_junctions.len(), 2);
        assert_eq!(layout.context.controllers.len(), 2);
        assert!(
            layout
                .junctions
                .iter()
                .filter(|j| !j.direct)
                .all(|j| j.context.controllers.len() == 1)
        );
        for j in &net.signalized_junctions {
            assert_eq!(j.ns_entrances.len() + j.ew_entrances.len(), 7);
            assert!(!j.ns_entrances.is_empty() && !j.ew_entrances.is_empty());
        }
        assert_eq!(net.signals.len(), 6);
        for exit in [50, 51, 53, 55, 61, 63] {
            let idx = lane(&net, exit, -1);
            assert!(
                net.signals
                    .iter()
                    .any(|s| s.dynamic && s.lane_indices.contains(&idx))
            );
        }
        for id in (10..=16)
            .chain(20..=26)
            .chain(30..=34)
            .chain(40..=44)
            .chain(50..=55)
            .chain(90..=91)
        {
            for strip in [-1, -2, -3] {
                lane(&net, id, strip);
            }
        }
        check_contacts(&net);
        check_terminal_corners(&net);
        // Reference stations of the three bridge decks and the carriageways beneath them.
        for (top, bottom, x, y) in [
            (11, 51, -500., 0.),
            (25, 53, -500., 0.),
            (32, 14, 500., 0.),
            (32, 22, 500., 0.),
            (42, 14, 500., 0.),
            (42, 22, 500., 0.),
            (301, 52, 5., 800.),
            (302, 52, -5., 800.),
            (301, 91, 5., 800.),
            (302, 91, -5., 800.),
        ] {
            let z = |road: i32| {
                let r = layout
                    .roads
                    .iter()
                    .find(|r| r.id == road.to_string())
                    .unwrap();
                let s = match road {
                    301 | 302 => r.infrastructure.structures[0].s + 24.,
                    52 => r.length - 51. + x,
                    91 => 225. - x,
                    _ => r.length / 2.,
                };
                let at = r.eval_reference_line(s).unwrap().position;
                assert!((at.x - x).hypot(at.y - y) < 16.);
                at.z
            };
            assert!((z(top) - z(bottom) - 6.5).abs() < 1e-5);
            for over in net
                .driving_lanes
                .iter()
                .filter(|l| l.key.road_id == top.to_string())
            {
                for under in net
                    .driving_lanes
                    .iter()
                    .filter(|l| l.key.road_id == bottom.to_string())
                {
                    assert!(!over.successors.contains(&under.index));
                    // The trumpet loop leaves road 52 east of the deck before crossing back over it.
                    assert_eq!(
                        under.successors.contains(&over.index),
                        (top, bottom, under.key.lane_id) == (301, 52, -3)
                    );
                    assert!(
                        net.lane_conflicts(over.index)
                            .iter()
                            .all(|c| c.other_lane != under.index),
                        "{top} {bottom} {:?}",
                        net.lane_conflicts(over.index)
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn paint_leaves_every_branch_open_but_protects_the_adjacent_divider() -> Result<(), CoreError> {
    let source = project()?;
    let exported = RoadProject::from_xodr("Reopened", source.export_xodr()?.xml)?;
    for scene in [&source, &exported] {
        let net = scene.compile()?.unwrap();
        let gores = net
            .pavement_marks
            .iter()
            .filter(|m| m.kind == movara_core::road_layout::PavementKind::Gore)
            .collect::<Vec<_>>();
        assert_eq!(gores.len(), 26);
        for paint in gores {
            assert!(paint.lane_index.is_none());
            assert!(paint.contours.len() >= 3);
            assert!(paint.contours.iter().all(|ring| ring.len() == 6));
        }
        assert_eq!(
            net.road_surfaces
                .iter()
                .filter(|s| s.kind == "shoulder")
                .count(),
            112
        );
        let openings = net
            .road_markings
            .iter()
            .filter(|m| m.spec.kind == "none")
            .collect::<Vec<_>>();
        assert_eq!(openings.len(), 52);
        for m in openings {
            assert!(m.length > 15. && m.length < 50.);
            let road = &m.key.road_id;
            if m.key.lane_id == -3 {
                let next = net
                    .road_markings
                    .iter()
                    .find(|other| {
                        other.key.road_id == *road
                            && other.key.lane_id == -2
                            && other.spec.s_offset <= m.spec.s_offset
                            && other.spec.s_offset + other.length
                                >= m.spec.s_offset + m.length - 1e-6
                    })
                    .unwrap_or_else(|| panic!("unprotected branch on {road}"));
                if m.spec.s_offset > 0.0 && (road == "90" || road == "91") {
                    assert!(m.spec.s_offset - next.spec.s_offset > 35.);
                }
                assert_eq!(next.spec.kind, "solid");
                assert_eq!(next.spec.lane_change, "none");
            }
        }
        // The two northern entrances were once painted shut while their lanes were connected.
        for (through, ramp, target) in [(91, 304, 55), (90, 302, 40)] {
            let dest = lane(&net, target, -3);
            for (id, strip, edge) in [(through, -3, -3), (ramp, -1, 0)] {
                assert!(
                    net.driving_lanes[lane(&net, id, strip)]
                        .successors
                        .contains(&dest)
                );
                let last = net
                    .road_markings
                    .iter()
                    .filter(|m| m.key.road_id == id.to_string() && m.key.lane_id == edge)
                    .max_by(|a, b| a.spec.s_offset.total_cmp(&b.spec.s_offset))
                    .unwrap();
                assert_eq!(last.spec.kind, "none");
            }
        }
    }
    Ok(())
}

// Negative road numbers select the median lane before or after a left turn.
fn trace(net: &RoadNetwork, itinerary: &[i32]) -> Result<(), CoreError> {
    let route = itinerary
        .iter()
        .map(|&id| {
            lane(
                net,
                id.abs(),
                match id {
                    10..=44 | 50..=55 | 90 | 91 => -3,
                    _ => -1,
                },
            )
        })
        .collect::<Vec<_>>();
    drive(net, &route)
}

fn drive(net: &RoadNetwork, route: &[usize]) -> Result<(), CoreError> {
    assert!(net.entry_lanes.contains(&route[0]));
    assert!(net.exit_lanes.contains(route.last().unwrap()));
    let mut map = net.clone();
    map.entry_lanes = vec![route[0]];
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        map,
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::CarlaTm,
            target_vehicle_count: 1,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    let mut who = None;
    let mut index = 0;
    for _ in 0..22000 {
        world.step(0.02)?;
        let Some(v) = world.vehicles().first() else {
            continue;
        };
        assert!(v.accident_contact_id().is_none());
        if let Some(id) = who {
            assert_eq!(v.id, id, "respawned before completing {route:?}");
            if v.lane_index != route[index] {
                index += 1;
                assert_eq!(
                    v.lane_index, route[index],
                    "deviated on {route:?} at {index}"
                );
            }
            if index == route.len() - 1 && v.s_along_lane > 20. {
                return Ok(());
            }
        } else {
            who = Some(v.id);
            assert_eq!(v.lane_index, route[0]);
            world.set_tm_route(v.id, &route[1..])?;
        }
    }
    panic!("stalled on {route:?} at {index}");
}
#[test]
fn drive_all_ramps_and_both_mainline_directions() -> Result<(), CoreError> {
    let net = project()?.compile()?.unwrap();
    for route in [
        &[10, 11, 12, 13, 14, 15, 16][..],
        &[20, 21, 22, 23, 24, 25, 26],
        &[10, 61, 73, 54],
        &[20, 21, 22, 23, 24, 63, 80, -53, 103, -54],
        &[50, 71, 51, 78, 52, 301, 92],
        &[50, 75, 62, 12, 13, 14, 201, 32, 33, 34, 303, 92],
        &[30, 31, 32, 202, 22, 23, 24, 25, 26],
        &[20, 21, 22, 203, 42, 43, 44],
        &[93, 302, 40, 41, 42, 204, 14, 15, 16],
        &[10, 11, 12, 211, 44],
        &[30, 212, 16],
        &[20, 213, 34, 303, 92],
        &[93, 304, 55, 81, 64, 26],
        // Complete circuits in opposite directions, via all three interchanges.
        &[
            50, 75, 62, 12, 13, 14, 201, 32, 33, 34, 91, 55, 77, 53, 72, 54,
        ],
        &[20, 21, 22, 23, 24, 63, 79, 52, 90, 40, 214, 24, 25, 26],
        &[10, 61, 74, -51, 82, 64, 26],
    ] {
        trace(&net, route)?;
    }
    Ok(())
}
#[test]
fn simultaneous_traffic_on_both_levels() -> Result<(), CoreError> {
    let net = project()?.compile()?.unwrap();
    for traffic_model in [TrafficModelPreset::IdmStandard, TrafficModelPreset::CarlaTm] {
        let mut world = OpenWorldTraffic::new_with_clear_junctions(
            net.clone(),
            TrafficFlowConfig {
                traffic_model,
                target_vehicle_count: 18,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )?;
        let mut roads = std::collections::BTreeSet::new();
        for tick in 0..6000 {
            world.step(0.02)?;
            for v in world.vehicles() {
                let id = &net.driving_lanes[v.lane_index].key.road_id;
                roads.insert(id.as_str());
                assert!(
                    v.accident_contact_id().is_none(),
                    "{traffic_model:?} at {tick} road {id} {:?}",
                    v.pose
                );
            }
        }
        for id in ["11", "25", "32", "34", "52", "55", "304"] {
            assert!(roads.contains(id), "{traffic_model:?} did not reach {id}");
        }
        assert!(world.total_despawned() > 0);
    }
    Ok(())
}

fn check_terminal_corners(net: &RoadNetwork) {
    for id in ["501", "502"] {
        let corners = &net.junction_corners[id];
        assert_eq!(corners.len(), 4);
        assert_eq!(corners.iter().filter(|c| c.edge_line.is_some()).count(), 2);
        for c in corners {
            assert!(c.edge.len() > 16);
            assert_eq!(c.edge.len(), c.shoulder.len());
            let mut last: Option<f64> = None;
            for (p, q) in c.edge.iter().zip(&c.shoulder) {
                let width = (q.x - p.x).hypot(q.y - p.y);
                assert!(width > 0.5 && width < 3., "{id}: {width}");
                if let Some(w) = last {
                    assert!((width - w).abs() < 0.2);
                }
                last = Some(width);
            }
        }
    }
}

fn check_contacts(net: &RoadNetwork) {
    for l in &net.driving_lanes {
        for &idx in &l.successors {
            let next = &net.driving_lanes[idx];
            let a = l.polyline.last().unwrap();
            let b = next.polyline.first().unwrap();
            assert!(
                (a.x - b.x).hypot(a.y - b.y) < 1e-5 && (a.z - b.z).abs() < 1e-5,
                "{:?} -> {:?}: {a:?} != {b:?}",
                l.key,
                next.key
            );
            assert!(next.predecessors.contains(&l.index));
        }
    }
}

#[test]
fn terminal_resize_moves_cuts_signals_and_turns_together() -> Result<(), CoreError> {
    let mut p = project()?;
    for id in ["501", "502"] {
        let [radius, min, max] = p.terminal_radius(id).expect("editable terminal");
        assert!((radius - 11.).abs() < 1e-5);
        let original = p.layout().clone();
        let action = |radius| {
            ProjectAction::Apply(vec![LayoutEdit::TerminalRadius {
                id: id.into(),
                radius,
            }])
        };
        assert!(p.transact(p.base(), action(min - 0.1)).is_err());
        assert!(p.layout() == &original);
        for r in [min, 17.5, max] {
            let net = p.transact(p.base(), action(r))?.unwrap();
            check_contacts(&net);
            check_terminal_corners(&net);
            assert_eq!(net.signalized_junctions.len(), 2);
            for road in &p.layout().roads {
                for signal in &road.signals {
                    assert!((signal.s + 1. - road.length).abs() < 1e-6);
                }
            }
            let copy = RoadProject::from_xodr("Edited", p.export_xodr()?.xml)?;
            check_contacts(&copy.compile()?.unwrap());
            assert!((copy.terminal_radius(id).unwrap()[0] - r).abs() < 1e-5);
            p.transact(p.base(), ProjectAction::Undo)?;
            assert!(p.layout() == &original);
        }
    }
    Ok(())
}

#[test]
fn extend_mainline_preserves_old_stations_and_road_links() -> Result<(), CoreError> {
    let mut p = project()?;
    let original = p.layout().clone();
    let edit = LayoutEdit::PrependStreet {
        id: "10".into(),
        start: [-1110., -22.],
    };
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![edit.clone()]))?
        .unwrap();
    check_contacts(&net);
    let new = p.layout().roads.last().unwrap();
    assert_eq!(new.lane_sections[0].right.len(), 4);
    assert_eq!(new.lane_sections[0].right[3].lane_type, "shoulder");
    assert_eq!(new.successor.as_ref().unwrap().element_id, "10");
    assert!(
        p.transact(p.base(), ProjectAction::Apply(vec![edit]))
            .is_err()
    );
    let reopened: RoadProject = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    check_contacts(&reopened.compile()?.unwrap());
    let exchanged = RoadProject::from_xodr("Extended", reopened.export_xodr()?.xml)?;
    check_contacts(&exchanged.compile()?.unwrap());
    p.transact(p.base(), ProjectAction::Undo)?;
    assert!(p.layout() == &original);
    p.transact(p.base(), ProjectAction::Redo)?;
    check_contacts(&p.compile()?.unwrap());
    Ok(())
}

#[test]
fn author_both_ramps_and_drive_all_branches_after_exchange() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Highway".into());
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::CreateHighway {
            start: [0., 0.],
            end: [200., 90.],
            lanes: 3,
            width: 3.6,
            median: 4.,
            shoulder: 2.5,
        }]),
    )?;
    let original = p.layout().clone();
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![
            LayoutEdit::CreateRamp {
                id: "1".into(),
                merge: true,
                radius: 160.,
            },
            LayoutEdit::CreateRamp {
                id: "1".into(),
                merge: false,
                radius: 240.,
            },
        ]),
    )?;
    let reopened = RoadProject::from_xodr("Copy", p.export_xodr()?.xml)?;
    for scene in [&p, &reopened] {
        let net = scene.compile()?.unwrap();
        check_contacts(&net);
        assert_eq!(
            net.pavement_marks
                .iter()
                .filter(|m| m.kind == movara_core::road_layout::PavementKind::Gore)
                .count(),
            2
        );
        let outer = &net.driving_lanes[lane(&net, 1, -3)];
        assert_eq!(outer.predecessors.len(), 2);
        assert_eq!(outer.successors.len(), 2);
        for src in [3, 4] {
            for dst in [5, 6] {
                let a = lane(&net, src, if src == 3 { -3 } else { -1 });
                let b = lane(&net, dst, if dst == 5 { -3 } else { -1 });
                assert!(outer.predecessors.contains(&a));
                assert!(outer.successors.contains(&b));
                drive(&net, &[a, outer.index, b])?;
            }
        }
    }
    p.transact(p.base(), ProjectAction::Undo)?;
    assert!(p.layout() == &original);
    p.transact(p.base(), ProjectAction::Redo)?;
    check_contacts(&p.compile()?.unwrap());
    Ok(())
}

#[test]
fn free_end_snap_links_the_gap_and_undo_restores_both_ends() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Gap".into());
    let create = |x| LayoutEdit::CreateHighway {
        start: [x, 0.],
        end: [x + 120., 0.],
        lanes: 2,
        width: 3.5,
        median: 4.,
        shoulder: 2.0,
    };
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![create(0.), create(200.)]),
    )?;
    let old = p.layout().clone();
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::ExtendStreet {
                id: "1".into(),
                end: [200., -2.],
            }]),
        )?
        .unwrap();
    check_contacts(&net);
    for strip in [-1, -2] {
        let middle = &net.driving_lanes[lane(&net, 5, strip)];
        assert_eq!(middle.predecessors, [lane(&net, 1, strip)]);
        assert_eq!(middle.successors, [lane(&net, 3, strip)]);
    }
    p.transact(p.base(), ProjectAction::Undo)?;
    assert!(p.layout() == &old);
    Ok(())
}

#[test]
fn asymmetric_arterial_only_reserves_the_crossing_width_on_each_axis() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Side street".into());
    let mut edits = vec![];
    for (id, start, end) in [(1, [-100., 0.], [100., 0.]), (2, [0., -100.], [0., 100.])] {
        edits.push(LayoutEdit::AddRoad {
            index: None,
            road: Box::new(movara_scene::straight_street(id, start, end, true)?),
        });
    }
    edits.push(LayoutEdit::StreetLanes {
        id: "1".into(),
        forward: 3,
        reverse: 3,
    });
    let compiled = p.transact_build(p.base(), ProjectAction::Apply(edits))?;
    for (id, width) in [("1", 3.5), ("2", 10.5)] {
        let mut lengths = compiled
            .spans
            .values()
            .filter(|span| span.road == id && !span.bend)
            .map(|span| span.end - span.start)
            .collect::<Vec<_>>();
        lengths.sort_by(f64::total_cmp);
        assert_eq!(lengths.len(), 2);
        for length in lengths {
            assert!(
                (length - (100. - 6. - width)).abs() < 1e-6,
                "{id}: {length}"
            );
        }
    }
    let edits = ["1", "2"]
        .into_iter()
        .map(|id| LayoutEdit::StreetWalks {
            id: id.into(),
            left: false,
            right: false,
        })
        .collect();
    let net = p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap();
    let corners = net.junction_corners.values().next().unwrap();
    assert_eq!(corners.len(), 4);
    for c in corners {
        assert!(c.edge.len() > 16);
        assert_eq!(c.edge, c.shoulder);
    }
    Ok(())
}

#[test]
fn ramp_anchors_define_the_actual_curve_and_keep_both_contacts() -> Result<(), CoreError> {
    fn ramp(p: &RoadProject) -> &movara_core::road_layout::RoadSpec {
        p.layout().roads.iter().find(|r| r.id == "62").unwrap()
    }
    let mut p = project()?;
    let original = ramp(&p).clone();
    let remove = |index| {
        ProjectAction::Apply(vec![LayoutEdit::RemoveReferencePoint {
            id: "62".into(),
            index,
        }])
    };
    for index in (1..original.reference_controls.len()).rev() {
        p.transact(p.base(), remove(index))?;
    }
    let single = ramp(&p).clone();
    assert_eq!(single.reference_controls.len(), 1);
    assert_eq!(single.geometries.len(), 2);
    let y =
        |r: &movara_core::road_layout::RoadSpec, s| r.eval_reference_line(s).unwrap().position.y;
    assert!((y(&single, 90.) - y(&original, 90.)).abs() > 0.1);
    let s = single.reference_controls[0].s;
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::MoveReferencePoint {
                id: "62".into(),
                index: 0,
                offset: [88., 7.],
            }]),
        )?
        .unwrap();
    check_contacts(&net);
    check_terminal_corners(&net);
    let moved = ramp(&p).clone();
    assert!(
        (moved.eval_reference_line(s)?.position.x
            - single.eval_reference_line(s)?.position.x
            - 88.)
            .abs()
            < 1e-6
    );
    assert!((y(&moved, s) - y(&single, s) - 7.).abs() < 1e-6);
    let copy = RoadProject::from_xodr("Edited", p.export_xodr()?.xml)?;
    check_contacts(&copy.compile()?.unwrap());
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::TerminalRadius {
                id: "501".into(),
                radius: 15.,
            }]),
        )?
        .unwrap();
    check_contacts(&net);
    check_terminal_corners(&net);
    let after = ramp(&p);
    assert_eq!(after.reference_controls.len(), 1);
    let anchor = after
        .eval_reference_line(after.reference_controls[0].s)?
        .position;
    let prev = moved.eval_reference_line(s)?.position;
    assert!((anchor.x - prev.x).hypot(anchor.y - prev.y) < 1e-6);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(ramp(&p), &moved);
    p.transact(p.base(), remove(0))?;
    assert!(ramp(&p).has_reference());
    assert!(ramp(&p).reference_controls.is_empty());
    assert_eq!(ramp(&p).geometries.len(), 1);
    for r in [&single, &moved, ramp(&copy), ramp(&p)] {
        for s in [0., r.length] {
            let a = original.eval_reference_line(s)?;
            let b = r.eval_reference_line(s)?;
            assert!((a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 1e-6);
            assert!((a.heading - b.heading).sin().abs() < 1e-6);
        }
        let mut x = f64::NEG_INFINITY;
        for i in 0..=500 {
            let t = r.length * i as f64 / 500.;
            let a = r.eval_reference_line(t)?;
            assert!(a.position.x > x);
            x = a.position.x;
        }
    }
    for i in 0..=500 {
        let t = moved.length * i as f64 / 500.;
        assert!((y(ramp(&copy), t) - y(&moved, t)).abs() < 1e-6);
    }
    let empty = ramp(&p).clone();
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::InsertStreetPoint {
            id: "62".into(),
            station: 98.,
        }]),
    )?;
    assert_eq!(ramp(&p).reference_controls.len(), 1);
    assert_eq!(ramp(&p).geometries, empty.geometries);
    for expected in [&empty, &moved, &single] {
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(ramp(&p), expected);
    }
    Ok(())
}

#[test]
fn one_crossing_for_both_carriageways() -> Result<(), CoreError> {
    let mut p = project()?;
    assert!(
        p.layout()
            .divided_roads
            .iter()
            .any(|d| d.forward == "12" && d.reverse == "24")
    );
    let old = p.layout().clone();
    let edit = LayoutEdit::AddRoad {
        road: Box::new(movara_scene::straight_street(
            9999,
            [0., -100.],
            [0., 100.],
            true,
        )?),
        index: None,
    };
    let b = p.transact_build(p.base(), ProjectAction::Apply(vec![edit]))?;
    let resolved = b.resolved(&p)?;
    assert_eq!(resolved.junctions.len(), old.junctions.len() + 1);
    assert_eq!(b.network.as_ref().unwrap().signalized_junctions.len(), 3);
    let (id, legs) = b.topology.legs.iter().next().unwrap();
    assert_eq!(legs.len(), 4);
    assert_eq!(b.network.as_ref().unwrap().junction_corners[id].len(), 4);
    assert_eq!(b.topology.movements[id].len(), 16);
    check_contacts(b.network.as_ref().unwrap());
    let copy = RoadProject::from_xodr("Edited", p.export_xodr()?.xml)?;
    check_contacts(&copy.compile()?.unwrap());
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(&old, p.layout());
    Ok(())
}

#[test]
fn ramps_attach_without_splitting_authored_mainline() -> Result<(), CoreError> {
    let mut p = project()?;
    let old = p.layout().clone();
    for (station, merge) in [(110., false), (290., true)] {
        let b = p.transact_build(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::PlaceRamp {
                id: "12".into(),
                station,
                merge,
                radius: 160.,
                angle: 0.56,
            }]),
        )?;
        let ramp = p.layout().roads.last().unwrap();
        let owner = &ramp.ramp_anchor.as_ref().unwrap().road;
        assert_eq!(owner, "12");
        let resolved = b.resolved(&p)?;
        let j = resolved
            .junctions
            .iter()
            .find(|j| j.id == format!("ramp:{}", ramp.id))
            .unwrap();
        assert!(j.direct);
        assert_eq!(j.connections[0].lane_links.len(), 3);
        assert_eq!(j.connections[1].lane_links.len(), 1);
        assert_eq!(&p.layout().roads[..old.roads.len()], old.roads.as_slice());
        check_contacts(b.network.as_ref().unwrap());
        let copy = RoadProject::from_xodr("Edited", p.export_xodr()?.xml)?;
        check_contacts(&copy.compile()?.unwrap());
    }
    let ids = p
        .layout()
        .roads
        .iter()
        .skip(old.roads.len())
        .map(|r| r.id.clone())
        .collect();
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::DeleteRoads { ids }]),
    )?;
    assert_eq!(&old, p.layout());
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout().roads.len(), old.roads.len() + 2);
    Ok(())
}

#[test]
fn median_is_a_single_axis_for_street_ends_skew_crossings_and_ramps() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Corridor".into());
    let highway = LayoutEdit::CreateHighway {
        start: [-300., 0.],
        end: [300., 0.],
        lanes: 3,
        width: 3.6,
        median: 4.,
        shoulder: 2.5,
    };
    let add = |a, b| -> Result<_, CoreError> {
        Ok(LayoutEdit::AddRoad {
            road: Box::new(movara_scene::straight_street(55, a, b, true)?),
            index: None,
        })
    };
    p.transact(p.base(), ProjectAction::Apply(vec![highway]))?;
    let saved = p.layout().clone();
    p.transact(p.base(), ProjectAction::Undo)?;
    assert!(p.layout().divided_roads.is_empty());
    p.transact(p.base(), ProjectAction::Redo)?;
    assert_eq!(p.layout(), &saved);
    for (a, b, legs) in [
        ([0., -120.], [0., -2.], 3),
        ([0., -120.], [0., 2.], 3),
        ([0., 0.], [0., 120.], 3),
        ([0., 2.], [0., 120.], 3),
        ([-35., -120.], [35., 120.], 4),
    ] {
        let b = p.transact_build(p.base(), ProjectAction::Apply(vec![add(a, b)?]))?;
        assert_eq!(b.topology.legs.len(), 1);
        assert_eq!(b.topology.legs.values().next().unwrap().len(), legs);
        check_contacts(b.network.as_ref().unwrap());
        p.transact(p.base(), ProjectAction::Undo)?;
    }
    let ramp = |station, merge| LayoutEdit::PlaceRamp {
        id: "1".into(),
        station,
        merge,
        radius: 170.,
        angle: 0.6,
    };
    // 90 m allows each ramp separately, but their painted tips overlap.
    let conflict = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![ramp(95., false), ramp(185., true)]),
        )
        .unwrap_err();
    assert!(conflict.to_string().contains("gore areas"));
    assert_eq!(p.layout(), &saved);
    // The solid protection lines can meet if both gore areas fit.
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![ramp(95., false), ramp(200., true)]),
    )?;
    p.transact(p.base(), ProjectAction::Undo)?;
    let b = p.transact_build(
        p.base(),
        ProjectAction::Apply(vec![
            ramp(95., false),
            ramp(490., true),
            add([0., -120.], [0., 120.])?,
        ]),
    )?;
    let net = b.network.as_ref().unwrap();
    check_contacts(net);
    assert_eq!(b.topology.legs.values().next().unwrap().len(), 4);
    assert_eq!(net.signalized_junctions.len(), 1);
    let copy: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(copy.layout(), p.layout());
    check_contacts(&copy.compile()?.unwrap());
    let exported = RoadProject::from_xodr("Mixed", copy.export_xodr()?.xml)?;
    check_contacts(&exported.compile()?.unwrap());
    Ok(())
}

#[test]
fn stopping_anywhere_on_a_wide_median_keeps_the_same_curb() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Wide median".into());
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::CreateHighway {
            start: [-300., 0.],
            end: [300., 0.],
            lanes: 3,
            width: 3.6,
            median: 30.,
            shoulder: 2.5,
        }]),
    )?;
    let mut curb = None;
    for y in [-15., 0., 15.] {
        let b = p.transact_build(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::AddRoad {
                road: Box::new(movara_scene::straight_street(
                    55,
                    [0., -120.],
                    [0., y],
                    true,
                )?),
                index: None,
            }]),
        )?;
        let end = b.spans.values().find(|s| s.road == "55").unwrap().end;
        assert!((end - *curb.get_or_insert(end)).abs() < 1e-6);
        check_contacts(b.network.as_ref().unwrap());
        p.transact(p.base(), ProjectAction::Undo)?;
    }
    Ok(())
}

#[test]
fn ramp_snaps_to_a_compatible_free_endpoint_and_undo_releases_it() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Tangent".into());
    let angle = 0.55_f64;
    let (sn, cs) = angle.sin_cos();
    let x = -100. + 160. * sn + 2. * sn;
    let y = -9.2 + 160. * (cs - 1.) + 2. * cs;
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![
            LayoutEdit::CreateHighway {
                start: [-300., 0.],
                end: [300., 0.],
                lanes: 3,
                width: 3.6,
                median: 4.,
                shoulder: 2.5,
            },
            LayoutEdit::CreateHighway {
                start: [x, y],
                end: [x + 100. * cs, y - 100. * sn],
                lanes: 1,
                width: 3.6,
                median: 4.,
                shoulder: 1.75,
            },
        ]),
    )?;
    let original = p.layout().clone();
    let b = p.transact_build(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::PlaceRamp {
            id: "1".into(),
            station: 200.,
            merge: false,
            radius: 160.,
            angle,
        }]),
    )?;
    let net = b.network.as_ref().unwrap();
    assert_eq!(
        net.driving_lanes[lane(net, 5, -1)].successors,
        vec![lane(net, 3, -1)]
    );
    check_contacts(net);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &original);
    Ok(())
}

#[test]
fn explicit_pairing_keeps_lane_identity_and_deletion_restores_on_undo() -> Result<(), CoreError> {
    let mut p = project()?;
    let original = p.layout().clone();
    let pair = |other: Option<&str>| {
        ProjectAction::Apply(vec![LayoutEdit::PairCarriageways {
            id: "24".into(),
            opposite: other.map(str::to_owned),
        }])
    };
    p.transact(p.base(), pair(None))?;
    assert!(
        p.carriageway_pairs()
            .iter()
            .any(|g| g.forward == "12" && g.reverse == "24")
    );
    assert!(p.transact(p.base(), pair(Some("62"))).is_err());
    p.transact(p.base(), pair(Some("12")))?;
    assert_eq!(p.layout().roads, original.roads);
    p.transact(p.base(), ProjectAction::Undo)?;
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &original);

    let mut p = RoadProject::blank("Delete".into());
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![
            LayoutEdit::CreateHighway {
                start: [0., 0.],
                end: [300., 0.],
                lanes: 3,
                width: 3.6,
                median: 4.,
                shoulder: 2.5,
            },
            LayoutEdit::PlaceRamp {
                id: "1".into(),
                station: 100.,
                merge: false,
                radius: 160.,
                angle: 0.55,
            },
        ]),
    )?;
    let old = p.layout().clone();
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::DeleteRoads {
            ids: ["1".to_owned()].into_iter().collect(),
        }]),
    )?;
    assert_eq!(p.layout().roads.len(), 1);
    assert_eq!(p.layout().roads[0].id, "2");
    assert!(p.layout().divided_roads.is_empty());
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &old);
    check_contacts(&p.compile()?.unwrap());
    Ok(())
}
