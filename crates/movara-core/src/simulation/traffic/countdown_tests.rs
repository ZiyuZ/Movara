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
    approach_at(countdown, strategy, mode, 25., 12.)
}

fn approach_at(
    countdown: Option<bool>,
    strategy: SignalControlStrategy,
    mode: JunctionSignalOverride,
    x: f64,
    speed_mps: f64,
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
                x,
                y: -1.75,
            },
            model: Some(VehicleModel::ModelY),
            headsign: None,
            exit: None,
            stops: None,
            speed_mps,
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

#[test]
fn an_infeasible_stop_follows_the_brake_trajectory_and_waits_for_green() {
    // A car is placed less than half a metre before the stripe with its
    // brakes released. A full stop fits on the approach but beyond the paint.
    let mut w = approach_at(
        None,
        SignalControlStrategy::FixedTime,
        JunctionSignalOverride::HoldEastWestGreen,
        77.45,
        3.5,
    );
    let car = &w.vehicles()[0];
    let stripe = w.signal_line(
        &w.network().driving_lanes[car.lane_index],
        car.dimensions(w.config).0,
    );
    assert!(car.s_along_lane < stripe);
    let mut crossings = 0;
    for _ in 0..65 {
        let before = &w.vehicles()[0];
        let (s, v) = (before.s_along_lane, before.speed);
        w.step(0.05).unwrap();
        let after = &w.vehicles()[0];
        let step = after.longitudinal_step.unwrap();
        let driver = step.native_driver.unwrap();
        crossings += usize::from(driver.crossed_stop_line);
        assert!(v - after.speed <= 0.05 * driver.physical_limit_mps2 + 1e-8);
        assert!((after.s_along_lane - s - driver.travel_m).abs() < 1e-7);
        assert!(step.path_limited_m < 1e-8);
    }
    assert_eq!(crossings, 1);
    assert!(w.vehicles()[0].s_along_lane > stripe);
    assert_eq!(w.vehicles()[0].speed, 0.);
    w.set_junction_signal(
        14,
        JunctionTiming::default(),
        JunctionSignalOverride::HoldNorthSouthGreen,
    )
    .unwrap();
    // Include the sampled observation and departure reaction delay.
    for _ in 0..40 {
        w.step(0.05).unwrap();
        if w.vehicles()[0].speed > 0.1 {
            return;
        }
    }
    panic!(
        "green released no traffic: {:?}",
        w.vehicles()[0].longitudinal_step
    );
}

#[test]
fn ordinary_red_stops_before_the_stripe_across_timestep_sizes() {
    for dt in [0.02, 0.05, 0.1] {
        let mut w = approach(
            None,
            SignalControlStrategy::FixedTime,
            JunctionSignalOverride::HoldEastWestGreen,
        );
        for _ in 0..(20. / dt) as usize {
            w.step(dt).unwrap();
            let step = w.vehicles()[0].longitudinal_step.unwrap();
            assert!(!step.native_driver.unwrap().crossed_stop_line);
            assert_eq!(step.path_limited_m, 0.);
        }
        let car = &w.vehicles()[0];
        assert!(car.speed < 1e-3, "dt {dt}, {:?}", car.longitudinal_step);
        assert!(
            car.s_along_lane
                < w.signal_line(
                    &w.network().driving_lanes[car.lane_index],
                    car.dimensions(w.config).0
                )
        );
    }
}
