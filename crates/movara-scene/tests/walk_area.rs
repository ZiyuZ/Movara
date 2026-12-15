use movara_core::{OpenWorldTraffic, TrafficFlowConfig, Vec2, Vec3, WalkExit};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};
use serde_json::json;

fn promenade(crossing: bool) -> OpenWorldTraffic {
    let mut p = RoadProject::blank("Promenade".into());
    let edits = p
        .draw_connection([0., 0.], None, [90., 0.], false, [1, 1], None)
        .unwrap();
    p.transact(p.base(), ProjectAction::Apply(edits)).unwrap();
    let mut edits: Vec<_> = [-2, 2]
        .map(|lane| LayoutEdit::LaneWidths {
            road: "1".into(),
            lane,
            points: vec![[0., 6.]],
        })
        .into();
    if crossing {
        edits.push(
            serde_json::from_value(
                json!({"kind":"street_crosswalks","id":"1","crossings":[[45,3]],"auto_width":null}),
            )
            .unwrap(),
        );
    }
    let net = p
        .transact(p.base(), ProjectAction::Apply(edits))
        .unwrap()
        .unwrap();
    OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(1),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap()
}

fn walk(sim: &mut OpenWorldTraffic) -> Vec<Vec3> {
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
    let (id, sidewalk, station, start) = (p.id, p.sidewalk_index, p.s_along_path, p.pose.position);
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
    let edits = p
        .draw_connection([0., 0.], None, [90., 0.], false, [1, 1], None)
        .unwrap();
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
    let mut sim = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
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

fn pair(width: f64) -> (OpenWorldTraffic, usize, usize) {
    let mut project = RoadProject::blank("Encounter".into());
    let edits = project
        .draw_connection([0., 0.], None, [60., 0.], false, [1, 1], None)
        .unwrap();
    project
        .transact(project.base(), ProjectAction::Apply(edits))
        .unwrap();
    let edits = [-2, 2].map(|lane| LayoutEdit::LaneWidths {
        road: "1".into(),
        lane,
        points: vec![[0., width]],
    });
    let net = project
        .transact(project.base(), ProjectAction::Apply(edits.into()))
        .unwrap()
        .unwrap();
    let mut sim = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(3),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let i = 2;
    let j = (0..i)
        .find(|&j| sim.pedestrians()[j].sidewalk_index == sim.pedestrians()[i].sidewalk_index)
        .unwrap();
    let (i, j) = if sim.pedestrians()[i].pose.position.x < sim.pedestrians()[j].pose.position.x {
        (i, j)
    } else {
        (j, i)
    };
    let pair = [i, j];
    let z = sim.pedestrians()[i].pose.position.y.signum() * (3.5 + width / 2.);
    for (n, idx) in pair.into_iter().enumerate() {
        let p = &sim.pedestrians()[idx];
        sim.set_pedestrian_point(p.id, p.sidewalk_index, Vec2::new([5., 25.][n], z))
            .unwrap();
    }
    for _ in 0..3000 {
        if pair.iter().all(|&idx| sim.pedestrians()[idx].has_arrived()) {
            return (sim, i, j);
        }
        sim.step(0.02).unwrap();
    }
    panic!("did not reach meeting positions")
}

#[test]
fn point_walkers_pass_when_wide_and_wait_when_narrow() {
    for (width, stationary) in [(4., false), (4., true), (1., false)] {
        let (mut sim, i, j) = pair(width);
        let a = sim.pedestrians()[i].clone();
        let b = sim.pedestrians()[j].clone();
        sim.set_pedestrian_point(a.id, a.sidewalk_index, Vec2::new(28., a.pose.position.y))
            .unwrap();
        if !stationary {
            sim.set_pedestrian_point(b.id, b.sidewalk_index, a.pose.position.xy())
                .unwrap();
        }
        let mut deviation = 0.0_f64;
        for _ in 0..1500 {
            sim.step(0.02).unwrap();
            let u = sim.pedestrians()[i].pose.position;
            let v = sim.pedestrians()[j].pose.position;
            assert!((u.x - v.x).hypot(u.y - v.y) >= 0.7);
            deviation = deviation.max((u.y - a.pose.position.y).abs());
            assert!(deviation <= width / 2. - 0.35 + 1e-6);
        }
        let passed = width > 2.;
        assert_eq!(
            sim.pedestrians()[i].has_arrived(),
            passed,
            "width={width} stationary={stationary}"
        );
        assert_eq!(sim.pedestrians()[j].has_arrived(), passed);
        if passed {
            assert!(deviation > 0.3);
        }
    }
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
            assert!(trail.iter().all(|q| (q.x - 15.).hypot(q.y - y) > 1.0));
        } else {
            assert!(trail.iter().all(|q| q.y == y));
        }
        assert_eq!(trail.last().unwrap().xy(), Vec2::new(20., y));
    }
}
