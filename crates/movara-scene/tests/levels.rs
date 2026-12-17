use movara_core::{CoreError, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficSign};
use movara_scene::{
    ApproachControl, ApproachSign, JunctionControl, LayoutEdit, ProjectAction, RoadProject,
    vertical_profile,
};
fn apply(p: &mut RoadProject, edits: Vec<LayoutEdit>) -> Result<RoadNetwork, CoreError> {
    Ok(p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap())
}
fn ring(arms: usize, radius: f64) -> LayoutEdit {
    LayoutEdit::CreateRoundabout {
        center: [7., 4.],
        radius,
        width: 4.5,
        arms,
        lanes: 1,
        rotation: 13.,
        length: 90.,
        crossing: true,
    }
}
#[test]
fn roundabout() -> Result<(), CoreError> {
    for arms in 3..=6 {
        let mut p = RoadProject::blank("Roundabout".into());
        let radius = 8. * arms as f64;
        let net = apply(&mut p, vec![ring(arms, radius)])?;
        assert_eq!(net.crosswalks.len(), arms);
        assert_eq!(
            net.signals
                .iter()
                .filter(|s| s.sign == Some(TrafficSign::Yield))
                .count(),
            arms
        );
        assert_eq!(net.entry_lanes.len(), arms);
        assert_eq!(net.exit_lanes.len(), arms);
        let walk = empty(net.clone())?;
        let positions = net
            .sidewalk_keys
            .iter()
            .enumerate()
            .filter(|(_, k)| k.road_id.parse::<usize>().is_ok_and(|n| n > 1))
            .map(|(sidewalk, _)| movara_core::SidewalkPosition { sidewalk, s: 2. })
            .collect::<Vec<_>>();
        assert_eq!(positions.len(), 2 * arms);
        for &end in &positions {
            walk.pedestrian_route(positions[0], end)?;
        }
        assert!(
            net.sidewalk_keys
                .iter()
                .all(|k| k.lane_id < 0 || k.road_id.split('@').next() != Some("1"))
        );
        for &start in &net.entry_lanes {
            let mut reached = std::collections::BTreeSet::new();
            let mut todo = vec![start];
            while let Some(i) = todo.pop() {
                if reached.insert(i) {
                    todo.extend(net.driving_lanes[i].successors.iter().copied());
                }
            }
            assert!(net.exit_lanes.iter().all(|v| reached.contains(v)));
        }
        let before = p.layout().clone();
        let resized = apply(
            &mut p,
            vec![LayoutEdit::ResizeRoundabout {
                id: "1".into(),
                radius: radius + 4.,
                width: Some(5.),
            }],
        )?;
        assert_eq!(resized.exit_lanes.len(), arms);
        let mut reopened: RoadProject =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        reopened.transact(reopened.base(), ProjectAction::Undo)?;
        assert_eq!(reopened.layout(), &before);
        reopened.transact(reopened.base(), ProjectAction::Redo)?;
        assert_eq!(reopened.layout(), p.layout());
    }
    Ok(())
}

#[test]
fn drive_a_lap_before_taking_the_exit() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Lap".into());
    let mut net = apply(&mut p, vec![ring(4, 32.)])?;
    let start = net.entry_lanes[0];
    net.entry_lanes = vec![start];
    let mut route = vec![];
    let mut lane = start;
    let mut exits = 0;
    loop {
        let options = &net.driving_lanes[lane].successors;
        assert!(route.len() < 32 && !options.is_empty());
        let outbound = |i: usize| {
            net.driving_lanes[i]
                .successors
                .iter()
                .any(|s| net.exit_lanes.contains(s))
        };
        if options.len() == 2 {
            exits += 1;
        }
        lane = *options
            .iter()
            .find(|&&i| outbound(i) == (exits == 5))
            .unwrap();
        route.push(lane);
        if exits == 5 {
            route.push(net.driving_lanes[lane].successors[0]);
            break;
        }
    }
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            traffic_model: movara_core::TrafficModelPreset::CarlaTm,
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    let mut index = 0;
    let mut id = None;
    for _ in 0..8000 {
        world.step(0.02)?;
        if let Some(car) = world.vehicles().first() {
            if id.is_none() {
                assert_eq!(car.lane_index, start);
                let actor = car.id;
                id = Some(actor);
                world.set_tm_route(actor, &route)?;
            } else {
                assert_eq!(Some(car.id), id);
                if car.lane_index == route[index] {
                    index += 1;
                    if index == route.len() {
                        return Ok(());
                    }
                }
            }
        }
    }
    panic!("stalled at step {index} of {route:?}");
}

fn cross() -> Result<RoadProject, CoreError> {
    let mut p = RoadProject::blank("Overpass".into());
    for (a, b) in [([-140., 0.], [140., 0.]), ([0., -140.], [0., 140.])] {
        let add = p.draw_street(a, None, b, true, [1, 1])?;
        apply(&mut p, vec![add])?;
    }
    Ok(p)
}
fn profile(points: Vec<[f64; 3]>) -> LayoutEdit {
    LayoutEdit::StreetProfile {
        id: "2".into(),
        points,
    }
}

#[test]
fn grade_separation_and_clearance() -> Result<(), CoreError> {
    let mut p = cross()?;
    let flat = p.compile()?.unwrap();
    assert_eq!(flat.crosswalks.len(), 4);
    let before = p.base();
    for points in [
        vec![[0., 4., 0.], [280., 4., 0.]],
        vec![
            [0., 0., 0.],
            [135., 4., 0.],
            [140., 6., 0.],
            [145., 4., 0.],
            [280., 0., 0.],
        ],
    ] {
        assert!(apply(&mut p, vec![profile(points)]).is_err());
        assert_eq!(before, p.base());
    }
    let deck = apply(
        &mut p,
        vec![profile(vec![
            [0., 0., 0.],
            [100., 6., 0.],
            [180., 6., 0.],
            [280., 0., 0.],
        ])],
    )?;
    assert!(deck.crosswalks.is_empty() && deck.signals.is_empty());
    assert_eq!(deck.driving_lanes.len(), 4);
    let walk = empty(deck.clone())?;
    let on = |road: &str| movara_core::SidewalkPosition {
        sidewalk: deck
            .sidewalk_keys
            .iter()
            .position(|k| k.road_id == road)
            .unwrap(),
        s: 140.,
    };
    assert!(walk.pedestrian_route(on("1"), on("2")).is_err());
    for l in &deck.driving_lanes {
        assert!(l.successors.is_empty() && deck.lane_conflicts(l.index).is_empty());
        let mid = l
            .polyline
            .iter()
            .min_by(|a, b| a.x.hypot(a.y).total_cmp(&b.x.hypot(b.y)))
            .unwrap();
        assert_eq!(mid.z, if l.key.road_id == "2" { 6. } else { 0. });
    }
    assert_eq!(
        p.transact(p.base(), ProjectAction::Undo)?
            .unwrap()
            .crosswalks
            .len(),
        4
    );
    p.transact(p.base(), ProjectAction::Redo)?;
    assert_eq!(apply(&mut p, vec![profile(vec![])])?.crosswalks.len(), 4);
    Ok(())
}
#[test]
fn continuation_inherits_grade() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Ramp".into());
    let road = p.draw_street([0., 0.], None, [100., 0.], false, [1, 1])?;
    apply(
        &mut p,
        vec![
            road,
            LayoutEdit::StreetProfile {
                id: "1".into(),
                points: vec![[0., 0., 0.], [100., 4., 5.]],
            },
        ],
    )?;
    let next = p.draw_street([140., 0.], None, [100., 0.], false, [1, 1])?;
    apply(&mut p, vec![next])?;
    for (point, expected) in vertical_profile(&p.layout().roads[1])
        .iter()
        .zip([[0., 6., -5.], [40., 4., -5.]])
    {
        assert!(
            point
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-9)
        );
    }
    let before = p.layout().clone();
    apply(&mut p, vec![profile(vec![[0., 8., 0.], [40., 5., -3.]])])?;
    let linked = vertical_profile(&p.layout().roads[0]);
    let end = linked.last().unwrap();
    assert!((end[1] - 5.).abs() < 1e-8 && (end[2] - 3.).abs() < 1e-8);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(&before, p.layout());
    Ok(())
}
#[test]
fn separate_approach_controls() -> Result<(), CoreError> {
    let mut p = cross()?;
    let id = p.resolved_layout()?.junctions[0].id.clone();
    let control = |value| LayoutEdit::JunctionControl {
        id: id.clone(),
        control: Some(value),
    };
    let sign = |side, sign| ApproachSign {
        road: "1".into(),
        side,
        visit: 0,
        sign,
    };
    let signs = vec![
        sign(1, ApproachControl::Stop),
        sign(-1, ApproachControl::Yield),
    ];
    let net = apply(&mut p, vec![control(JunctionControl::Approaches { signs })])?;
    assert_eq!(net.signals.len(), 2);
    for s in [TrafficSign::Stop, TrafficSign::Yield] {
        assert!(net.signals.iter().any(|m| m.sign == Some(s)));
    }
    let none = apply(&mut p, vec![control(JunctionControl::Uncontrolled)])?;
    assert!(none.signals.is_empty());
    Ok(())
}

#[test]
fn split_and_rejoin_a_ramp_preserves_the_vertical_curve() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Ramp".into());
    let road = p.draw_street([0., 0.], None, [200., 0.], false, [1, 1])?;
    apply(
        &mut p,
        vec![
            road,
            LayoutEdit::StreetProfile {
                id: "1".into(),
                points: vec![[0., 0., 0.], [130., 6., 3.], [200., 8., 0.]],
            },
        ],
    )?;
    let source = p.layout().roads[0].clone();
    apply(
        &mut p,
        vec![LayoutEdit::SplitStreet {
            id: "1".into(),
            station: 80.,
            new_id: "2".into(),
        }],
    )?;
    let a = vertical_profile(&p.layout().roads[0]);
    let b = vertical_profile(&p.layout().roads[1]);
    assert!((a.last().unwrap()[1] - b[0][1]).abs() < 1e-9);
    assert!((a.last().unwrap()[2] - b[0][2]).abs() < 1e-9);
    apply(
        &mut p,
        vec![LayoutEdit::MergeStreets {
            id: "1".into(),
            other: "2".into(),
        }],
    )?;
    for s in 0..=200 {
        let a = source.eval_reference_line(f64::from(s))?;
        let b = p.layout().roads[0].eval_reference_line(f64::from(s))?;
        assert!((a.position.z - b.position.z).abs() < 1e-8 && (a.pitch - b.pitch).abs() < 1e-9);
    }
    Ok(())
}

fn empty(net: RoadNetwork) -> Result<OpenWorldTraffic, CoreError> {
    OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            traffic_model: movara_core::TrafficModelPreset::MovaraNative,
            ..Default::default()
        },
        42,
    )
}

#[test]
fn vehicles_on_two_levels_can_pass_simultaneously() -> Result<(), CoreError> {
    let mut p = cross()?;
    let net = apply(&mut p, vec![profile(vec![[0., 6., 0.], [280., 6., 0.]])])?;
    let lanes = net
        .driving_lanes
        .iter()
        .filter(|l| l.key.lane_id == -1)
        .map(|l| l.index)
        .collect::<Vec<_>>();
    let mut world = empty(net)?;
    for i in lanes {
        assert!(world.try_enter_vehicle(i)?.is_some());
    }
    let mut closest = f64::INFINITY;
    for _ in 0..3000 {
        let actions = world
            .vehicles()
            .iter()
            .map(|v| movara_core::AgentAction {
                vehicle_id: v.id,
                acceleration_mps2: ((10. - v.speed) / 0.02).clamp(-4., 2.),
                next_lane_index: None,
            })
            .collect::<Vec<_>>();
        world.step_with_actions(0.02, &actions)?;
        if let [a, b] = world.vehicles() {
            let (p, q) = (a.pose.position, b.pose.position);
            assert!(a.accident_contact_id().is_none() && b.accident_contact_id().is_none());
            closest = closest.min((p.x - q.x).hypot(p.y - q.y));
        } else {
            break;
        }
    }
    assert!(closest < 4.5, "closest projected distance {closest}");
    Ok(())
}

#[test]
fn ring_traffic_has_priority_at_the_merge() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Priority".into());
    let mut edit = ring(4, 40.);
    if let LayoutEdit::CreateRoundabout { length, .. } = &mut edit {
        *length = 54.;
    }
    let mut net = apply(&mut p, vec![edit])?;
    let branch = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "3" && l.key.lane_id == -1)
        .unwrap()
        .index;
    let entry = net.driving_lanes[branch].successors[0];
    let target = net.driving_lanes[entry].successors[0];
    let through = *net.driving_lanes[target]
        .predecessors
        .iter()
        .find(|&&i| i != entry)
        .unwrap();
    let circulating = net.driving_lanes[through].predecessors[0];
    assert!(
        net.lane_conflicts(entry)
            .iter()
            .any(|z| z.other_lane == through)
    );
    net.entry_lanes.push(circulating);
    let mut world = empty(net)?;
    let entering = world.try_enter_vehicle(branch)?.unwrap();
    let passing = world.try_enter_vehicle(circulating)?.unwrap();
    let mut order = vec![];
    for _ in 0..1500 {
        let actions = world
            .vehicles()
            .iter()
            .filter_map(|v| {
                let next = if v.lane_index == branch {
                    entry
                } else if v.lane_index == circulating {
                    through
                } else {
                    return None;
                };
                Some(movara_core::AgentAction {
                    vehicle_id: v.id,
                    acceleration_mps2: ((8. - v.speed) / 0.02).clamp(-4., 2.),
                    next_lane_index: Some(next),
                })
            })
            .collect::<Vec<_>>();
        world.step_with_actions(0.02, &actions)?;
        for v in world.vehicles() {
            assert!(v.accident_contact_id().is_none());
            if v.lane_index == target && !order.contains(&v.id) {
                order.push(v.id);
            }
        }
        if order.len() == 2 {
            break;
        }
    }
    assert_eq!(order, [passing, entering]);
    Ok(())
}

#[test]
fn road_lab_switches_between_bridge_intersection_and_underpass() -> Result<(), CoreError> {
    let mut scene: RoadProject =
        serde_json::from_str(include_str!("../../../assets/maps/RoadLab.movara.json")).unwrap();
    let original = scene.compile()?.unwrap();
    assert_eq!(original.crosswalks.len(), 4);
    let at_grade = scene.transact(scene.base(), ProjectAction::Undo)?.unwrap();
    assert_eq!(at_grade.crosswalks.len(), 8);
    let id = scene
        .resolved_layout()?
        .junctions
        .iter()
        .find(|j| j.connections.len() == 12)
        .unwrap()
        .id
        .clone();
    apply(
        &mut scene,
        vec![LayoutEdit::JunctionControl {
            id: id.clone(),
            control: Some(JunctionControl::AllStop),
        }],
    )?;
    let lower = apply(
        &mut scene,
        vec![LayoutEdit::StreetProfile {
            id: "6".into(),
            points: vec![
                [0., 0., 0.],
                [100., -6., 0.],
                [180., -6., 0.],
                [280., 0., 0.],
            ],
        }],
    )?;
    assert_eq!(lower.crosswalks.len(), 4);
    assert!(scene.junction_control(&id).is_none());
    assert_eq!(lower.driving_lanes.len(), original.driving_lanes.len());
    let mut reopened: RoadProject =
        serde_json::from_str(&serde_json::to_string(&scene).unwrap()).unwrap();
    assert_eq!(reopened.compile()?.unwrap(), lower);
    reopened.transact(reopened.base(), ProjectAction::Undo)?;
    assert_eq!(
        reopened.junction_control(&id),
        Some(JunctionControl::AllStop)
    );
    assert_eq!(
        reopened
            .transact(reopened.base(), ProjectAction::Undo)?
            .unwrap(),
        at_grade
    );
    Ok(())
}

#[test]
fn local_grade_between_a_crossing_and_a_branch_preserves_the_level_areas() -> Result<(), CoreError>
{
    let mut scene = cross()?;
    let branch = scene.draw_street([100., 94.], None, [0., 94.], true, [1, 1])?;
    apply(&mut scene, vec![branch])?;
    let before = scene.layout().clone();
    let build = scene.build()?;
    let main = &before.roads[1];
    let guide = build.topology.profile_guide(main).unwrap();
    let arm = build.topology.profile_guide(&before.roads[2]).unwrap();
    assert_eq!(guide.levels.len(), 2);
    assert_eq!(arm.levels.len(), 1);
    assert_eq!(arm.levels[0][1], before.roads[2].length);
    assert_eq!(guide.points.len(), 6);
    assert!(main.elevations.is_empty());
    let [[a, b], [c, d]] = guide.levels[..] else {
        unreachable!()
    };
    assert!(a < 140. && b > 140. && c < 234. && d > 234.);
    let mut points = guide.points;
    let mid = (b + c) / 2.;
    points.insert(3, [mid, 2., 1.]);
    let network = apply(&mut scene, vec![profile(points)])?;
    assert_eq!(network.junction_centers.len(), 2);
    let curve = &scene.layout().roads[1];
    for s in [a, 140., b, c, 234., d] {
        let p = curve.eval_reference_line(s)?;
        assert!(p.position.z.abs() < 1e-8 && p.pitch.abs() < 1e-8);
    }
    assert!((curve.eval_reference_line(mid)?.position.z - 2.).abs() < 1e-9);
    scene.transact(scene.base(), ProjectAction::Undo)?;
    assert_eq!(&before, scene.layout());
    Ok(())
}

#[test]
fn imported_alignment_keeps_connected_contact_and_reopens_exactly() -> Result<(), CoreError> {
    let mut scene =
        RoadProject::from_xodr("Fork", include_str!("fixtures/direct_fork.xodr").into())?;
    let before = scene.layout().clone();
    let build = scene.build()?;
    let guide = build.topology.profile_guide(&before.roads[0]).unwrap();
    assert_eq!(guide.fixed, [false, true]);
    let edit = |last| LayoutEdit::StreetProfile {
        id: "1".to_string(),
        points: vec![[0., 1., 0.], [60., 2., -1.], last],
    };
    for end in [[120., 0., 2.], [120., 3., 0.]] {
        assert!(
            apply(&mut scene, vec![edit(end)])
                .unwrap_err()
                .to_string()
                .contains("linked road ends")
        );
        assert_eq!(scene.layout(), &before);
    }
    apply(&mut scene, vec![edit([120., 0., 0.])])?;
    let changed = scene.layout().clone();
    let exported = RoadProject::from_xodr("Edited fork", scene.export_xodr()?.xml)?;
    let sample = exported.layout().roads[0].eval_reference_line(60.)?;
    assert!((sample.position.z - 2.).abs() < 1e-9);
    let mut scene: RoadProject =
        serde_json::from_str(&serde_json::to_string(&scene).unwrap()).unwrap();
    scene.transact(scene.base(), ProjectAction::Undo)?;
    assert_eq!(scene.layout(), &before);
    scene.transact(scene.base(), ProjectAction::Redo)?;
    assert_eq!(scene.layout(), &changed);
    Ok(())
}

#[test]
fn free_circle_accepts_irregular_approaches_including_the_seam() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Free circle".into());
    let net = apply(
        &mut p,
        vec![LayoutEdit::CreateCircle {
            center: [0., 0.],
            radius: 40.,
            width: 4.,
            lanes: 1,
        }],
    )?;
    assert_eq!(p.layout().roads.len(), 1);
    assert!(net.driving_lanes.iter().all(|l| !l.successors.is_empty()));
    for (i, degrees) in [0_f64, 87., 208., 278.].into_iter().enumerate() {
        let (sn, cs) = degrees.to_radians().sin_cos();
        let (mut a, mut b) = ([40. * cs, 40. * sn], [140. * cs, 140. * sn]);
        if i % 2 == 0 {
            std::mem::swap(&mut a, &mut b);
        }
        let before = p.layout().clone();
        let net = apply(
            &mut p,
            vec![LayoutEdit::AddRoad {
                road: Box::new(movara_scene::straight_street(i as i64 + 2, a, b, true)?),
                index: None,
            }],
        )?;
        assert_eq!(
            net.signals
                .iter()
                .filter(|s| s.sign == Some(TrafficSign::Yield))
                .count(),
            i + 1
        );
        assert_eq!(net.entry_lanes.len(), i + 1);
        let after = p.layout().clone();
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.layout(), &before);
        p.transact(p.base(), ProjectAction::Redo)?;
        assert_eq!(p.layout(), &after);
    }
    let copy = RoadProject::from_xodr("Circle", p.export_xodr()?.xml)?;
    assert_eq!(copy.compile()?.unwrap().entry_lanes.len(), 4);
    Ok(())
}

#[test]
fn small_circle_fits_returns_and_keeps_speed_changes_at_world_positions() -> Result<(), CoreError> {
    use movara_core::road_layout::LaneSpeed;
    let mut p = RoadProject::blank("Small circle".into());
    let radius = 16.;
    apply(
        &mut p,
        vec![
            LayoutEdit::CreateCircle {
                center: [0., 0.],
                radius,
                width: 4.,
                lanes: 1,
            },
            LayoutEdit::LaneSpeeds {
                road: "1".into(),
                section: 0,
                lane: -1,
                speeds: vec![
                    LaneSpeed {
                        s_offset: 0.,
                        mps: 8.,
                    },
                    LaneSpeed {
                        s_offset: 22.,
                        mps: 6.,
                    },
                    LaneSpeed {
                        s_offset: 60.,
                        mps: 9.,
                    },
                ],
            },
        ],
    )?;
    for (i, angle) in [0_f64, 92., 201., 275.].into_iter().enumerate() {
        let (sn, cs) = angle.to_radians().sin_cos();
        let start = [radius * cs, radius * sn];
        let (sn, cs) = (angle + 10.).to_radians().sin_cos();
        let end = [start[0] + 100. * cs, start[1] + 100. * sn];
        let net = apply(
            &mut p,
            vec![LayoutEdit::AddRoad {
                road: Box::new(movara_scene::straight_street(
                    2 + i as i64,
                    start,
                    end,
                    true,
                )?),
                index: None,
            }],
        )?;
        assert_eq!(net.entry_lanes.len(), i + 1);
        let ring = &p.layout().roads[0];
        for speed in &ring.lane_sections[0].right[0].speeds {
            if speed.s_offset == 0. {
                continue;
            }
            let q = ring.eval_reference_line(speed.s_offset)?.position;
            let s = q.y.atan2(q.x).rem_euclid(std::f64::consts::TAU) * radius;
            assert!(
                [0., 22., 60., ring.length]
                    .iter()
                    .any(|&v| (v - s).abs() < 1e-6)
            );
        }
    }
    Ok(())
}

#[test]
fn circular_lane_count_is_independent_of_branch_count_and_width() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Wide circle".into());
    let create = |lanes| LayoutEdit::CreateCircle {
        center: [0., 0.],
        radius: 52.,
        width: 3.8,
        lanes,
    };
    for n in [0, usize::MAX] {
        assert!(apply(&mut p, vec![create(n)]).is_err());
    }
    let net = apply(&mut p, vec![create(8)])?;
    assert_eq!(net.driving_lanes.len(), 8);
    for (id, sign) in [(2, 1.), (3, -1.)] {
        let road = movara_scene::straight_street(id, [0., sign * 220.], [0., sign * 52.], true)?;
        apply(
            &mut p,
            vec![LayoutEdit::AddRoad {
                road: Box::new(road),
                index: None,
            }],
        )?;
    }
    let resize = |forward| LayoutEdit::StreetLanes {
        id: "1".into(),
        forward,
        reverse: 0,
    };
    let original = p.layout().clone();
    for n in [5, 10, 1] {
        let net = apply(&mut p, vec![resize(n)])?;
        let lanes = &p.layout().roads[0].lane_sections[0].right;
        assert_eq!(lanes.len(), n + 1);
        assert_eq!(lanes[n].lane_type, "sidewalk");
        assert!(lanes[..n].iter().all(|l| l.widths[0].a == 3.8));
        assert_eq!(net.entry_lanes.len(), 2);
        assert_eq!(net.exit_lanes.len(), 2);
        assert!(
            net.driving_lanes
                .iter()
                .all(|l| !l.successors.is_empty() || net.exit_lanes.contains(&l.index))
        );
        let copy = RoadProject::from_xodr("Wide", p.export_xodr()?.xml)?;
        assert_eq!(
            copy.compile()?.unwrap().driving_lanes.len(),
            net.driving_lanes.len()
        );
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.layout(), &original);
    }
    Ok(())
}

#[test]
fn changing_circle_radius_preserves_individual_lane_widths() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Mixed widths".into());
    apply(
        &mut p,
        vec![
            LayoutEdit::CreateCircle {
                center: [0., 0.],
                radius: 40.,
                width: 3.4,
                lanes: 4,
            },
            LayoutEdit::LaneWidths {
                road: "1".into(),
                lane: -4,
                points: vec![[0., 4.1]],
            },
        ],
    )?;
    let old = p.layout().clone();
    apply(
        &mut p,
        vec![
            LayoutEdit::ResizeRoundabout {
                id: "1".into(),
                radius: 55.,
                width: None,
            },
            LayoutEdit::StreetLanes {
                id: "1".into(),
                forward: 5,
                reverse: 0,
            },
        ],
    )?;
    let lanes = &p.layout().roads[0].lane_sections[0].right;
    assert_eq!(
        lanes[..5].iter().map(|l| l.widths[0].a).collect::<Vec<_>>(),
        [3.4, 3.4, 3.4, 4.1, 4.1]
    );
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &old);
    Ok(())
}
