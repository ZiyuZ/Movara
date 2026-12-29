use super::*;

#[test]
fn approach_margin_does_not_force_a_last_second_stop() {
    let brake = |time, dist, speed| {
        signal_approach::stopping_for_countdown(time, dist, speed, 15., 2., 3., 0.05)
    };
    assert!(brake(3.7, 49.8, 14.7));
    // 40 km/h road. The approach cannot assume it can accelerate to
    // the 54 km/h used by the faster scenarios.
    assert!(signal_approach::stopping_for_countdown(
        4.9,
        48.3,
        10.67,
        40. / 3.6,
        2.,
        3.,
        0.05
    ));
    assert!(brake(0.7, 0.4, 0.));
    assert!(brake(0.51, 6.5, 10.45));
    assert!(!brake(0.90, 6.5, 10.45));
    assert!(!brake(2.9, 12., 9.));
}
use crate::{
    JunctionSignalOverride, JunctionTiming, SignalControlStrategy, SignalGroup, SignalizedJunction,
    VehicleModel, parse_xodr,
    simulation::population::{Location, PlacedVehicle, Population},
};

fn approach(
    countdown: Option<bool>,
    strategy: SignalControlStrategy,
    mode: JunctionSignalOverride,
) -> World {
    let doc = parse_xodr(include_str!("../../../tests/data/plaza_crossing.xodr")).unwrap();
    let mut net = RoadNetwork::from_xodr(&doc, 1.).unwrap();
    let lane = net
        .driving_lanes
        .iter_mut()
        .find(|l| l.key.lane_id == -1)
        .unwrap();
    lane.signal_junction_id = Some(14);
    lane.signal_group = Some(SignalGroup::NorthSouth);
    net.signalized_junctions.push(SignalizedJunction {
        junction_id: 14,
        signal_heading: 0.,
        center: Vec3::new(80., 0., 0.),
        ns_entrances: vec![lane.index],
        ew_entrances: vec![],
        ns_left_entrances: vec![],
        ew_left_entrances: vec![],
        downstream: Default::default(),
        through_downstream: Default::default(),
        left_downstream: Default::default(),
        approach_downstream: Default::default(),
    });
    let population = Population {
        vehicles: vec![PlacedVehicle {
            name: "approach".to_owned(),
            start: Location {
                key: lane.key.clone(),
                x: 25.,
                y: -1.75,
            },
            model: Some(VehicleModel::ModelY),
            headsign: None,
            exit: None,
            stops: None,
            speed_mps: 12.,
            curb_stop: None,
        }],
        ..Default::default()
    };
    let mut w = World::new_with_population(
        net,
        WorldConfig {
            target_vehicle_count: 0,
            traffic_model: TrafficModelPreset::MovaraNative,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        11,
        vec![],
        &population,
        (vec![], 20),
    )
    .unwrap();
    w.set_signal_controller(SignalControllerConfig {
        strategy,
        ..Default::default()
    })
    .unwrap();
    w.set_junction_signal(
        14,
        JunctionTiming {
            countdown,
            ns_green_s: 4.1,
            ..Default::default()
        },
        mode,
    )
    .unwrap();
    w
}

#[test]
fn only_a_visible_scheduled_countdown_anticipates_the_end_of_green() {
    use JunctionSignalOverride::*;
    use SignalControlStrategy::*;
    let mut scheduled = approach(Some(true), FixedTime, Auto);
    for _ in 0..80 {
        scheduled.step(0.05).unwrap();
    }
    let speed = scheduled.vehicles()[0].speed;
    for mut ordinary in [
        approach(None, FixedTime, Auto),
        approach(Some(false), FixedTime, Auto),
        approach(Some(true), FixedTime, HoldNorthSouthGreen),
        approach(Some(true), Actuated, Auto),
    ] {
        for _ in 0..80 {
            ordinary.step(0.05).unwrap();
        }
        assert!(
            speed + 1. < ordinary.vehicles()[0].speed,
            "{speed} vs {}",
            ordinary.vehicles()[0].speed
        );
    }
    for _ in 0..220 {
        let before = scheduled.vehicles()[0].speed;
        scheduled.step(0.05).unwrap();
        let now = &scheduled.vehicles()[0];
        assert!(
            now.speed >= before - 0.45,
            "instant stop {before} -> {}",
            now.speed
        );
        assert!(now.s_along_lane < 78.);
    }
    assert!(scheduled.vehicles()[0].speed < 0.1);
}
