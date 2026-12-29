//! A plaza passenger can only be collected at the booked bay.
use movara_core::{
    ControlMode, EntityId, LaneKey, RoadNetwork, Vec3, VehicleDoor, VehicleModel, World,
    WorldConfig, parse_xodr,
    simulation::population::{
        CurbStop, Location, PlacedVehicle, PlannedWalk, Population, WalkSchedule,
    },
};

fn pickup(
    parked_x: f64,
    gate_y: f64,
    dwell: Option<f64>,
    repeat: bool,
) -> Result<World, movara_core::CoreError> {
    transfer(parked_x, gate_y, dwell, repeat, false)
}

fn transfer(
    parked_x: f64,
    gate_y: f64,
    dwell: Option<f64>,
    repeat: bool,
    dropoff: bool,
) -> Result<World, movara_core::CoreError> {
    transfer_with_walkers(parked_x, gate_y, dwell, repeat, dropoff, |_| {})
}

fn transfer_with_walkers(
    parked_x: f64,
    gate_y: f64,
    dwell: Option<f64>,
    repeat: bool,
    dropoff: bool,
    add: impl FnOnce(&mut Vec<PlannedWalk>),
) -> Result<World, movara_core::CoreError> {
    let source = parse_xodr(include_str!("data/plaza_crossing.xodr"))?;
    let mut net = RoadNetwork::from_xodr(&source, 1.)?;
    net.view.plaza_walks = vec![
        vec![Vec3::new(19., gate_y, 0.), Vec3::new(36., gate_y, 0.)],
        vec![Vec3::new(19., gate_y, 0.), Vec3::new(19., gate_y - 9., 0.)],
    ];
    let point = |x| Location {
        key: LaneKey {
            road_id: "plaza".into(),
            section_index: 0,
            lane_id: 0,
            opposite: false,
        },
        x,
        y: gate_y,
    };
    let bay = |x| Location {
        key: LaneKey {
            road_id: "1".into(),
            section_index: 0,
            lane_id: -1,
            opposite: false,
        },
        x,
        y: -1.75,
    };
    let mut plan = Population {
        walkers: vec![PlannedWalk {
            name: "Gate".into(),
            start: point(if dropoff { 25. } else { 22. }),
            destination: Some(if dropoff {
                let mut end = point(19.);
                end.key.section_index = 1;
                end.y -= 7.;
                end
            } else {
                point(25.)
            }),
            bus_service: None,
            pickup: (!dropoff).then(|| bay(26.)),
            dropoff: dropoff.then(|| bay(26.)),
            backpack: Some(movara_core::entity::Backpack::TravelPack),
            speed_mps: Some(1.35),
            pace: Default::default(),
            schedule: repeat.then(|| WalkSchedule {
                start_s: 0,
                rate: 3600.try_into().unwrap(),
                count: Some(2.try_into().unwrap()),
            }),
        }],
        vehicles: vec![PlacedVehicle {
            name: "Hire car".into(),
            start: bay(parked_x),
            model: Some(VehicleModel::D1),
            headsign: None,
            exit: None,
            stops: None,
            speed_mps: 0.,
            curb_stop: dwell.map(|seconds| CurbStop {
                seconds,
                loading: true,
            }),
        }],
        ..Default::default()
    };
    add(&mut plan.walkers);
    let mut world = World::new_with_population(
        net,
        WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        11,
        vec![],
        &plan,
        (vec![], 20),
    )?;
    if dwell.is_none() {
        world.set_ego_control_mode(EntityId(1), ControlMode::ExternalControl)?;
    }
    Ok(world)
}

fn advance(w: &mut World, dt: f64, seconds: f64) {
    for _ in 0..(seconds / dt).round() as usize {
        let before = w.pedestrians().first().map(|v| (v.id, v.pose.position));
        w.step(dt).unwrap();
        assert!(w.impacts().is_empty());
        if let (Some((id, p)), Some(q)) = (before, w.pedestrians().first())
            && id == q.id
        {
            let t = q.pose.position;
            assert!((t.x - p.x).hypot(t.y - p.y) < 1.5 * dt);
        }
    }
}

#[test]
fn a_passerby_goes_around_a_plaza_passenger_waiting_on_the_sidewalk() {
    for dt in [0.1, 0.05, 0.025] {
        let mut w = transfer_with_walkers(26., -5.5, None, false, false, |walkers| {
            let on_footway = |x| Location {
                key: LaneKey {
                    road_id: "1".into(),
                    section_index: 0,
                    lane_id: -2,
                    opposite: false,
                },
                x,
                y: -4.5,
            };
            walkers.push(PlannedWalk {
                name: "Through pedestrian".into(),
                start: on_footway(36.),
                destination: Some(on_footway(4.)),
                pickup: None,
                ..walkers[0].clone()
            });
        })
        .unwrap();
        let passenger = EntityId(w.pedestrians()[0].id);
        for _ in 0..(15.0_f64 / dt).round() as usize {
            w.step(dt).unwrap();
            let [a, b] = w.pedestrians() else {
                panic!("two walkers expected")
            };
            let (p, q) = (a.pose.position, b.pose.position);
            assert!((p.x - q.x).hypot(p.y - q.y) >= 0.7 - 1e-9);
            assert!((-5.15..=-3.85).contains(&q.y));
            assert!(w.impacts().is_empty());
        }
        assert!(w.pedestrians()[0].pickup().unwrap().waiting);
        assert!(w.pedestrians()[1].pose.position.x < 21.);
        w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
        advance(&mut w, dt, 6.);
        assert_eq!(w.entity_snapshots()[0].boarded, Some(passenger));
    }
}

#[test]
fn manual_pickup_checks_the_bay_door_and_aborted_boarding() {
    for dt in [0.05, 0.1, 0.025] {
        let mut w = pickup(26., -8.17, None, false).unwrap();
        assert_eq!(
            w.entity_snapshots().iter().find_map(|e| e.backpack),
            Some(movara_core::entity::Backpack::TravelPack),
        );
        let passenger = EntityId(w.pedestrians()[0].id);
        w.set_ego_door(VehicleDoor::FrontLeft, true).unwrap();
        advance(&mut w, dt, 9.);
        let gate = w.pedestrians()[0].pose.position;
        assert!(w.pedestrians()[0].pickup().unwrap().waiting);
        assert!(gate.y < -5.44);
        w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
        advance(&mut w, dt, 2.45);
        let p = &w.pedestrians()[0];
        assert_eq!(p.pickup().unwrap().boarding, Some(EntityId(1)));
        assert!(p.pose.position.y > gate.y + 0.2);
        w.set_ego_door(VehicleDoor::RearRight, false).unwrap();
        advance(&mut w, dt, 4.);
        assert!(w.pedestrians()[0].pickup().unwrap().waiting);
        assert!(w.entity_snapshots()[0].boarded.is_none());
        w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
        advance(&mut w, dt, 6.);
        assert!(w.pedestrians().is_empty());
        assert_eq!(w.entity_snapshots()[0].boarded, Some(passenger));
        w.set_ego_door(VehicleDoor::RearRight, false).unwrap();
        advance(&mut w, dt, 2.);
        assert!(w.entity_snapshots()[0].boarded.is_none());
    }
}

#[test]
fn adjacent_bay_and_wrong_side_are_ineligible() {
    assert!(pickup(26., 4.25, None, false).is_err());
    let mut w = pickup(32., -8.17, None, false).unwrap();
    w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
    advance(&mut w, 0.05, 18.);
    assert!(w.pedestrians()[0].pickup().unwrap().waiting);
    assert!(w.entity_snapshots()[0].boarded.is_none());
}

#[test]
fn a_scheduled_car_takes_one_booking_per_stop() {
    let mut w = pickup(26., -6.11, Some(32.), true).unwrap();
    let mut boarded = None;
    for t in 0..740 {
        w.admit_demand(t).unwrap();
        advance(&mut w, 0.05, 0.05);
        assert!(w.pedestrians().len() <= 1);
        if let Some(id) = w.entity_snapshots()[0].boarded {
            assert_eq!(id, *boarded.get_or_insert(id));
        }
    }
    assert!(boarded.is_some());
    assert_eq!(w.walking_counts().next().unwrap().1, 2);
    assert!(w.pedestrians()[0].pickup().unwrap().waiting);
    assert_ne!(boarded, Some(EntityId(w.pedestrians()[0].id)));
    assert!(w.vehicles()[0].pose.position.x > 26.);
}

#[test]
fn a_traveller_leaves_once_per_door_cycle_then_walks_from_the_gate() {
    for dt in [0.025, 0.05, 0.1] {
        let mut w = transfer(26., -8.17, None, true, true).unwrap();
        w.set_ego_door(VehicleDoor::FrontRight, true).unwrap();
        let run = |w: &mut World, start: u64, seconds: f64| {
            for i in 0..(seconds / dt).round() as u64 {
                w.admit_demand(start + (i as f64 * dt * 20.).round() as u64)
                    .unwrap();
                advance(w, dt, dt);
            }
        };
        run(&mut w, 0, 2.);
        assert!(w.pedestrians().is_empty());
        let bay = w.entity_snapshots()[0].dropoff_bay.unwrap();
        assert!((bay.position.x - 26.).abs() < 0.001);
        w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
        run(&mut w, 40, 1.5);
        // The D1 sliding door takes 1.65 seconds to open.
        assert!(w.pedestrians().is_empty());
        run(&mut w, 70, 0.2);
        let passenger = w.entity_snapshots()[0].alighted.unwrap();
        assert!(w.entity_snapshots()[1].curb_fraction.unwrap() < 0.1);
        let p = &w.pedestrians()[0];
        assert_eq!(passenger, EntityId(p.id));
        assert!((24.6..25.4).contains(&p.pose.position.x));
        assert!((-5.2..-3.).contains(&p.pose.position.y));
        let mut height = 0.;
        for i in 0..(2. / dt).round() as u64 {
            run(&mut w, 74 + (i as f64 * dt * 20.).round() as u64, dt);
            let fraction = w.entity_snapshots()[1].curb_fraction.unwrap();
            assert!(fraction >= height && fraction - height <= 1.3 * dt / 0.45);
            height = fraction;
        }
        assert_eq!(height, 1.);
        run(&mut w, 114, 6.3);
        let p = &w.pedestrians()[0];
        assert!(p.pose.position.x < 23.);
        // On the right-hand side of the westbound guide after the turn.
        assert!((0.25..0.52).contains(&(p.pose.position.y + 8.17)));
        assert_eq!(w.entity_snapshots()[1].curb_fraction, None);
        run(&mut w, 240, 4.);
        let p = &w.pedestrians()[0];
        assert!((p.pose.position.x - 19.).abs() < 0.6);
        assert!(p.pose.position.y < -9.);
        run(&mut w, 320, 8.);
        assert!(w.pedestrians().is_empty());
        assert_eq!(w.walking_counts().next().unwrap().1, 1);
        assert_eq!(w.entity_snapshots()[0].alighted, Some(passenger));
        w.set_ego_door(VehicleDoor::RearRight, false).unwrap();
        run(&mut w, 480, 2.);
        assert!(w.entity_snapshots()[0].alighted.is_none());
        w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
        run(&mut w, 520, 2.);
        assert_eq!(w.walking_counts().next().unwrap().1, 2);
        assert_ne!(EntityId(w.pedestrians()[0].id), passenger);
        assert!(w.entity_snapshots()[0].dropoff_bay.is_none());
    }
}

#[test]
fn dropoff_needs_a_scheduled_departure_at_the_right_bay() {
    assert!(transfer(26., -8.17, None, false, true).is_err());
    assert!(transfer(26., 4.25, None, true, true).is_err());
    let mut w = transfer(32., -8.17, Some(10.), true, true).unwrap();
    for t in 0..260 {
        w.admit_demand(t).unwrap();
        advance(&mut w, 0.05, 0.05);
        assert!(w.pedestrians().is_empty());
    }
}

fn bus_at_gate(
    model: VehicleModel,
    headsign: &str,
    front_x: f64,
) -> Result<World, movara_core::CoreError> {
    let source = parse_xodr(include_str!("data/plaza_crossing.xodr"))?;
    let mut net = RoadNetwork::from_xodr(&source, 1.)?;
    let guide = |x| Vec3::new(x, -8.17, 0.);
    net.view.plaza_walks = vec![vec![guide(30.), guide(37.)], vec![guide(17.), guide(26.)]];
    let point = |i, x| Location {
        key: LaneKey {
            road_id: "plaza".into(),
            section_index: i,
            lane_id: 0,
            opposite: false,
        },
        x,
        y: -8.17,
    };
    let bay = Location {
        key: LaneKey {
            road_id: "1".into(),
            section_index: 0,
            lane_id: -1,
            opposite: false,
        },
        x: 26.,
        y: -1.75,
    };
    let rider = PlannedWalk {
        name: "Board".into(),
        start: point(0, 36.),
        destination: Some(point(0, front_x)),
        pickup: Some(bay.clone()),
        dropoff: None,
        bus_service: Some("83  景园路停车场".to_string().try_into().unwrap()),
        pace: Default::default(),
        speed_mps: Some(1.28),
        backpack: None,
        schedule: None,
    };
    let arrival = PlannedWalk {
        name: "Alight".into(),
        start: point(1, 25.338),
        destination: Some(point(1, 18.)),
        pickup: None,
        dropoff: Some(bay.clone()),
        schedule: Some(WalkSchedule {
            start_s: 0,
            rate: 3600.try_into().unwrap(),
            count: Some(2.try_into().unwrap()),
        }),
        ..rider.clone()
    };
    let plan = Population {
        walkers: vec![rider, arrival],
        vehicles: vec![PlacedVehicle {
            name: "Bus".into(),
            start: bay,
            model: Some(model),
            headsign: Some(headsign.to_string().try_into().unwrap()),
            exit: None,
            stops: None,
            speed_mps: 0.,
            curb_stop: None,
        }],
        ..Default::default()
    };
    let mut w = World::new_with_population(
        net,
        WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        11,
        vec![],
        &plan,
        (vec![], 20),
    )?;
    w.set_ego_control_mode(EntityId(1), ControlMode::ExternalControl)?;
    Ok(w)
}

#[test]
fn the_bus_destination_and_each_door_are_independent() {
    let service = "83  景园路停车场";
    let bus = VehicleModel::HigerA10;
    assert!(bus_at_gate(bus, service, 31.2).is_err());
    for (model, sign) in [(bus, "83  联平路首末站"), (VehicleModel::D1, service)] {
        let mut w = bus_at_gate(model, sign, 30.302).unwrap();
        w.set_ego_door(VehicleDoor::FrontRight, true).unwrap();
        w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
        for tick in 0..250 {
            w.admit_demand(tick).unwrap();
            w.step(0.05).unwrap();
            assert_eq!(w.pedestrians().len(), 1);
        }
        let snap = w.entity_snapshots();
        assert!(snap[0].dropoff_bay.is_none() && snap[0].boarded.is_none());
        assert!(snap[1].pickup.unwrap().waiting);
    }
    for dt in [0.025, 0.05, 0.1] {
        let mut w = bus_at_gate(bus, service, 30.302).unwrap();
        let mut tick = 0.;
        let mut run = |w: &mut World, seconds: f64| {
            for _ in 0..(seconds / dt).round() as u64 {
                w.admit_demand(tick as u64).unwrap();
                tick += 20. * dt;
                advance(w, dt, dt);
            }
        };
        run(&mut w, 8.);
        assert!(w.entity_snapshots()[0].dropoff_bay.is_some());
        w.set_ego_door(VehicleDoor::RearRight, true).unwrap();
        run(&mut w, 1.4);
        let snap = w.entity_snapshots();
        assert_eq!(snap[0].alighted, Some(EntityId(3)));
        assert!((snap[2].pose.position.x - 25.338).abs() < 0.01);
        let booking = snap[1].pickup.unwrap();
        assert!(booking.waiting && booking.boarding.is_none());
        assert_eq!(booking.bus_service.unwrap().text(), service);
        w.set_ego_door(VehicleDoor::FrontRight, true).unwrap();
        run(&mut w, 2.);
        let snap = w.entity_snapshots();
        assert_eq!(snap[1].pickup.unwrap().boarding, Some(EntityId(1)));
        assert!((snap[1].pose.position.x - 30.302).abs() < 0.01);
        w.set_ego_door(VehicleDoor::FrontRight, false).unwrap();
        run(&mut w, 3.);
        assert!(w.pedestrians()[0].pickup().unwrap().waiting);
        w.set_ego_door(VehicleDoor::FrontRight, true).unwrap();
        run(&mut w, 6.);
        let snap = w.entity_snapshots();
        assert_eq!(snap[0].boarded, Some(EntityId(2)));
        assert_eq!(snap[0].alighted, Some(EntityId(3)));
        w.set_ego_door(VehicleDoor::RearRight, false).unwrap();
        run(&mut w, 2.);
        let snap = w.entity_snapshots();
        assert!(snap[0].alighted.is_none());
        assert_eq!(snap[0].boarded, Some(EntityId(2)));
        w.set_ego_door(VehicleDoor::FrontRight, false).unwrap();
        run(&mut w, 2.);
        assert!(w.entity_snapshots()[0].boarded.is_none());
    }
}
