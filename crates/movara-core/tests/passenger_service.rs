//! Exercise actual vehicle insertion, lateral preparation, curb service and takeover.
use movara_core::{
    ControlMode, EgoControl, EntityId, RoadNetwork, TrafficModelPreset, VehicleDoor, VehicleModel,
    World, WorldConfig, parse_xodr,
    simulation::{
        RoutePolicy,
        demand::{Flow, FlowStop},
        population::{Location, PlacedVehicle, Population},
    },
};

fn lanes() -> (RoadNetwork, usize, usize) {
    let doc = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
       <road id="main" length="520" junction="-1">
       <planView><geometry s="0" x="0" y="0" hdg="0" length="520"><line/></geometry></planView>
       <lanes><laneSection s="0"><right>
       <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
       <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
       </right></laneSection></lanes></road></OpenDRIVE>"#,
    )
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let curb = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == -2)
        .unwrap()
        .index;
    let inside = net.driving_lanes[curb].left_adjacent_lane.unwrap();
    (net, inside, curb)
}

fn settings() -> WorldConfig {
    WorldConfig {
        traffic_model: TrafficModelPreset::MovaraNative,
        target_vehicle_count: 0,
        target_pedestrian_count: Some(0),
        target_cyclist_count: Some(0),
        heterogeneity: 0.,
        cruise_speed_mps: 9.,
        ..WorldConfig::default()
    }
}

fn service(net: &RoadNetwork, inside: usize, curb: usize) -> Flow {
    Flow {
        entry: inside,
        exit: inside,
        model: Some(VehicleModel::HigerA10),
        headsign: Some("83  联平路首末站".to_string().try_into().unwrap()),
        stops: vec![FlowStop {
            next_headsign: None,
            name: None,
            at: Location {
                key: net.driving_lanes[curb].key.clone(),
                x: 138.,
                y: -5.25,
            },
            seconds: 9.,
        }],
        policy: RoutePolicy::Fixed,
        start_s: 0,
        rate: 120,
        count: std::num::NonZeroU32::new(2),
    }
}

#[test]
fn an_exit_road_does_not_force_a_final_lane_change() {
    let (net, inside, curb) = lanes();
    let mut flow = service(&net, inside, curb);
    flow.stops.clear();
    flow.exit = curb;
    flow.model = None;
    flow.count = std::num::NonZeroU32::new(1);
    let mut world = World::new(net, settings(), 42).unwrap();
    for policy in [RoutePolicy::Fixed, RoutePolicy::Adaptive] {
        flow.policy = policy;
        world.configure_demand(vec![flow.clone()], 20).unwrap();
        assert_eq!(world.demand()[0].path(), &[inside, curb]);
    }
    flow.policy = RoutePolicy::AdaptiveRoad;
    world.configure_demand(vec![flow], 20).unwrap();
    assert_eq!(world.demand()[0].path(), &[inside]);
    world.admit_demand(0).unwrap();
    for _ in 0..1600 {
        world.step(0.05).unwrap();
        let Some(car) = world.vehicles().first() else {
            return;
        };
        assert_eq!(car.lane_index, inside);
        assert!(car.lane_change.is_none());
    }
    panic!("the vehicle did not depart");
}

#[test]
fn recurring_bus_pulls_in_then_rejoins_its_original_lane() {
    let (net, inside, curb) = lanes();
    let flow = service(&net, inside, curb);
    let mut world = World::new(net, settings(), 42).unwrap();
    world.configure_demand(vec![flow], 20).unwrap();
    let mut opened = [false; 2];
    let mut departed = [false; 2];
    for tick in 0..2400 {
        world.admit_demand(tick).unwrap();
        world.step(0.05).unwrap();
        for car in world.vehicles() {
            let index = car.id as usize - 1;
            assert_eq!(car.vehicle_model, Some(VehicleModel::HigerA10));
            assert_eq!(car.headsign.unwrap().text(), "83  联平路首末站");
            if let Some(doors) = car.doors {
                assert_eq!(car.speed, 0.);
                assert_eq!(car.lane_index, curb);
                assert!((car.pose.position.x - 138.).abs() < 0.56);
                assert_eq!(doors.fraction[1], doors.fraction[3]);
                assert_eq!((doors.fraction[0], doors.fraction[2]), (0., 0.));
                opened[index] |= doors.fraction[3] == 1.;
            }
            if car.pose.position.x > 145. {
                assert!(opened[index] && car.doors.is_none());
                if car.lane_index == inside {
                    departed[index] = true;
                }
            }
        }
    }
    assert_eq!(opened, [true; 2]);
    assert_eq!(departed, [true; 2]);
    assert!(world.vehicles().is_empty());
}

#[test]
fn rejects_invalid_or_skippable_stops_before_insertion() {
    let (net, inside, curb) = lanes();
    let flow = service(&net, inside, curb);
    let mut world = World::new(net, settings(), 23).unwrap();
    for mut bad in [flow.clone(), flow.clone(), flow.clone()]
        .into_iter()
        .enumerate()
    {
        match bad.0 {
            0 => bad.1.policy = RoutePolicy::Adaptive,
            1 => bad.1.stops[0].at.x = 519.,
            _ => bad.1.stops[0].seconds = -1.,
        }
        assert!(world.configure_demand(vec![bad.1], 20).is_err());
        assert!(world.vehicles().is_empty());
    }
}

#[test]
fn placed_service_starts_at_the_actual_station_and_reaches_its_exit() {
    let (net, inside, curb) = lanes();
    let mut flow = service(&net, inside, curb);
    let outbound = Some("83  景园路停车场".to_string().try_into().unwrap());
    flow.stops[0].next_headsign = outbound;
    let mut pop = Population {
        vehicles: vec![PlacedVehicle {
            model: flow.model,
            headsign: flow.headsign,
            name: "In service".into(),
            start: Location {
                key: net.driving_lanes[inside].key.clone(),
                x: 46.,
                y: -1.75,
            },
            speed_mps: 6.,
            exit: Some(net.driving_lanes[inside].key.clone()),
            stops: Some(flow.stops),
            curb_stop: None,
        }],
        ..Default::default()
    };
    let run = |population: &Population| {
        World::new_with_population(
            net.clone(),
            settings(),
            11,
            vec![],
            population,
            (vec![], 20),
        )
    };
    let w = run(&pop).unwrap();
    assert_eq!(w.entity_snapshots()[0].headsign, flow.headsign);
    let mut manual = run(&pop).unwrap();
    let assignment = manual.entity_snapshots()[0].service_target.unwrap();
    assert!((assignment.x - 138.).abs() < 0.01);
    assert!((assignment.y + 5.25).abs() < 0.01);
    manual
        .set_ego_control_mode(EntityId(1), ControlMode::ExternalControl)
        .unwrap();
    assert_eq!(
        manual.entity_snapshots()[0].service_target,
        Some(assignment)
    );
    assert_eq!(manual.entity_snapshots()[0].headsign, flow.headsign);
    assert_eq!(manual.entity_snapshots()[0].service_headsign, outbound);
    manual
        .set_ego_control_mode(EntityId(1), ControlMode::CoreRuleCruise)
        .unwrap();
    // A round trip through manual control must preserve the passenger
    // assignment. Both runs must serve it and exit, not just show the label.
    assert_eq!(
        manual.entity_snapshots()[0].service_target,
        Some(assignment)
    );
    assert_eq!(
        manual.entity_snapshots()[0].service_headsign,
        w.entity_snapshots()[0].service_headsign
    );
    for mut w in [w, manual] {
        let mut served = false;
        for _ in 0..1600 {
            w.step(0.05).unwrap();
            let Some(car) = w.vehicles().first() else {
                break;
            };
            if let Some(doors) = car.doors {
                assert_eq!(car.lane_index, curb);
                assert_eq!(car.speed, 0.);
                assert!((car.pose.position.x - 138.).abs() < 0.56);
                assert_eq!(car.headsign, outbound);
                served |= doors.fraction[3] == 1.;
            }
            if car.pose.position.x > 145. {
                assert!(served && car.doors.is_none());
                assert_eq!(car.headsign, outbound);
            }
        }
        assert!(served && w.vehicles().is_empty());
    }
    pop.vehicles[0].start.x = 154.;
    assert!(run(&pop).is_err(), "stop behind the car on a one-way road");
    pop.vehicles[0].start.x = 46.;
    pop.vehicles[0].exit = None;
    assert!(run(&pop).is_err(), "no exit after the last call");
}

fn parked(model: VehicleModel) -> World {
    let (net, _, curb) = lanes();
    let population = Population {
        vehicles: vec![PlacedVehicle {
            model: Some(model),
            headsign: None,
            name: "Testing".into(),
            start: Location {
                key: net.driving_lanes[curb].key.clone(),
                x: 20.,
                y: -5.25,
            },
            speed_mps: 0.,
            exit: None,
            stops: None,
            curb_stop: None,
        }],
        ..Default::default()
    };
    World::new_with_population(net, settings(), 11, vec![], &population, (vec![], 20)).unwrap()
}

#[test]
fn sliding_door_locks_drive_and_handover_until_completely_closed() {
    use VehicleDoor::*;
    let mut w = parked(VehicleModel::D1);
    let pose = w.vehicles()[0].pose;
    assert!(w.set_ego_door(RearRight, true).is_err());
    w.set_ego_control_mode(EntityId(1), ControlMode::ExternalControl)
        .unwrap();
    w.set_ego_door(RearRight, true).unwrap();
    w.set_ego_door(FrontLeft, true).unwrap();
    w.set_ego_control(EgoControl {
        throttle: 1.,
        ..Default::default()
    })
    .unwrap();
    for step in 1..=37 {
        w.step(0.05).unwrap();
        let e = w.entity_snapshots()[0];
        assert_eq!(e.pose, pose);
        assert_eq!(e.speed, 0.);
        let doors = e.doors.unwrap();
        if step == 20 {
            assert_eq!(doors.fraction[0], 1.);
            assert!(doors.fraction[3] < 0.7)
        }
        if step == 37 {
            assert_eq!(doors.fraction, [1., 0., 0., 1.]);
        }
    }
    w.set_ego_door(RearRight, false).unwrap();
    w.set_ego_door(FrontLeft, false).unwrap();
    for _ in 0..20 {
        w.step(0.05).unwrap();
    }
    assert_eq!(w.vehicles()[0].pose, pose);
    assert!(
        w.set_ego_control_mode(EntityId(1), ControlMode::CoreRuleCruise)
            .is_err()
    );
    for _ in 0..22 {
        w.step(0.05).unwrap();
    }
    assert!(w.vehicles()[0].speed > 0.1);
    assert!(w.vehicles()[0].doors.is_none());
    assert!(w.set_ego_door(RearRight, true).is_err());
    w.set_ego_control_mode(EntityId(1), ControlMode::CoreRuleCruise)
        .unwrap();
}

#[test]
fn bus_has_two_boarding_doors_on_the_right() {
    let mut w = parked(VehicleModel::HigerA10);
    w.set_ego_control_mode(EntityId(1), ControlMode::ExternalControl)
        .unwrap();
    for door in [VehicleDoor::FrontLeft, VehicleDoor::RearLeft] {
        assert!(w.set_ego_door(door, true).is_err());
    }
    for door in [VehicleDoor::FrontRight, VehicleDoor::RearRight] {
        w.set_ego_door(door, true).unwrap();
    }
    for _ in 0..30 {
        w.step(0.05).unwrap();
    }
    assert_eq!(w.vehicles()[0].doors.unwrap().fraction, [0., 1., 0., 1.]);
}

#[test]
fn serves_two_stops_then_completes_a_transfer_before_a_via_point() {
    let (net, inside, curb) = lanes();
    let mut flow = service(&net, inside, curb);
    flow.count = std::num::NonZeroU32::new(1);
    flow.exit = curb;
    let mut second = flow.stops[0].clone();
    second.at.x = 226.;
    let mut via = second.clone();
    via.at = Location {
        key: net.driving_lanes[inside].key.clone(),
        x: 285.,
        y: -1.75,
    };
    via.seconds = 0.;
    let mut onward = via.clone();
    onward.at.x = 421.;
    flow.stops.extend([second, via, onward]);
    let mut world = World::new(net, settings(), 23).unwrap();
    world.configure_demand(vec![flow], 20).unwrap();
    let mut opened = [false; 2];
    let mut followed = 0;
    let mut departed = false;
    for tick in 0..2400 {
        world.admit_demand(tick).unwrap();
        world.step(0.05).unwrap();
        let Some(car) = world.vehicles().first() else {
            continue;
        };
        let x = car.pose.position.x;
        if car.doors.is_some() {
            let index = usize::from(x > 180.);
            assert!((x - [138., 226.][index]).abs() < 0.56);
            opened[index] = true;
        }
        if (285. ..=421.).contains(&x) {
            followed += 1;
            assert_eq!(car.lane_index, inside);
            assert!((car.pose.position.y + 1.75).abs() < 0.02);
            assert!(car.speed > 0.5);
        }
        if x > 514. {
            departed = true;
            assert_eq!(car.lane_index, curb);
        }
    }
    assert_eq!(opened, [true, true]);
    assert!(followed > 100 && departed && world.vehicles().is_empty());
}
