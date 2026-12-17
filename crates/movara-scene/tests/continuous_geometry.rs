use movara_core::{CubicPoly, PlanGeometryKind, RoadLayout, RoadNetwork};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject, compile_road_project, straight_street};
use std::f64::consts::{FRAC_PI_2, PI};

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8, "{a} vs {b}")
}
fn angle(a: f64, b: f64) {
    close((a - b).sin(), 0.);
    close((a - b).cos(), 1.)
}

#[test]
fn district_turn_uses_true_tangent_across_both_joins() {
    let net = compile_road_project(include_str!(
        "../../../assets/examples/district.movara.json"
    ))
    .unwrap();
    let turn = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "1:1:-1>4:1")
        .unwrap();
    let incoming = &net.driving_lanes[turn.predecessors[0]];
    let outgoing = &net.driving_lanes[turn.successors[0]];
    let sample = |l, s| net.sample_lane_geometry(l, s).unwrap();
    for (u, v) in [
        (
            sample(incoming.index, incoming.length),
            sample(turn.index, 0.),
        ),
        (sample(turn.index, turn.length), sample(outgoing.index, 0.)),
    ] {
        angle(u.heading, v.heading);
        close(u.position.x, v.position.x);
        close(u.position.y, v.position.y);
    }
    for hz in [25, 50, 100, 200, 1000] {
        let ds = 3.7 / (2. * hz as f64);
        let a = sample(incoming.index, incoming.length - ds);
        let b = sample(turn.index, ds);
        angle(b.heading - a.heading, -ds / 7.75);
        close(b.curvature, -1. / 7.75);
    }
}

#[test]
fn polyline_import_retains_survey_and_roundtrips_independent_of_mesh_density() {
    for side in [-1., 1.] {
        let points: Vec<_> = (0..=12)
            .map(|i| {
                let t = FRAC_PI_2 * i as f64 / 12.;
                [
                    400000. + 50. * t.sin(),
                    5000000. + side * 50. * (1. - t.cos()),
                ]
            })
            .collect();
        let p = RoadProject::from_polyline("Survey", points.clone(), 0.001).unwrap();
        let stored = serde_json::to_value(&p).unwrap();
        assert_eq!(stored["source"]["points"], serde_json::json!(points));
        let restored: RoadProject = serde_json::from_value(stored).unwrap();
        close(restored.source_fit().unwrap().radius_m.unwrap(), 50.);
        let resolved = restored.resolved_layout().unwrap();
        let coarse = RoadNetwork::from_layout(&resolved, 200.).unwrap();
        let dense = RoadNetwork::from_layout(&resolved, 0.25).unwrap();
        for lane in &coarse.driving_lanes {
            let forward = lane.key.lane_id < 0;
            let dir = if forward { 1. } else { -1. };
            assert_eq!(lane.polyline.len(), 2);
            let s = lane.length / 2.;
            let pose = coarse.sample_lane_geometry(lane.index, s).unwrap();
            assert_eq!(pose, dense.sample_lane_geometry(lane.index, s).unwrap());
            angle(pose.heading, side * PI / 4. + if forward { 0. } else { PI });
            close(pose.curvature, dir * side / (50. + side * dir * 1.75));
            close(pose.width, 3.5);
        }
        let bytes = serde_json::to_vec(&coarse).unwrap();
        assert_eq!(
            coarse,
            serde_json::from_slice::<RoadNetwork>(&bytes).unwrap()
        );
    }
}

#[test]
fn fit_respects_uncertainty_and_rejects_corners_and_reversals() {
    let p =
        RoadProject::from_polyline("line", vec![[0., 0.], [10., 0.01], [20., 0.]], 0.02).unwrap();
    assert_eq!(p.source_fit().unwrap().radius_m, None);
    close(p.source_fit().unwrap().max_vertex_error_m, 0.01);
    for points in [
        vec![[0., 0.], [10., 5.], [20., 0.]],
        vec![[0., 0.], [5., 0.], [10., 0.], [10., 5.], [10., 10.]],
        vec![[0., 0.], [5., 0.], [4., 0.], [20., 0.]],
        vec![[0., 0.], [5., 0.], [5., 0.], [20., 0.]],
    ] {
        assert!(RoadProject::from_polyline("invalid", points, 0.01).is_err());
    }
}

#[test]
fn drawn_arc_is_an_editable_primitive_and_history_roundtrips() {
    let mut p = RoadProject::blank("Arc".into());
    let edit = LayoutEdit::DrawCurve {
        id: 1,
        start: [0., 0.],
        through: [20., 5.],
        end: [40., 0.],
        crossing: true,
    };
    p.transact(p.base(), ProjectAction::Apply(vec![edit]))
        .unwrap();
    let road = &p.layout().roads[0];
    assert!(matches!(
        road.geometries[0].kind,
        PlanGeometryKind::Arc { .. }
    ));
    let m = road.eval_reference_line(road.length / 2.).unwrap();
    close(m.position.x, 20.);
    close(m.position.y, 5.);
    angle(m.heading, 0.);
    assert!(road.objects.is_empty());
    assert_eq!(road.junction_crosswalk_width, Some(3.));
    let mut copy: RoadProject = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    assert!(
        copy.transact(copy.base(), ProjectAction::Undo)
            .unwrap()
            .is_none()
    );
    copy.transact(copy.base(), ProjectAction::Redo).unwrap();
    assert_eq!(copy.layout(), p.layout());
}

#[test]
fn heading_and_curvature_follow_width_changes_and_offset_breakpoints() {
    let mut road = straight_street(1, [0., 0.], [100., 0.], false).unwrap();
    road.auto_junctions = false;
    road.lane_offsets = vec![CubicPoly {
        s0: 10.,
        a: 0.,
        b: 0.,
        c: 0.001,
        d: 0.,
    }];
    road.lane_sections[0].right[0].widths.push(CubicPoly {
        s0: 15.,
        a: 3.5,
        b: 0.02,
        c: 0.,
        d: 0.,
    });
    road.elevations = vec![CubicPoly {
        s0: 0.,
        a: 2.,
        b: 0.1,
        c: 0.,
        d: 0.,
    }];
    let layout = RoadLayout {
        roads: vec![road],
        ..Default::default()
    };
    let net = RoadNetwork::from_layout(&layout, 100.).unwrap();
    let lane = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == -1)
        .unwrap();
    let sample = net
        .sample_lane_geometry(lane.index, lane.lane_station(30.).unwrap())
        .unwrap();
    close(sample.width, 3.8);
    close(sample.position.y, -1.5);
    close(sample.position.z, 5.);
    angle(sample.heading, 0.03_f64.atan());
    close(sample.pitch, -0.1_f64.atan2(1_f64.hypot(0.03)));
    close(sample.curvature, 0.002 / (1_f64 + 0.03 * 0.03).powf(1.5));
}

#[test]
fn spiral_and_normalized_polynomial_use_station_derivatives() {
    let mut road = straight_street(1, [0., 0.], [100., 0.], false).unwrap();
    road.auto_junctions = false;
    for kind in [
        PlanGeometryKind::Spiral {
            curv_start: 0.,
            curv_end: 0.02,
        },
        PlanGeometryKind::ParamPoly3 {
            a_u: 0.,
            b_u: 100.,
            c_u: -5.,
            d_u: 2.,
            a_v: 0.,
            b_v: 2.,
            c_v: 10.,
            d_v: -4.,
            arc_length_range: false,
        },
    ] {
        road.geometries[0].kind = kind;
        let net = RoadNetwork::from_layout(
            &RoadLayout {
                roads: vec![road.clone()],
                ..Default::default()
            },
            11.,
        )
        .unwrap();
        for lane in &net.driving_lanes {
            let at = |s| net.sample_lane_geometry(lane.index, s).unwrap();
            let (a, b, m) = (at(39.999), at(40.001), at(40.));
            let (dx, dy) = (b.position.x - a.position.x, b.position.y - a.position.y);
            angle(m.heading, dy.atan2(dx));
            close(m.curvature, (b.heading - a.heading) / dx.hypot(dy));
        }
    }
}

#[test]
fn compound_arc_length_maps_rules_and_preserves_each_road_seam() {
    use movara_core::road_layout::LaneSpeed;
    let mut road = straight_street(1, [0., 0.], [100., 0.], false).unwrap();
    road.auto_junctions = false;
    let mut arc = road.geometries[0];
    road.geometries[0].length = 20.;
    arc.s = 20.;
    arc.x = 20.;
    arc.length = 80.;
    arc.kind = PlanGeometryKind::Arc { curvature: 0.02 };
    road.geometries.push(arc);
    let section = &mut road.lane_sections[0];
    for lane in [&mut section.left[0], &mut section.right[0]] {
        lane.speeds = vec![LaneSpeed {
            s_offset: 50.,
            mps: 8.,
        }];
    }
    let layout = RoadLayout {
        roads: vec![road],
        ..Default::default()
    };
    for step in [0.5, 17., 300.] {
        let net = RoadNetwork::from_layout(&layout, step).unwrap();
        for lane in &net.driving_lanes {
            let forward = lane.key.lane_id < 0;
            let ratio = if forward { 1.035 } else { 0.965 };
            close(lane.length, 20. + 80. * ratio);
            let at = if forward {
                20. + 30. * ratio
            } else {
                50. * ratio
            };
            close(lane.lane_station(50.).unwrap(), at);
            close(lane.speed_changes[0].0, at);
            close(lane.speed_limit_at(lane.lane_station(50.).unwrap()), 8.);
            assert!(lane.speed_limit_at(lane.lane_station(49.99).unwrap()) > 8.);
            for r in [0., 1., 19.999, 20., 20.001, 50., 100.] {
                let s = lane.lane_station(r).unwrap();
                close(lane.road_station(s).unwrap(), r);
                let pose = net.sample_lane_pose(lane.index, s).unwrap();
                let expected = layout.roads[0]
                    .eval_lane_center(0, lane.key.lane_id, r)
                    .unwrap();
                close(pose.position.x, expected.position.x);
                close(pose.position.y, expected.position.y);
            }
            assert!(lane.lane_station(100.1).is_err());
            assert!(lane.road_station(lane.length + 0.1).is_err());
            for (&s, v) in lane.stations.iter().zip(&lane.polyline) {
                let pose = net.sample_lane_pose(lane.index, s).unwrap();
                close(v.x, pose.position.x);
                close(v.y, pose.position.y);
            }
        }
    }
}

#[test]
fn polynomial_parameter_and_spiral_are_not_constant_speed_lanes() {
    let mut road = straight_street(1, [0., 0.], [100., 0.], false).unwrap();
    road.auto_junctions = false;
    // The entire 100 m segment is straight but the normalized parameter is nonlinear.
    road.geometries[0].kind = PlanGeometryKind::ParamPoly3 {
        a_u: 0.,
        b_u: 0.,
        c_u: 100.,
        d_u: 0.,
        a_v: 0.,
        b_v: 0.,
        c_v: 0.,
        d_v: 0.,
        arc_length_range: false,
    };
    for spiral in [false, true] {
        if spiral {
            road.geometries[0].kind = PlanGeometryKind::Spiral {
                curv_start: 0.,
                curv_end: 0.02,
            };
        }
        let net = RoadNetwork::from_layout(
            &RoadLayout {
                roads: vec![road.clone()],
                ..Default::default()
            },
            120.,
        )
        .unwrap();
        for lane in &net.driving_lanes {
            let offset = lane.key.lane_id as f64 * 1.75;
            let len = |s: f64| {
                if spiral {
                    s - offset * 0.0001 * s * s
                } else {
                    0.01 * s * s
                }
            };
            close(lane.length, len(100.));
            for r in [0., 0.001, 1., 37., 50., 92., 100.] {
                let s = if offset > 0. {
                    len(100.) - len(r)
                } else {
                    len(r)
                };
                close(lane.lane_station(r).unwrap(), s);
                close(lane.road_station(s).unwrap(), r);
                if !spiral {
                    close(
                        net.sample_lane_pose(lane.index, s).unwrap().position.x,
                        len(r),
                    );
                }
            }
        }
    }
}

#[test]
fn changing_bank_links_lane_pose_marking_surface_and_sidewalk() {
    let mut road = straight_street(1, [0., 0.], [100., 0.], false).unwrap();
    road.auto_junctions = false;
    road.bank_angles = vec![CubicPoly {
        s0: 0.,
        a: 0.,
        b: 0.002,
        c: 0.,
        d: 0.,
    }];
    road.elevations = vec![CubicPoly {
        s0: 0.,
        a: 0.,
        b: 0.05,
        c: 0.,
        d: 0.,
    }];
    let net = RoadNetwork::from_layout(
        &RoadLayout {
            roads: vec![road],
            ..Default::default()
        },
        5.,
    )
    .unwrap();
    let (sin, cos) = 0.1_f64.sin_cos();
    for lane in &net.driving_lanes {
        let t = lane.key.lane_id as f64 * 1.75;
        let s = lane.lane_station(50.).unwrap();
        let pose = net.sample_lane_pose(lane.index, s).unwrap();
        close(pose.position.x, 50.);
        close(pose.position.y, t * cos);
        close(pose.position.z, 2.5 + t * sin);
        close(pose.roll, -t.signum() * 0.1);
        close(
            pose.pitch,
            t.signum() * (0.05 + t * cos * 0.002).atan2(1_f64.hypot(t * sin * 0.002)),
        );
        let (a, b) = (
            net.sample_lane_geometry(lane.index, s - 0.01).unwrap(),
            net.sample_lane_geometry(lane.index, s + 0.01).unwrap(),
        );
        close(
            (a.position.x - b.position.x).hypot(a.position.y - b.position.y),
            0.02,
        );
        close(
            (b.heading - a.heading) / 0.02,
            net.sample_lane_geometry(lane.index, s).unwrap().curvature,
        );
        let surface = net
            .road_surfaces
            .iter()
            .find(|p| p.key == lane.key)
            .unwrap();
        let outer = surface.outer_boundary[10];
        close(outer.z, 2.5 + 2. * t * sin);
        close(outer.y, 2. * t * cos);
        let paint = net
            .road_markings
            .iter()
            .find(|p| p.key == lane.key)
            .unwrap();
        close(paint.polyline[10].z, outer.z);
    }
    for walk in &net.sidewalks {
        let center = walk[10];
        close(center.z, 2.5 + center.y * 0.1_f64.tan());
    }
}

#[test]
fn diagnostics_compare_one_sided_tangents_in_travel_order_without_rewriting() {
    let mut road = straight_street(1, [0., 0.], [100., 0.], false).unwrap();
    road.auto_junctions = false;
    let mut tail = road.geometries[0];
    road.geometries[0].length = 40.;
    tail.s = 40.;
    tail.x = 40.;
    tail.y = 0.2;
    tail.hdg = 0.1;
    tail.length = 60.;
    road.geometries.push(tail);
    let layout = RoadLayout {
        roads: vec![road],
        ..Default::default()
    };
    let net = RoadNetwork::from_layout(&layout, 120.).unwrap();
    let joins = net.lane_joins().unwrap();
    assert_eq!(joins.len(), 2);
    for join in joins {
        assert_eq!(join.from, join.to);
        close(join.from_road_s, 40.);
        close(join.to_road_s, 40.);
        assert!(join.gap_m > 0.19);
        close(
            join.heading_delta_rad,
            if join.from.lane_id < 0 { 0.1 } else { -0.1 },
        );
    }
    close(layout.roads[0].geometries[1].y, 0.2);
}

#[test]
fn paint_carrier_does_not_get_an_inferred_merge() {
    let mut road = straight_street(1, [0., 0.], [100., 0.], false).unwrap();
    road.auto_junctions = false;
    let mut second = road.lane_sections[0].clone();
    second.s = 50.;
    road.lane_sections[0].right[0].widths[0].a = 0.;
    road.lane_sections.push(second);
    let net = RoadNetwork::from_layout(
        &RoadLayout {
            roads: vec![road],
            ..Default::default()
        },
        10.,
    )
    .unwrap();
    let marker = net
        .driving_lanes
        .iter()
        .find(|l| l.key.section_index == 0 && l.key.lane_id == -1)
        .unwrap();
    assert!(marker.successors.is_empty());
    assert!(!net.entry_lanes.contains(&marker.index));
    assert!(net.road_markings.iter().any(|m| m.key == marker.key));
}

#[test]
fn arc_intersections_use_true_tangents_and_connect_every_sidewalk() {
    use movara_core::{OpenWorldTraffic, SidewalkPosition, TrafficFlowConfig};
    for (tee, other_arc, reverse) in [
        (false, false, false),
        (false, false, true),
        (false, true, false),
        (true, false, false),
        (true, false, true),
    ] {
        let mut p = RoadProject::blank("Curve".into());
        let arc = LayoutEdit::DrawCurve {
            id: 1,
            start: [-100., 0.],
            through: [0., 25.],
            end: [100., 0.],
            crossing: true,
        };
        let end = if tee { [0., 25.] } else { [0., 120.] };
        let second = if other_arc {
            LayoutEdit::DrawCurve {
                id: 2,
                start: [-12., -90.],
                through: [0., 25.],
                end,
                crossing: true,
            }
        } else {
            LayoutEdit::AddRoad {
                road: Box::new(straight_street(2, [0., -90.], end, true).unwrap()),
                index: None,
            }
        };
        let mut edits = vec![arc, second];
        if reverse {
            edits.reverse();
        }
        let net = p
            .transact(p.base(), ProjectAction::Apply(edits))
            .unwrap()
            .unwrap();
        let legs = if tee { 3 } else { 4 };
        assert_eq!(net.crosswalks.len(), legs);
        assert_eq!(net.sidewalk_links.len(), legs * 2);
        assert_eq!(net.driving_lanes.len(), legs * (legs + 1));
        assert_eq!(net.signalized_junctions.len(), usize::from(!tee));
        for j in net.lane_joins().unwrap() {
            assert!(j.gap_m < 1e-7 && j.heading_delta_rad.abs() < 1e-7, "{j:?}");
        }
        let full = &p.layout().roads[usize::from(reverse)];
        let parts = p.resolved_layout().unwrap();
        for road in parts.roads.iter().filter(|r| r.id == "1" || r.id == "1@1") {
            for s in [0., road.length * 0.5, road.length] {
                let a = road.eval_reference_line(s).unwrap();
                let at =
                    movara_scene::street_station(full.geometries[0], a.position.x, a.position.y);
                let b = full.eval_reference_line(at).unwrap();
                close(a.position.x, b.position.x);
                close(a.position.y, b.position.y);
                angle(a.heading, b.heading);
            }
        }
        let mut world = OpenWorldTraffic::new_with_clear_junctions(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 10,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let pt = |sidewalk| SidewalkPosition { sidewalk, s: 2. };
        for i in 1..legs * 2 {
            world.pedestrian_route(pt(0), pt(i)).unwrap();
        }
        let mut entered = false;
        for _ in 0..1200 {
            world.step(0.02).unwrap();
            entered |= world
                .vehicles()
                .iter()
                .any(|v| world.network().driving_lanes[v.lane_index].is_junction_lane);
        }
        assert!(entered);
    }
}

#[test]
fn street_edits_restore_exact_arc_and_reject_invalid_revisions() {
    let mut p = RoadProject::blank("A".into());
    let curve = LayoutEdit::DrawCurve {
        id: 3,
        start: [0., 0.],
        through: [30., 12.],
        end: [100., 0.],
        crossing: true,
    };
    p.transact(p.base(), ProjectAction::Apply(vec![curve]))
        .unwrap();
    let original = p.clone();
    let reshape = |through| LayoutEdit::Street {
        extensions: vec![],
        id: "3".into(),
        start: [0., 0.],
        end: [120., 0.],
        through,
        crossing: false,
    };
    assert!(
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![reshape(Some([0., 0.]))])
        )
        .is_err()
    );
    assert_eq!(original, p);
    for through in [Some([40., -5.]), None] {
        p.transact(p.base(), ProjectAction::Apply(vec![reshape(through)]))
            .unwrap();
        let edited = p.layout().clone();
        assert_eq!(
            matches!(
                edited.roads[0].geometries[0].kind,
                PlanGeometryKind::Arc { .. }
            ),
            through.is_some()
        );
        p = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        p.transact(p.base(), ProjectAction::Undo).unwrap();
        assert_eq!(p.layout(), original.layout());
        p.transact(p.base(), ProjectAction::Redo).unwrap();
        assert_eq!(p.layout(), &edited);
        p.transact(p.base(), ProjectAction::Undo).unwrap();
    }
}

#[test]
fn crossings_on_both_sides_of_an_arc_have_distinct_junctions() {
    let mut p = RoadProject::blank("Double".into());
    let edits = vec![
        LayoutEdit::DrawCurve {
            id: 1,
            start: [-120., 0.],
            through: [0., 90.],
            end: [120., 0.],
            crossing: true,
        },
        LayoutEdit::AddRoad {
            road: Box::new(straight_street(2, [-200., 45.], [200., 45.], true).unwrap()),
            index: None,
        },
    ];
    let net = p
        .transact(p.base(), ProjectAction::Apply(edits))
        .unwrap()
        .unwrap();
    assert_eq!(net.signalized_junctions.len(), 2);
    assert_eq!(net.crosswalks.len(), 8);
    let resolved = p.resolved_layout().unwrap();
    assert_ne!(resolved.junctions[0].id, resolved.junctions[1].id);
    for j in net.lane_joins().unwrap() {
        assert!(j.gap_m < 1e-7 && j.heading_delta_rad.abs() < 1e-7, "{j:?}");
    }
}

#[test]
fn tangent_extensions_keep_one_editable_street_and_cross_a_shared_knot_once() {
    let mut p = RoadProject::blank("Alignment".into());
    let mut apply = |edit| {
        p.transact(p.base(), ProjectAction::Apply(vec![edit]))
            .unwrap()
    };
    let road = straight_street(1, [-150., 0.], [-80., 0.], true).unwrap();
    apply(LayoutEdit::AddRoad {
        road: Box::new(road),
        index: None,
    });
    for end in [[0., 0.], [80., 20.], [160., 20.]] {
        apply(LayoutEdit::ExtendStreet {
            id: "1".into(),
            end,
        });
    }
    assert_eq!(p.layout().roads.len(), 1);
    let before = p.layout().clone();
    let axis = &before.roads[0];
    assert_eq!(axis.geometries.len(), 4);
    assert_eq!(axis.geometries[1].kind, PlanGeometryKind::Line);
    for (i, g) in axis.geometries.iter().enumerate().skip(1) {
        let a = axis.eval_reference_line(g.s - 1e-8).unwrap();
        angle(a.heading, g.hdg);
        let at = movara_scene::source_station(axis, g.x, g.y).unwrap();
        assert!((at - g.s).abs() < 1e-7, "{i}");
    }
    let end = axis.eval_reference_line(axis.length).unwrap().position;
    close(end.x, 160.);
    close(end.y, 20.);
    p.transact(p.base(), ProjectAction::Undo).unwrap();
    assert_eq!(p.layout().roads[0].geometries.len(), 3);
    p.transact(p.base(), ProjectAction::Redo).unwrap();
    assert_eq!(p.layout(), &before);
    let invalid = LayoutEdit::ExtendStreet {
        id: "1".into(),
        end: [140., 20.],
    };
    assert!(
        p.transact(p.base(), ProjectAction::Apply(vec![invalid]))
            .is_err()
    );
    assert_eq!(p.layout(), &before);
    for x in [0., 3., 80.] {
        let cross = straight_street(2, [x, -120.], [x, 140.], true).unwrap();
        let net = p
            .transact(
                p.base(),
                ProjectAction::Apply(vec![LayoutEdit::AddRoad {
                    road: Box::new(cross),
                    index: None,
                }]),
            )
            .unwrap()
            .unwrap();
        assert_eq!(net.signalized_junctions.len(), 1);
        assert_eq!(net.crosswalks.len(), 4);
        assert_eq!(net.driving_lanes.len(), 20);
        for j in net.lane_joins().unwrap() {
            assert!(
                j.gap_m < 1e-7 && j.heading_delta_rad.abs() < 1e-7,
                "{x} {j:?}"
            );
        }
        let layout = p.resolved_layout().unwrap();
        assert_eq!(
            layout
                .roads
                .iter()
                .filter(|r| r.junction_id.is_some()
                    && r.id.starts_with("1")
                    && r.id.contains(">1")
                    && r.geometries.len() == 2)
                .count(),
            2
        );
        p = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        p.transact(p.base(), ProjectAction::Undo).unwrap();
        assert_eq!(p.layout(), &before);
    }
}

#[test]
fn control_path_rounds_corners_and_supports_short_edits() {
    let mut p = RoadProject::blank("Path".into());
    let draw = LayoutEdit::AddRoad {
        road: Box::new(straight_street(1, [0., 0.], [3., 0.], true).unwrap()),
        index: None,
    };
    p.transact(p.base(), ProjectAction::Apply(vec![draw]))
        .unwrap();
    let path = LayoutEdit::StreetPath {
        tangents: vec![],
        radii: vec![],
        id: "1".into(),
        points: vec![[-30., 0.], [0., 0.], [0., 30.], [30., 30.]],
    };
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![path]))
        .unwrap()
        .unwrap();
    assert!(net.junction_centers.is_empty());
    assert!(net.crosswalks.is_empty());
    assert!(p.layout().roads[0].objects.is_empty());
    let road = &p.layout().roads[0];
    assert_eq!(road.geometries.len(), 5);
    for pair in road.geometries.windows(2) {
        let s = pair[1].s;
        let prev = road.eval_reference_line(s - 1e-8).unwrap();
        let next = road.eval_reference_line(s).unwrap();
        angle(prev.heading, next.heading);
    }
    p.transact(p.base(), ProjectAction::Undo).unwrap();
    assert_eq!(p.layout().roads[0].length, 3.);
    p.transact(p.base(), ProjectAction::Redo).unwrap();
    assert_eq!(p.layout().roads[0].control_points.len(), 4);
    let old = p.clone();
    let bad = LayoutEdit::StreetPath {
        tangents: vec![],
        radii: vec![],
        id: "1".into(),
        points: vec![[0., 0.], [2., 0.], [2., 3.]],
    };
    assert!(
        p.transact(p.base(), ProjectAction::Apply(vec![bad]))
            .is_err()
    );
    assert_eq!(p, old);
}

#[test]
fn endpoint_links_preserve_signed_lanes_sidewalks_and_no_signals() {
    for front in [false, true] {
        for back in [false, true] {
            for end in [[60., 0.], [0., 60.], [40., -40.]] {
                let mut p = RoadProject::blank("Join".into());
                let [a, b] = if front {
                    [[0., 0.], [-60., 0.]]
                } else {
                    [[-60., 0.], [0., 0.]]
                };
                let [c, d] = if back {
                    [[0., 0.], end]
                } else {
                    [end, [0., 0.]]
                };
                let draw = |id, x, y| LayoutEdit::AddRoad {
                    road: Box::new(straight_street(id, x, y, true).unwrap()),
                    index: None,
                };
                let net = p
                    .transact(
                        p.base(),
                        ProjectAction::Apply(vec![draw(1, a, b), draw(2, c, d)]),
                    )
                    .unwrap()
                    .unwrap();
                assert!(net.junction_centers.is_empty() && net.signals.is_empty());
                assert_eq!(net.entry_lanes.len(), 2);
                assert_eq!(net.exit_lanes.len(), 2);
                for join in net.lane_joins().unwrap() {
                    assert!(
                        join.gap_m < 1e-6 && join.heading_delta_rad.abs() < 1e-6,
                        "{join:?}"
                    );
                }
                assert_eq!(net.sidewalk_links.len(), if end[1] == 0. { 2 } else { 4 });
            }
        }
    }
}

#[test]
fn prepend_to_an_arc_and_snap_the_other_end_to_a_street() {
    let mut p = RoadProject::blank("Bend".into());
    let arc = LayoutEdit::DrawCurve {
        id: 1,
        start: [0., 0.],
        through: [40., 10.],
        end: [80., 0.],
        crossing: true,
    };
    let prepend = LayoutEdit::PrependStreet {
        id: "1".into(),
        start: [-60., -10.],
    };
    let join = LayoutEdit::AddRoad {
        road: Box::new(straight_street(2, [80., 0.], [100., -60.], true).unwrap()),
        index: None,
    };
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![arc, prepend, join]))
        .unwrap()
        .unwrap();
    assert_eq!(net.entry_lanes.len(), 2);
    let start = p.layout().roads[0].eval_reference_line(0.).unwrap();
    close(start.position.x, -60.);
    close(start.position.y, -10.);
    for join in net.lane_joins().unwrap() {
        assert!(
            join.gap_m < 1e-6 && join.heading_delta_rad.abs() < 1e-6,
            "{join:?}"
        );
    }
}

#[test]
fn corner_radius_survives_prepend_reopen_and_undo() {
    let mut p = RoadProject::blank("Corners".into());
    let draw = LayoutEdit::AddRoad {
        road: Box::new(straight_street(1, [0., 0.], [40., 0.], false).unwrap()),
        index: None,
    };
    let path = |r: f64| LayoutEdit::StreetPath {
        tangents: vec![],
        id: "1".into(),
        points: vec![[0., 0.], [40., 0.], [40., 40.], [80., 40.]],
        radii: vec![Some(r), None],
    };
    p.transact(p.base(), ProjectAction::Apply(vec![draw, path(12.)]))
        .unwrap();
    let old = p.clone();
    for r in [5.9, 23.] {
        assert!(
            p.transact(p.base(), ProjectAction::Apply(vec![path(r)]))
                .is_err()
        );
        assert_eq!(p, old);
    }
    let before = &p.layout().roads[0].geometries;
    for (i, expected) in [(1, 12.), (3, 18.)] {
        let PlanGeometryKind::Arc { curvature } = before[i].kind else {
            panic!()
        };
        close(curvature.abs().recip(), expected);
    }
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::PrependStreet {
            id: "1".into(),
            start: [-20., 0.],
        }]),
    )
    .unwrap();
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    p.resolved_layout().unwrap();
    assert_eq!(p.layout().roads[0].corner_radii, [None, Some(12.), None]);
    p.transact(p.base(), ProjectAction::Undo).unwrap();
    assert_eq!(p.layout().roads[0], old.layout().roads[0]);
}

#[test]
fn prepend_rejects_incomplete_geometry_in_same_batch() {
    let mut p = RoadProject::blank("Empty".into());
    let mut road = straight_street(1, [0., 0.], [10., 0.], false).unwrap();
    road.geometries.clear();
    let batch = vec![
        LayoutEdit::AddRoad {
            road: Box::new(road),
            index: None,
        },
        LayoutEdit::PrependStreet {
            id: "1".into(),
            start: [-4., 0.],
        },
    ];
    assert!(p.transact(p.base(), ProjectAction::Apply(batch)).is_err());
    assert!(p.layout().roads.is_empty());
}

#[test]
fn xodr_import_creates_controls_and_preserves_every_original_primitive() {
    let xml = include_str!("../../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let mut p = RoadProject::from_xodr("Town", xml.into()).unwrap();
    let raw = movara_core::parse_xodr(xml).unwrap();
    let original = p.layout().clone();
    for (road, source) in original.roads.iter().zip(&raw.layout.roads) {
        assert!(!road.reference_controls.is_empty());
        let mut unedited = road.clone();
        unedited.reference_controls.clear();
        assert_eq!(&unedited, source);
        for s in [0., road.length / 2., road.length] {
            assert_eq!(
                road.eval_reference_line(s).unwrap(),
                source.eval_reference_line(s).unwrap()
            );
        }
    }
    let road = original.roads.iter().find(|r| r.id == "1").unwrap();
    let station = road.reference_controls[0].s;
    close(station, road.geometries[1].s);
    let change = |dy| {
        ProjectAction::Apply(vec![LayoutEdit::MoveReferencePoint {
            id: "1".into(),
            index: 0,
            offset: [0., dy],
        }])
    };
    let net = p.transact(p.base(), change(2.)).unwrap().unwrap();
    let moved = p.layout().roads.iter().find(|r| r.id == "1").unwrap();
    assert_eq!(road.geometries, moved.reference_base);
    assert_ne!(road.geometries, moved.geometries);
    assert_eq!(road.lane_sections, moved.lane_sections);
    assert_eq!(original.junctions, p.layout().junctions);
    for s in [0., road.length] {
        let a = road.eval_reference_line(s).unwrap();
        let b = moved.eval_reference_line(s).unwrap();
        close(a.position.x, b.position.x);
        close(a.position.y, b.position.y);
        close(a.heading.cos(), b.heading.cos());
        close(a.heading.sin(), b.heading.sin());
    }
    let sample = |r: &movara_core::road_layout::RoadSpec| r.eval_reference_line(station).unwrap();
    close(sample(moved).position.y - sample(road).position.y, 2.);
    let lane = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "1" && l.key.section_index == 0)
        .unwrap();
    let s = station * 0.5;
    let pose = net
        .sample_lane_geometry(lane.index, lane.lane_station(s).unwrap())
        .unwrap();
    let point = |s| moved.eval_lane_center(0, lane.key.lane_id, s).unwrap();
    close(point(s).position.y, pose.position.y);
    let a = point(s - 1e-3);
    let b = point(s + 1e-3);
    let ds = (b.position.x - a.position.x).hypot(b.position.y - a.position.y);
    let sign = if lane.key.lane_id < 0 { 1. } else { -1. };
    close((b.heading - a.heading) * sign / ds, pose.curvature);
    let mut reopened: RoadProject =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert!(reopened.transact(reopened.base(), change(200.)).is_err());
    assert_eq!(reopened, p);
    reopened
        .transact(reopened.base(), ProjectAction::Undo)
        .unwrap();
    assert_eq!(reopened.layout(), &original);
    reopened
        .transact(reopened.base(), ProjectAction::Redo)
        .unwrap();
    assert_eq!(reopened.layout(), p.layout());
}

#[test]
fn rounded_loop_joins_both_directions_and_preserves_corner_radii() {
    for front in [false, true] {
        let mut p = RoadProject::blank("Loop".into());
        let draw = LayoutEdit::AddRoad {
            road: Box::new(straight_street(1, [0., 0.], [120., 0.], false).unwrap()),
            index: None,
        };
        let path = LayoutEdit::StreetPath {
            tangents: vec![],
            id: "1".into(),
            points: vec![[0., 0.], [120., 0.], [120., 90.], [0., 90.]],
            radii: vec![Some(18.), Some(15.)],
        };
        p.transact(p.base(), ProjectAction::Apply(vec![draw, path]))
            .unwrap();
        let close = if front {
            LayoutEdit::PrependStreet {
                id: "1".into(),
                start: [0., 90.],
            }
        } else {
            LayoutEdit::ExtendStreet {
                id: "1".into(),
                end: [0., 0.],
            }
        };
        let net = p
            .transact(p.base(), ProjectAction::Apply(vec![close]))
            .unwrap()
            .unwrap();
        assert!(net.junction_centers.is_empty() && net.signals.is_empty());
        assert!(net.entry_lanes.is_empty() && net.exit_lanes.is_empty());
        assert_eq!(net.sidewalk_links.len(), 2);
        assert!(
            net.driving_lanes
                .iter()
                .all(|l| l.successors == [l.index] && l.predecessors == [l.index])
        );
        let road = &p.layout().roads[0];
        assert_eq!(road.geometries.len(), 8);
        assert_eq!(
            road.corner_radii[if front { 2..4 } else { 1..3 }],
            [Some(18.), Some(15.)]
        );
        let a = road.eval_reference_line(0.).unwrap();
        let b = road.eval_reference_line(road.length).unwrap();
        assert!((a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 1e-7);
        angle(a.heading, b.heading);
        p.transact(p.base(), ProjectAction::Undo).unwrap();
        assert_eq!(p.layout().roads[0].control_points.len(), 4);
        p.transact(p.base(), ProjectAction::Redo).unwrap();
        let branch = LayoutEdit::AddRoad {
            road: Box::new(straight_street(2, [60., -70.], [60., 0.], false).unwrap()),
            index: None,
        };
        let net = p
            .transact(p.base(), ProjectAction::Apply(vec![branch]))
            .unwrap()
            .unwrap();
        assert_eq!(net.junction_centers.len(), 1);
        for join in net.lane_joins().unwrap() {
            assert!(
                join.gap_m < 1e-6 && join.heading_delta_rad.abs() < 1e-6,
                "{join:?}"
            );
        }
    }
}

#[test]
fn taper_crosswalks_and_reversible_edits() {
    let mut p = RoadProject::blank("Stop".into());
    let width = LayoutEdit::LaneWidths {
        road: "1".into(),
        lane: -1,
        points: vec![[0., 3.5], [20., 3.5], [40., 6.], [60., 6.], [80., 3.5]],
    };
    let walks = LayoutEdit::StreetCrosswalks {
        id: "1".into(),
        auto_width: Some(4.),
        crossings: vec![[50., 5.], [90., 2.]],
    };
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![
                LayoutEdit::AddRoad {
                    road: Box::new(straight_street(1, [0., 0.], [150., 0.], true).unwrap()),
                    index: None,
                },
                width,
                walks,
            ]),
        )
        .unwrap()
        .unwrap();
    let r = &p.layout().roads[0];
    close(r.eval_lane_center(0, -1, 30.).unwrap().width, 4.75);
    close(r.eval_lane_center(0, -1, 40.).unwrap().heading, 0.);
    close(r.eval_lane_center(0, -1, 50.).unwrap().width, 6.);
    close(r.eval_lane_center(0, -1, 80.).unwrap().width, 3.5);
    assert_eq!(net.crosswalks.len(), 2);
    // Transferring an active project keeps the two explicit crossings and
    // turns the old placeholder into a junction setting.
    let mut transfer = serde_json::to_value(&p).unwrap();
    let road = &mut transfer["layout"]["roads"][0];
    road.as_object_mut()
        .unwrap()
        .remove("junction_crosswalk_width");
    let objects = road["objects"].as_array_mut().unwrap();
    let mut template = objects[0].clone();
    template["id"] = "walk-1".into();
    template["s"] = 75.0.into();
    template["width"] = 4.0.into();
    objects.insert(0, template);
    let restored: RoadProject = serde_json::from_value(transfer).unwrap();
    assert_eq!(restored.layout(), p.layout());
    let w = net.crosswalks.iter().find(|w| w.width == 5.).unwrap();
    close(w.length, 9.5);
    close(w.center.y, -1.25);
    let saved = p.clone();
    let crossing = |x| LayoutEdit::AddRoad {
        road: Box::new(straight_street(2, [x, -60.], [x, 60.], false).unwrap()),
        index: None,
    };
    assert!(
        p.transact(p.base(), ProjectAction::Apply(vec![crossing(50.)]))
            .is_err()
    );
    assert_eq!(p, saved);
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![crossing(120.)]))
        .unwrap()
        .unwrap();
    assert_eq!(net.crosswalks.len(), 4);
    p.transact(p.base(), ProjectAction::Undo).unwrap();
    assert_eq!(p.layout(), saved.layout());
    let mut reopened: RoadProject =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    reopened
        .transact(reopened.base(), ProjectAction::Redo)
        .unwrap();
}

#[test]
fn imported_open_end_joins_without_rewriting_source() {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="4"/><road id="1" length="100" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
    <lanes><laneSection s="0">
    <left><lane id="1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></left>
    <center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right>
    </laneSection></lanes></road></OpenDRIVE>"#;
    let mut p = RoadProject::from_xodr("Join", xml.into()).unwrap();
    let original = p.clone();
    let add = |x, y| LayoutEdit::AddRoad {
        road: Box::new(straight_street(2, [100., 0.], [x, y], false).unwrap()),
        index: None,
    };
    assert!(
        p.transact(p.base(), ProjectAction::Apply(vec![add(200., 30.)]))
            .is_err()
    );
    assert_eq!(original, p);
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![add(200., 0.)]))
        .unwrap()
        .unwrap();
    assert_eq!(net.entry_lanes.len(), 2);
    assert_eq!(net.exit_lanes.len(), 2);
    assert_eq!(net.lane_joins().unwrap().len(), 2);
    assert_eq!(p.layout().roads[0], original.layout().roads[0]);
    p.transact(p.base(), ProjectAction::Undo).unwrap();
    assert_eq!(p.layout(), original.layout());
}
