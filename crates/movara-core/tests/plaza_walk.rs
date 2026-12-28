//! Plaza guides meeting a zebra crossing halfway along a public kerb.
use movara_core::{
    LaneKey, PedestrianBehaviorState, RoadNetwork, Vec3, World, WorldConfig, parse_xodr,
    simulation::population::{Location, PlannedWalk, Population, WalkSchedule},
};

fn trip(from: usize, to: usize) -> Result<World, movara_core::CoreError> {
    plaza(from, to, None, 0, None)
}

fn plaza(
    from: usize,
    to: usize,
    schedule: Option<WalkSchedule>,
    background: usize,
    side: Option<f64>,
) -> Result<World, movara_core::CoreError> {
    let mut xml = include_str!("data/plaza_crossing.xodr").to_string();
    if side.is_some() {
        xml = xml
            .replace("a=\"2\"", "a=\"1.25\"")
            .replace("width=\"3\"", "width=\"2.7\"");
    }
    let source = parse_xodr(&xml)?;
    let edge = if side.is_some() { 4.125 } else { 4.5 };
    let mut net = RoadNetwork::from_xodr(&source, 2.)?;
    net.view.plaza_walks = vec![
        vec![Vec3::new(40., -24., 0.), Vec3::new(40., -edge, 0.)],
        vec![Vec3::new(40., edge, 0.), Vec3::new(40., 24., 0.)],
        vec![Vec3::new(40., 4.5, 4.), Vec3::new(40., 24., 4.)],
        vec![Vec3::new(40., 5.1, 0.), Vec3::new(40., 24., 0.)],
    ];
    let point = |i| Location {
        key: LaneKey {
            road_id: "plaza".into(),
            section_index: i,
            lane_id: 0,
            opposite: false,
        },
        x: 40.,
        y: if i == 0 { -18. } else { 18. },
    };
    let mut population = Population {
        walkers: vec![PlannedWalk {
            name: "boarding".into(),
            start: point(from),
            destination: Some(point(to)),
            bus_service: None,
            pickup: None,
            dropoff: None,
            backpack: None,
            speed_mps: Some(1.35),
            pace: Default::default(),
            schedule,
        }],
        ..Default::default()
    };
    if let Some(s) = side {
        let curb = |y: f64| Location {
            key: LaneKey {
                road_id: "1".into(),
                section_index: 0,
                lane_id: if y < 0. { -2 } else { 2 },
                opposite: false,
            },
            x: 40. + s,
            y,
        };
        population.walkers.push(PlannedWalk {
            name: "sidewalk".into(),
            start: curb(-edge),
            destination: Some(curb(edge)),
            bus_service: None,
            pickup: None,
            dropoff: None,
            backpack: None,
            speed_mps: Some(1.35),
            pace: Default::default(),
            schedule: None,
        });
    }
    World::new_with_population(
        net,
        WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            plaza_pedestrians: background,
            ..Default::default()
        },
        21,
        vec![],
        &population,
        (vec![], 20),
    )
}

#[test]
fn plaza_and_sidewalk_share_the_same_crossing_queue() {
    // Vary the relative arrival at the narrow curb from both directions.
    for start in [13.12, 13.875, 14.0, 14.5]
        .into_iter()
        .flat_map(|d| [-d, d])
    {
        let mut world = plaza(0, 1, None, 0, Some(start)).unwrap();
        for _ in 0..900 {
            world.step(0.05).unwrap();
            let [a, b] = world.pedestrians() else {
                panic!("expected two walkers")
            };
            let (p, q) = (a.pose.position, b.pose.position);
            assert!((p.x - q.x).hypot(p.y - q.y) >= 0.69999);
        }
        assert!(
            world.pedestrians().iter().all(|p| p.has_arrived()),
            "{start} {:?}",
            world
                .pedestrians()
                .iter()
                .map(|p| p.pose.position)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn plaza_loops_keep_a_scheduled_landing_clear() {
    let world = plaza(
        0,
        1,
        Some(WalkSchedule {
            start_s: 12,
            rate: 90.try_into().unwrap(),
            count: None,
        }),
        8,
        None,
    )
    .unwrap();
    let base = world.network().view.sidewalks.len();
    assert_eq!(world.pedestrians().len(), 8);
    for walker in world.pedestrians() {
        assert!((base + 2..base + 4).contains(&walker.sidewalk_index));
    }
}

#[test]
fn a_narrow_platform_is_reachable_across_the_cycle_track_in_both_directions() {
    let xml = include_str!("data/plaza_crossing.xodr")
        .replace(
            r#"<lane id="1" type="driving">"#,
            r#"<lane id="1" type="border">
                <width sOffset="0" a="2.75" b="0" c="0" d="0"/>
            </lane><lane id="2" type="biking">"#,
        )
        .replace(r#"id="2" type="sidewalk""#, r#"id="3" type="sidewalk""#);
    let mut net = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 1.).unwrap();
    let zebra = &mut net.view.crosswalks[0];
    zebra.owner = Some(movara_core::road_layout::CrossingOwner::Refuge);
    zebra.length = 3.5;
    zebra.center.y = 4.5;
    net.view.plaza_walks = vec![
        vec![
            Vec3::new(40., 2.4, 0.),
            Vec3::new(40., 0.84, 0.),
            Vec3::new(44.6, 0.84, 0.),
        ],
        vec![Vec3::new(40., 7.25, 0.), Vec3::new(40., 15., 0.)],
    ];
    let point = |i| Location {
        key: LaneKey {
            road_id: "plaza".into(),
            section_index: i,
            lane_id: 0,
            opposite: false,
        },
        x: if i == 0 { 44.6 } else { 40. },
        y: if i == 0 { 0.84 } else { 14. },
    };
    for (a, b) in [(1, 0), (0, 1)] {
        for dt in [0.02, 0.05, 0.1] {
            let population = Population {
                walkers: vec![PlannedWalk {
                    name: "transfer".into(),
                    start: point(a),
                    destination: Some(point(b)),
                    bus_service: None,
                    pickup: None,
                    dropoff: None,
                    backpack: None,
                    speed_mps: Some(1.35),
                    pace: Default::default(),
                    schedule: None,
                }],
                ..Default::default()
            };
            let config = WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            };
            let mut world = World::new_with_population(
                net.clone(),
                config,
                51,
                vec![],
                &population,
                (vec![], 20),
            )
            .unwrap();
            let mut last = world.pedestrians()[0].pose.position;
            let mut crossed = false;
            for _ in 0..(24. / dt) as usize {
                world.step(dt).unwrap();
                let p = &world.pedestrians()[0];
                let pos = p.pose.position;
                if pos.y > 2.75 && pos.y < 6.25 {
                    assert!(
                        matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }),
                        "{a} {dt} {pos:?} {:?}",
                        p.behavior
                    );
                    crossed = true;
                }
                if pos.y < 2.75 {
                    assert!(
                        (pos.x - 40.).abs().min((pos.y - 0.84).abs()) <= 0.17,
                        "{pos:?}"
                    );
                }
                assert!(
                    (pos.x - last.x).hypot(pos.y - last.y) <= dt * 2.,
                    "{last:?} -> {pos:?}"
                );
                last = pos;
                if p.has_arrived() {
                    break;
                }
            }
            assert!(
                crossed && world.pedestrians()[0].has_arrived(),
                "{a} {dt} {last:?}"
            );
        }
    }
}

#[test]
fn a_passenger_crosses_both_ways_without_walking_to_the_end_of_the_block() {
    for (start, end) in [(0, 1), (1, 0)] {
        let mut world = trip(start, end).unwrap();
        let mut crossed = false;
        let mut at_landing = false;
        let mut last = world.pedestrians()[0].pose.position;
        for _ in 0..900 {
            world.step(0.05).unwrap();
            let p = &world.pedestrians()[0];
            let next = p.pose.position;
            let on_zebra = matches!(p.behavior, PedestrianBehaviorState::Crossing { .. });
            if at_landing && !on_zebra {
                // An arriving passenger need not turn to walk back to
                // the exact centre of the zebra in the opposite queue.
                assert_eq!(p.sidewalk_index, world.network().view.sidewalks.len() + end);
            }
            at_landing = on_zebra;
            assert!((next.x - 40.).abs() < 1.05);
            assert!(
                (last.x - next.x).hypot(last.y - next.y) < 0.8,
                "{last:?}->{next:?}"
            );
            last = next;
            if next.y.abs() < 3.5 {
                assert!(matches!(
                    p.behavior,
                    PedestrianBehaviorState::Crossing { .. }
                ));
                crossed = true;
            }
        }
        assert!(crossed && world.pedestrians()[0].has_arrived());
        assert!((last.y - if end == 1 { 18. } else { -18. }).abs() < 0.1);
    }
}

#[test]
fn near_misses_and_elevated_decks_do_not_create_shortcuts() {
    for end in [2, 3, 4] {
        assert!(trip(0, end).is_err());
    }
}

#[test]
fn simultaneous_arrivals_can_pass_where_plaza_guides_cross() {
    let source = parse_xodr(include_str!("data/plaza_crossing.xodr")).unwrap();
    let mut net = RoadNetwork::from_xodr(&source, 2.).unwrap();
    net.view.plaza_walks = vec![
        vec![Vec3::new(30., -24., 0.), Vec3::new(50., -24., 0.)],
        vec![Vec3::new(40., -34., 0.), Vec3::new(40., -14., 0.)],
    ];
    let walk = |guide, (x, y), (u, v)| {
        let location = |x, y| Location {
            key: LaneKey {
                road_id: "plaza".into(),
                section_index: guide,
                lane_id: 0,
                opposite: false,
            },
            x,
            y,
        };
        PlannedWalk {
            name: format!("Passenger {guide}"),
            start: location(x, y),
            destination: Some(location(u, v)),
            bus_service: None,
            pickup: None,
            dropoff: None,
            backpack: None,
            speed_mps: Some(1.35),
            pace: Default::default(),
            schedule: None,
        }
    };
    for dt in [0.025, 0.05, 0.1] {
        for offset in [-0.4, 0., 0.4] {
            let population = Population {
                walkers: vec![
                    walk(0, (32., -24.), (48., -24.)),
                    walk(1, (40., -32.86 + offset), (40., -16.)),
                ],
                ..Default::default()
            };
            let mut world = World::new_with_population(
                net.clone(),
                WorldConfig {
                    target_vehicle_count: 0,
                    target_pedestrian_count: Some(0),
                    ..Default::default()
                },
                23,
                vec![],
                &population,
                (vec![], 20),
            )
            .unwrap();
            for _ in 0..(20. / dt) as u32 {
                world.step(dt).unwrap();
                let [a, b] = world.pedestrians() else {
                    unreachable!()
                };
                let (p, q) = (a.pose.position, b.pose.position);
                assert!((p.x - q.x).hypot(p.y - q.y) >= 0.69999);
                assert!((p.y + 24.).abs() <= 1. && (q.x - 40.).abs() <= 1.);
            }
            assert!(
                world.pedestrians().iter().all(|p| p.has_arrived()),
                "dt={dt} offset={offset} {:?}",
                world
                    .pedestrians()
                    .iter()
                    .map(|p| p.pose.position)
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn unassigned_walkers_can_turn_around_at_a_shared_promenade_end() {
    let source = parse_xodr(include_str!("data/plaza_crossing.xodr")).unwrap();
    let mut net = RoadNetwork::from_xodr(&source, 2.).unwrap();
    net.view.plaza_walks = vec![
        vec![
            Vec3::new(30., -24., 0.),
            Vec3::new(42., -24., 0.),
            Vec3::new(48., -19., 0.),
        ],
        vec![Vec3::new(40., -34., 0.), Vec3::new(40., -19., 0.)],
        vec![
            Vec3::new(30., -30., 0.),
            Vec3::new(42., -24., 0.),
            Vec3::new(48., -19., 0.),
        ],
    ];
    let mut world = World::new(
        net,
        WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            plaza_pedestrians: 12,
            ..Default::default()
        },
        18,
    )
    .unwrap();
    let mut standing = [0; 12];
    let mut turns = [0; 12];
    for _ in 0..1800 {
        let old: Vec<_> = world
            .pedestrians()
            .iter()
            .map(|p| (p.pose, p.direction))
            .collect();
        world.step(0.05).unwrap();
        assert_eq!(world.pedestrians().len(), 12);
        for (i, p) in world.pedestrians().iter().enumerate() {
            let (prev, dir) = old[i];
            let a = p.pose.position;
            let d = (a.x - prev.position.x).hypot(a.y - prev.position.y);
            assert!(d < 0.08);
            let yaw = p.pose.yaw - prev.yaw;
            assert!(yaw.sin().atan2(yaw.cos()).abs() <= 0.161);
            standing[i] = if d < 1e-4 { standing[i] + 1 } else { 0 };
            assert!(standing[i] < 240, "Walker {} blocked at {a:?}", p.id);
            turns[i] += usize::from(dir != p.direction);
            for other in &world.pedestrians()[..i] {
                let b = other.pose.position;
                assert!((a.x - b.x).hypot(a.y - b.y) >= 0.69999);
            }
        }
    }
    assert!(turns.iter().all(|&n| n > 1), "{turns:?}");
}

#[test]
fn snapshot_reports_the_actual_stride_and_turn_on_both_landings() {
    let mut world = trip(0, 1).unwrap();
    let mut previous = world.entity_snapshots().remove(0);
    let mut turned = false;
    for _ in 0..850 {
        let dt = 0.05;
        world.step(dt).unwrap();
        let current = world.entity_snapshots().remove(0);
        assert!(
            (current.speed - previous.speed).abs() <= 3.5 * dt + 1e-6,
            "abrupt change in pace near {:?}: {} -> {}",
            current.pose.position,
            previous.speed,
            current.speed
        );
        let a = previous.pose.position;
        let b = current.pose.position;
        let velocity = current.linear_velocity;
        assert!((velocity.x * dt - (b.x - a.x)).abs() < 1e-9);
        assert!((velocity.y * dt - (b.y - a.y)).abs() < 1e-9);
        assert!((velocity.z * dt - (b.z - a.z)).abs() < 1e-9);
        assert!((current.speed - velocity.x.hypot(velocity.y).hypot(velocity.z)).abs() < 1e-9);
        let change = current.pose.yaw - previous.pose.yaw;
        let omega = current.angular_velocity.z;
        assert!((omega * dt - change.sin().atan2(change.cos())).abs() < 1e-9);
        assert!(
            (current.acceleration.x * dt - (velocity.x - previous.linear_velocity.x)).abs() < 1e-9
        );
        turned |= omega.abs() > 0.1;
        previous = current;
    }
    assert!(turned && world.pedestrians()[0].has_arrived());
    assert_eq!(previous.speed, 0.);
}

#[test]
fn faster_followers_leave_room_for_passengers_at_a_shared_gate() {
    let source = parse_xodr(include_str!("data/plaza_crossing.xodr")).unwrap();
    let mut net = RoadNetwork::from_xodr(&source, 2.).unwrap();
    net.view.plaza_walks = vec![vec![
        Vec3::new(30., -24., 0.),
        Vec3::new(44., -24., 0.),
        Vec3::new(48., -22., 0.),
    ]];
    let point = |x, y| Location {
        key: LaneKey {
            road_id: "plaza".into(),
            section_index: 0,
            lane_id: 0,
            opposite: false,
        },
        x,
        y,
    };
    let arrivals = |start_s, speed| PlannedWalk {
        name: format!("Group {start_s}"),
        start: point(30., -24.),
        destination: Some(point(48., -22.)),
        bus_service: None,
        pickup: None,
        dropoff: None,
        backpack: None,
        speed_mps: Some(speed),
        pace: Default::default(),
        schedule: Some(WalkSchedule {
            start_s,
            rate: 900.try_into().unwrap(),
            count: Some(10.try_into().unwrap()),
        }),
    };
    for fast in [1.29, 1.35, 1.41, 1.5] {
        let population = Population {
            walkers: vec![arrivals(0, 1.20), arrivals(2, fast)],
            ..Default::default()
        };
        let mut world = World::new_with_population(
            net.clone(),
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(0),
                ..Default::default()
            },
            23,
            vec![],
            &population,
            (vec![], 20),
        )
        .unwrap();
        let mut finished = 0;
        let mut previous: Vec<(u64, Vec3)> = Vec::new();
        for tick in 0..1200 {
            world.step(0.05).unwrap();
            world.admit_demand(tick).unwrap();
            // Scheduled arrivals leave the world in the same tick.
            for (id, p) in previous.drain(..) {
                if world.pedestrians().iter().all(|q| q.id != id) {
                    finished += 1;
                    assert!((p.x - 48.).hypot(p.y + 22.) < 0.5);
                }
            }
            for (i, a) in world.pedestrians().iter().enumerate() {
                let p = a.pose.position;
                previous.push((a.id, p));
                for b in &world.pedestrians()[..i] {
                    let q = b.pose.position;
                    assert!((p.x - q.x).hypot(p.y - q.y) >= 0.69999);
                }
            }
        }
        assert_eq!(finished, 20, "fast pace = {fast}");
        assert!(world.pedestrians().is_empty());
    }
}
