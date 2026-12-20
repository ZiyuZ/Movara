mod walk_area {
    use movara_core::{Vec2, Vec3, WalkExit, World, WorldConfig};
    use movara_scene::{LayoutEdit, ProjectAction, RoadProject};
    use serde_json::json;

    fn promenade(crossing: bool) -> World {
        walkway(if crossing { &[45] } else { &[] })
    }

    fn walkway(crossings: &[i32]) -> World {
        let mut p = RoadProject::blank("Promenade".into());
        let edits = vec![LayoutEdit::DrawRoad {
            start: [0., 0.],
            through: None,
            end: [90., 0.],
            crossing: false,
            counts: [1, 1],
            target: None,
        }];
        p.transact(p.base(), ProjectAction::Apply(edits)).unwrap();
        let mut edits: Vec<_> = [-2, 2]
            .map(|lane| LayoutEdit::LaneWidths {
                road: "1".into(),
                lane,
                points: vec![[0., 6.]],
            })
            .into();
        if !crossings.is_empty() {
            let markings = crossings.iter().map(|x| [*x, 3]).collect::<Vec<_>>();
            edits.push(
            serde_json::from_value(
                json!({"kind":"road_crosswalks","id":"1","crossings":markings,"auto_width":null}),
            )
            .unwrap(),
        );
        }
        let net = p
            .transact(p.base(), ProjectAction::Apply(edits))
            .unwrap()
            .unwrap();
        World::new(
            net,
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap()
    }

    fn walk(sim: &mut World) -> Vec<Vec3> {
        let mut points = vec![sim.pedestrians()[0].pose.position];
        for _ in 0..4000 {
            sim.step(0.02).unwrap();
            let p = &sim.pedestrians()[0];
            let q = p.pose.position;
            let prev = points.last().unwrap();
            assert!((prev.x - q.x).hypot(prev.y - q.y) < 0.065);
            points.push(q);
            if p.has_arrived() {
                return points;
            }
        }
        panic!("stalled {:?}", sim.pedestrians()[0])
    }

    #[test]
    fn same_station_traverse_then_diagonal_and_replay() {
        let mut sim = promenade(false);
        let p = &sim.pedestrians()[0];
        let (id, sidewalk, station, start) =
            (p.id, p.sidewalk_index, p.s_along_path, p.pose.position);
        let sign = start.y.signum();
        let goal = Vec2::new(start.x, sign * 8.5);
        let (route, line) = sim.set_pedestrian_point(id, sidewalk, goal).unwrap();
        assert!((route.distance_m - (start.y - goal.y).abs()).abs() < 1e-8);
        assert_eq!(line[0], start);
        assert_eq!(line.last().unwrap().xy(), goal);
        let before = sim.clone();
        for y in [3.4, 3.7, 9.2, 9.6, f64::NAN] {
            assert!(
                sim.set_pedestrian_point(id, sidewalk, Vec2::new(start.x, sign * y))
                    .is_err()
            );
            assert_eq!(before.pedestrians(), sim.pedestrians());
        }
        let points = walk(&mut sim);
        assert_eq!(points, walk(&mut before.clone()));
        assert!(points.iter().all(|q| q.x == start.x));
        assert_eq!(points.last().unwrap().xy(), goal);
        assert!((sim.pedestrians()[0].s_along_path - station).abs() < 1e-8);
        let target = Vec2::new(
            if start.x > 45. {
                start.x - 9.
            } else {
                start.x + 9.
            },
            sign * 4.2,
        );
        sim.set_pedestrian_point(id, sidewalk, target).unwrap();
        let diagonal = walk(&mut sim);
        for p in &diagonal {
            let t = (p.x - goal.x) / (target.x - goal.x);
            assert!((p.y - (goal.y + (target.y - goal.y) * t)).abs() < 1e-7);
        }
        assert_eq!(diagonal.last().unwrap().xy(), target);
    }

    #[test]
    fn exact_target_after_a_marked_crossing() {
        let mut sim = promenade(true);
        let p = &sim.pedestrians()[0];
        let end = Vec2::new(54., -8. * p.pose.position.y.signum());
        let (route, line) = sim
            .set_pedestrian_point(p.id, 1 - p.sidewalk_index, end)
            .unwrap();
        assert!(
            route
                .legs
                .iter()
                .any(|l| matches!(l.exit, WalkExit::Crosswalk(_)))
        );
        assert_eq!(line.last().unwrap().xy(), end);
        let points = walk(&mut sim);
        assert!(
            points
                .iter()
                .any(|p| p.y.abs() < 0.5 && (p.x - 45.).abs() < 1.5)
        );
        assert_eq!(points.last().unwrap().xy(), end);
    }

    #[test]
    fn narrow_section_prevents_cutting_across_the_outer_curb() {
        let mut p = RoadProject::blank("Two bays".into());
        let edits = vec![LayoutEdit::DrawRoad {
            start: [0., 0.],
            through: None,
            end: [90., 0.],
            crossing: false,
            counts: [1, 1],
            target: None,
        }];
        p.transact(p.base(), ProjectAction::Apply(edits)).unwrap();
        let profile = vec![[0., 6.], [20., 6.], [31., 2.], [59., 2.], [70., 6.]];
        let edits = [-2, 2].map(|lane| LayoutEdit::LaneWidths {
            road: "1".into(),
            lane,
            points: profile.clone(),
        });
        let net = p
            .transact(p.base(), ProjectAction::Apply(edits.into()))
            .unwrap()
            .unwrap();
        let mut sim = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let p = &sim.pedestrians()[0];
        let (id, i, sign) = (p.id, p.sidewalk_index, p.pose.position.y.signum());
        sim.set_pedestrian_point(id, i, Vec2::new(12., 8. * sign))
            .unwrap();
        walk(&mut sim);
        let end = Vec2::new(76., 8. * sign);
        let (_, line) = sim.set_pedestrian_point(id, i, end).unwrap();
        assert!(line.len() > 2);
        let trajectory = walk(&mut sim);
        for q in &trajectory {
            if (32.0..58.).contains(&q.x) {
                assert!((3.85..=5.15).contains(&q.y.abs()));
            }
        }
        assert_eq!(trajectory.last().unwrap().xy(), end);
    }

    #[test]
    fn bypass_a_rotated_obstacle_and_ignore_the_level_above() {
        use movara_core::HazardKind;
        let mut sim = promenade(false);
        let p = &sim.pedestrians()[0];
        let (id, path, y) = (p.id, p.sidewalk_index, p.pose.position.y.signum() * 6.5);
        sim.set_pedestrian_point(id, path, Vec2::new(10., y))
            .unwrap();
        walk(&mut sim);
        let mut bridge = sim.clone();
        for (world, z) in [(&mut sim, 0.), (&mut bridge, 5.)] {
            world
                .spawn_road_hazard(HazardKind::Debris, Vec3::new(15., y, z), 0.7)
                .unwrap();
            world
                .set_pedestrian_point(id, path, Vec2::new(20., y))
                .unwrap();
            if z == 0. {
                assert!(
                    world
                        .set_pedestrian_point(id, path, Vec2::new(15., y))
                        .is_err()
                );
            }
            assert_eq!(
                world.pedestrians()[0].destination_point(),
                Some(Vec3::new(20., y, 0.))
            );
            let trail = walk(world);
            if z == 0. {
                let (sin, cos) = 0.7_f64.sin_cos();
                for q in &trail {
                    let (x, y) = (q.x - 15., q.y - y);
                    let a = ((x * cos + y * sin).abs() - 0.55).max(0.);
                    let b = ((y * cos - x * sin).abs() - 0.425).max(0.);
                    assert!(a.hypot(b) >= 0.35);
                }
            } else {
                assert!(trail.iter().all(|q| q.y == y));
            }
            assert_eq!(trail.last().unwrap().xy(), Vec2::new(20., y));
        }
    }

    #[test]
    fn reroute_between_staggered_barriers_and_resume_after_a_closure() {
        use movara_core::HazardKind;
        let mut sim = promenade(false);
        let p = &sim.pedestrians()[0];
        let (id, path, sign) = (p.id, p.sidewalk_index, p.pose.position.y.signum());
        sim.set_pedestrian_point(id, path, Vec2::new(10., sign * 6.5))
            .unwrap();
        walk(&mut sim);
        let goal = Vec2::new(29., sign * 6.5);
        sim.set_pedestrian_point(id, path, goal).unwrap();
        let mut closed = sim.clone();
        let barrier = |world: &mut World, x, ys: &[f64]| {
            for &y in ys {
                world
                    .spawn_road_hazard(
                        HazardKind::FallenCargo,
                        Vec3::new(x, sign * y, 0.),
                        std::f64::consts::FRAC_PI_2,
                    )
                    .unwrap();
            }
        };
        barrier(&mut sim, 16., &[4.5, 6.2, 7.2]);
        barrier(&mut sim, 22., &[5.8, 7.4, 8.6]);
        let mut before = sim.clone();
        before.set_pedestrian_point(id, path, goal).unwrap();
        for world in [&mut sim, &mut before] {
            let trail = walk(world);
            for q in &trail {
                let y = q.y * sign;
                assert!((3.85..=9.15).contains(&y));
                if (q.x - 16.).abs() < 0.65 {
                    assert!(y >= 8.45)
                }
                if (q.x - 22.).abs() < 0.65 {
                    assert!(y <= 4.55)
                }
            }
            assert_eq!(trail.last().unwrap().xy(), goal);
        }
        barrier(&mut closed, 16., &[4.5, 6.2, 7.9, 8.8]);
        assert!(closed.set_pedestrian_point(id, path, goal).is_err());
        for _ in 0..500 {
            closed.step(0.02).unwrap();
        }
        assert!(closed.pedestrians()[0].pose.position.x < 15.);
        closed.clear_road_hazards();
        assert_eq!(walk(&mut closed).last().unwrap().xy(), goal);
    }

    #[test]
    fn a_closed_sidewalk_uses_two_other_crossings_and_returns_to_the_destination_side() {
        let mut sim = walkway(&[25, 65]);
        let walker = &sim.pedestrians()[0];
        let (id, path, side) = (
            walker.id,
            walker.sidewalk_index,
            walker.pose.position.y.signum(),
        );
        sim.set_pedestrian_point(id, path, Vec2::new(12., side * 6.5))
            .unwrap();
        walk(&mut sim);
        let goal = Vec2::new(76., side * 6.5);
        let (direct, _) = sim.set_pedestrian_point(id, path, goal).unwrap();
        assert_eq!(direct.legs.len(), 1);
        for _ in 0..50 {
            sim.step(0.02).unwrap();
        }
        for y in [4.5, 6.2, 7.9, 8.8] {
            sim.spawn_road_hazard(
                movara_core::HazardKind::FallenCargo,
                Vec3::new(45., side * y, 0.),
                std::f64::consts::FRAC_PI_2,
            )
            .unwrap();
        }
        let (plan, line) = sim.clone().set_pedestrian_point(id, path, goal).unwrap();
        assert_eq!(
            plan.legs
                .iter()
                .filter(|l| matches!(l.exit, WalkExit::Crosswalk(_)))
                .count(),
            2
        );
        assert!(line.iter().any(|p| p.y * side < -3.5));
        let actual = walk(&mut sim);
        for x in [25., 65.] {
            assert!(
                actual
                    .iter()
                    .any(|p| p.y.abs() < 0.2 && (p.x - x).abs() < 1.5)
            );
        }
        assert_eq!(actual.last().unwrap().xy(), goal);
    }
}

mod cross_paths {
    use movara_core::{CoreError, SidewalkPosition, WalkExit, World, WorldConfig};
    use movara_scene::RoadProject;
    const WALK: &str = include_str!("fixtures/walking.xodr");

    #[test]
    fn virtual_crossing_connects_two_walks_but_does_not_split_the_main_carriageway()
    -> Result<(), CoreError> {
        let p = RoadProject::from_xodr("Crossing", WALK.into())?;
        let restored = RoadProject::from_xodr("Returned", p.export_xodr()?.xml)?;
        for project in [p, restored] {
            let net = project.compile()?.unwrap();
            assert_eq!(net.driving_lanes.len(), 2);
            assert_eq!(net.view.crosswalks.len(), 1);
            assert_eq!(net.view.sidewalks.len(), 2);
            let walk = &net.view.crosswalks[0];
            assert_eq!(walk.width, 3.);
            assert!((walk.length - 9.).abs() < 1e-8);
            let [a, b] = walk.landings.unwrap();
            let world = World::new_with_clear_junctions(
                net,
                WorldConfig {
                    target_vehicle_count: 0,
                    target_pedestrian_count: Some(0),
                    ..Default::default()
                },
                17,
            )?;
            for (from, to) in [(a, b), (b, a)] {
                let pos = |sidewalk| SidewalkPosition { sidewalk, s: 20. };
                let path = world.pedestrian_route(pos(from), pos(to))?;
                assert_eq!(
                    path.legs
                        .iter()
                        .filter(|l| l.exit == WalkExit::Crosswalk(0))
                        .count(),
                    1
                );
            }
        }
        Ok(())
    }

    fn quarter_circle() -> String {
        let radius = 4.5_f64 * 2f64.sqrt() - 1.5;
        let length = radius * std::f64::consts::FRAC_PI_2;
        let start = radius / 2f64.sqrt();
        WALK.replace(
            r#"id="walk" length="9""#,
            &format!(r#"id="walk" length="{length}""#),
        )
        .replace(
            r#"x="58.5" y="-4.5" hdg="1.5707963267948966" length="9"><line/>"#,
            &format!(
                r#"x="{}" y="{}" hdg="{}" length="{length}"><arc curvature="{}"/>"#,
                55.5 + start,
                -start,
                std::f64::consts::FRAC_PI_4,
                1. / radius
            ),
        )
    }

    #[test]
    fn curved_crossing_routes_and_moves_on_the_strip_in_both_directions() -> Result<(), CoreError> {
        use movara_core::PedestrianBehaviorState;
        let radius = 4.5 * 2f64.sqrt();
        let project = RoadProject::from_xodr("Quarter circle", quarter_circle())?;
        let original = project.compile()?.unwrap();
        let restored = RoadProject::from_xodr("Reopened", project.export_xodr()?.xml)?
            .compile()?
            .unwrap();
        assert_eq!(
            restored.view.crosswalks[0].centerline,
            original.view.crosswalks[0].centerline
        );
        let walk = &restored.view.crosswalks[0];
        assert!(walk.centerline.len() > 20);
        assert!((walk.length - radius * std::f64::consts::FRAC_PI_2).abs() < 0.01);
        assert!((walk.center.x - 55.5 - radius).abs() < 0.01);
        assert!((walk.center.y).abs() < 0.01);
        assert!((walk.heading - std::f64::consts::FRAC_PI_2).abs() < 0.01);
        let [a, b] = walk.landings.unwrap();
        let mut world = World::new_with_clear_junctions(
            restored,
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )?;
        let pos = |sidewalk| SidewalkPosition { sidewalk, s: 60. };
        for (from, to, d) in [(a, b, 1.), (b, a, -1.)] {
            let (route, preview) = world.pedestrian_route_preview(pos(from), pos(to))?;
            assert_eq!(route.legs[0].exit, WalkExit::Crosswalk(0));
            assert!(
                (route.distance_m - (radius + d * 0.46) * std::f64::consts::FRAC_PI_2).abs() < 0.03,
                "{}",
                route.distance_m
            );
            let peak = preview
                .iter()
                .map(|p| p.x)
                .fold(f64::NEG_INFINITY, f64::max);
            assert!((peak - 55.5 - radius - d * 0.46).abs() < 0.01);
        }
        let id = world.pedestrians()[0].id;
        for _ in 0..2 {
            let forward = world.pedestrians()[0].sidewalk_index == a;
            let dest = SidewalkPosition {
                sidewalk: if forward { b } else { a },
                s: 50.,
            };
            world.set_pedestrian_destination(id, Some(dest))?;
            let mut seen = 0;
            for _ in 0..3500 {
                world.step(0.02)?;
                let p = &world.pedestrians()[0];
                let q = p.pose.position;
                if matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }) && q.y.abs() < 2.
                {
                    let expected = radius + if forward { 0.46 } else { -0.46 };
                    assert!(((q.x - 55.5).hypot(q.y) - expected).abs() < 0.02, "{q:?}");
                    seen += 1;
                }
                if p.has_arrived() {
                    break;
                }
            }
            assert!(seen > 20 && world.pedestrians()[0].has_arrived());
        }
        Ok(())
    }
}
