use super::*;
use crate::{
    JunctionSignalOverride, JunctionTiming, SignalControlStrategy, SignalGroup, SignalizedJunction,
    VehicleModel, parse_xodr,
    simulation::population::{Location, PlacedVehicle, Population},
};
use signal_approach::ApproachSpeed;

fn rolling(current: f64, cruise: f64) -> ApproachSpeed {
    ApproachSpeed {
        current,
        cruise,
        acceleration: 2.,
        braking: 3.,
        applied: 0.,
        leader_room: f64::INFINITY,
        leader_speed: 0.,
        dt: 0.05,
    }
}

#[test]
fn approach_margin_does_not_force_a_last_second_stop() {
    let brake = |time, dist, speed| rolling(speed, 15.).stopping_for_countdown(time, dist);
    assert!(brake(3.7, 49.8, 14.7));
    // 40 km/h road. The approach cannot assume it can accelerate to
    // the 54 km/h used by the faster scenarios.
    assert!(rolling(10.67, 40. / 3.6).stopping_for_countdown(4.9, 48.3));
    assert!(brake(0.7, 0.4, 0.));
    assert!(brake(0.51, 6.5, 10.45));
    assert!(!brake(0.90, 6.5, 10.45));
    assert!(!brake(2.9, 12., 9.));
}

#[test]
fn a_closing_queue_is_not_free_coasting_distance() {
    // At constant speed 7.54 m would fit on this green. The driver is
    // already following a slowing car in the rain.
    let mut speed = ApproachSpeed {
        braking: 1.9,
        applied: 0.92,
        leader_speed: 2.2,
        leader_room: 12. - 2. - 1.5 * 4.96,
        ..rolling(4.96, 11.)
    };
    assert!(speed.stopping_for_countdown(2., 7.54));
    speed.leader_speed = 5.;
    assert!(!speed.stopping_for_countdown(2., 7.54));
    speed.leader_speed = 2.2;
    speed.leader_room = 40.;
    assert!(!speed.stopping_for_countdown(2., 7.54));
}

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

#[test]
fn an_observed_countdown_prevents_a_late_yellow_overrun() {
    use JunctionSignalOverride::*;
    use SignalControlStrategy::FixedTime;
    for dt in [0.02_f64, 0.05, 0.1] {
        // Place the same approach in both trials. At normal pace the
        // bumper will be 1.29 m short when yellow begins, too close for
        // an emergency stop even with instantaneous perception.
        let speed = 10.72;
        let mut free = approach_at(None, FixedTime, HoldNorthSouthGreen, 5., speed);
        for _ in 0..(4.1 / dt).round() as usize {
            free.step(dt).unwrap();
        }
        let car = &free.vehicles()[0];
        let stripe = free.signal_line(
            &free.network().driving_lanes[car.lane_index],
            car.dimensions(free.config).0,
        );
        let start = 5. + stripe - car.s_along_lane - 1.29;
        for display in [false, true] {
            let mut w = approach_at(Some(display), FixedTime, Auto, start, speed);
            let mut colors = Vec::new();
            for _ in 0..(12. / dt) as usize {
                w.step(dt).unwrap();
                colors.extend(w.signal_passages().iter().map(|p| p.color));
                let Some(car) = w.vehicles().first() else {
                    break;
                };
                let step = car.longitudinal_step.unwrap();
                let brake = (step.start_speed - car.speed) / dt;
                assert!(brake <= step.native_driver.unwrap().physical_limit_mps2 + 1e-7);
                if display {
                    assert!(brake < 4.5, "dt {dt} brake {brake}");
                }
            }
            if display {
                assert!(colors.is_empty(), "dt {dt} {colors:?}");
                assert!(w.vehicles()[0].s_along_lane < stripe);
                assert!(w.vehicles()[0].speed < 0.1);
            } else {
                assert_eq!(colors, [SignalColor::Yellow], "dt {dt}");
            }
        }
    }
}

#[test]
fn a_green_entry_at_crawl_speed_can_finish_when_yellow_begins() {
    let mut w = approach_at(
        None,
        SignalControlStrategy::FixedTime,
        JunctionSignalOverride::Auto,
        77.55,
        1.5,
    );
    // The bumper crosses in the final 50 ms of green. The snapshot at
    // the end of that very step already shows yellow.
    w.set_junction_signal(
        14,
        JunctionTiming {
            ns_green_s: 4.1,
            offset_s: -4.05,
            ..Default::default()
        },
        JunctionSignalOverride::Auto,
    )
    .unwrap();
    assert_eq!(w.junction_signals()[0].north_south, SignalColor::Green);
    w.step(0.05).unwrap();
    assert_eq!(w.junction_signals()[0].north_south, SignalColor::Yellow);
    let [green] = w.signal_passages() else {
        panic!("expected one entry")
    };
    assert_eq!(green.color, SignalColor::Green);
    assert!(!green.step.native_driver.unwrap().crossed_stop_line);
    for _ in 0..40 {
        w.step(0.05).unwrap();
        assert!(w.signal_passages().is_empty());
        let Some(car) = w.vehicles().first() else {
            return;
        };
        assert_ne!(
            car.longitudinal_step.unwrap().stop_reason,
            Some(StopReason::Signal)
        );
    }
    panic!("the vehicle did not clear the entrance");
}

#[test]
fn an_exit_step_still_reports_the_restricted_stripe() {
    let mut w = approach_at(
        None,
        SignalControlStrategy::FixedTime,
        JunctionSignalOverride::Auto,
        77.,
        12.,
    );
    // Likewise a late yellow passage is still yellow when the vehicle
    // has already left and the next snapshot shows red.
    w.set_junction_signal(
        14,
        JunctionTiming {
            ns_green_s: 4.1,
            yellow_s: 3.,
            offset_s: -6.7,
            ..Default::default()
        },
        JunctionSignalOverride::Auto,
    )
    .unwrap();
    assert_eq!(w.junction_signals()[0].north_south, SignalColor::Yellow);
    let car = &w.vehicles()[0];
    let (id, lane) = (car.id, car.lane_index);
    let distance = w.signal_line(&w.network().driving_lanes[lane], car.dimensions(w.config).0)
        - car.s_along_lane;
    w.step(0.4).unwrap();
    assert_eq!(w.junction_signals()[0].north_south, SignalColor::Red);
    assert!(w.vehicles().is_empty());
    let [event] = w.signal_passages() else {
        panic!("missing passage on exit")
    };
    assert_eq!(
        (event.vehicle, event.lane_index, event.color),
        (id, lane, SignalColor::Yellow)
    );
    assert!((event.travel_m - distance).abs() < 1e-7);
    assert!(event.step.native_driver.unwrap().crossed_stop_line);
    w.step(0.05).unwrap();
    assert!(w.signal_passages().is_empty());
}
