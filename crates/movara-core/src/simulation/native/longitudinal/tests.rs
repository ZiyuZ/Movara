use super::*;
use crate::simulation::{TrafficModelParams, models::sumo::Leader};

fn approach(parameters: TrafficModelParams, dt: f64, lead_speed: f64, gap: f64) -> Constraints {
    Constraints {
        dt,
        friction: 1.,
        parameters,
        primary: Leader {
            gap,
            speed: lead_speed,
            apparent_decel: parameters.comfort_decel,
        },
        adjacent: None,
        nearest: (gap, lead_speed, 3),
        stop_distance: f64::INFINITY,
        stop_reason: None,
        stop_id: None,
        free_distance: gap,
        cruise: 14.,
        road_speed: 14.,
        recovery: false,
        intent: None,
    }
}

#[test]
fn service_brakes_ramp_only_with_enough_room() {
    let (mut world, _) = crate::simulation::two_lane_test_world();
    let dt = 0.05;
    world.step(dt).unwrap();
    let sample = world.vehicles()[0].longitudinal_step.unwrap();
    let parameters = world.traffic_model_params();
    let request = |gap, emergency| {
        let mut step = LongitudinalStep {
            agent_action: None,
            start_speed: 10.,
            requested_speed: 10. - dt * parameters.comfort_decel,
            stop_reason: None,
            stop_distance_m: None,
            leader_gap_m: Some(gap),
            emergency_braking: emergency,
            ..sample
        };
        Driver::default().actuate(
            &world,
            &mut step,
            &approach(parameters, dt, 8., gap),
            0.,
            LongitudinalCause::Following,
        );
        step.native_driver.unwrap().requested_decel_mps2
    };
    assert!((request(100., false) - 4.5 * dt).abs() < 1e-9);
    assert!((request(5., false) - parameters.comfort_decel).abs() < 1e-9);
    assert!((request(100., true) - parameters.comfort_decel).abs() < 1e-9);
}

#[test]
fn native_service_stop_for_signal_and_stationary_leader() {
    use crate::TrafficModelPreset::MovaraNative;
    let (mut world, _) = crate::simulation::two_lane_test_world();
    world.step(0.05).unwrap();
    let sample = world.vehicles()[0].longitudinal_step.unwrap();
    let params = MovaraNative.default_params();
    for dt in [0.02, 0.05, 0.1] {
        for red in [true, false] {
            let mut driver = Driver::default();
            let mut v = 12.;
            let mut pressure = 0.;
            let mut room = 54.;
            let (mut peak, mut jerk, mut prev) = (0_f64, 0_f64, 0_f64);
            for _ in 0..(25. / dt) as usize {
                let gap = room + params.min_gap_m;
                let seen = if red { f64::INFINITY } else { gap };
                let mut car = world.vehicles()[0].clone();
                car.speed = v;
                car.brake_fraction = pressure;
                let mut input = approach(params, dt, 0., seen);
                if red {
                    input.stop_reason = Some(StopReason::Signal);
                    input.stop_distance = room;
                }
                let config = BrakeConfig::default();
                let pace = RoadPace::new(v, params.comfort_decel, 1., dt, config);
                let decision = input.native_response(&car, pace, config, None);
                let mut step = LongitudinalStep {
                    start_speed: v,
                    requested_speed: decision.requested_speed,
                    stop_reason: red.then_some(StopReason::Signal),
                    stop_distance_m: red.then_some(room),
                    leader_gap_m: (!red).then_some(gap),
                    leader_id: (!red).then_some(3),
                    stop_id: None,
                    agent_action: None,
                    emergency_braking: decision.emergency_braking,
                    ..sample
                };
                let motion = driver.actuate(&world, &mut step, &input, pressure, decision.cause);
                let a = motion.at(dt);
                peak = peak.max(a.peak_decel);
                let accel = (a.speed - v) / dt;
                jerk = jerk.max((accel - prev).abs() / dt);
                prev = accel;
                room -= a.travel_m;
                v = a.speed;
                pressure = a.brake_fraction;
                assert!(!step.emergency_braking && room >= -1e-3);
                if v < 0.01 {
                    break;
                }
            }
            eprintln!(
                "red={red} dt={dt} clearance error={room:.4} m peak decel={peak:.2} jerk={jerk:.2}"
            );
            assert!(v < 0.01 && room.abs() < 0.1 && peak < params.comfort_decel);
            assert!(jerk <= SERVICE_JERK + 1e-6);
        }
    }
}

#[test]
fn release_is_progressive_without_masking_a_new_threat() {
    let (mut world, _) = crate::simulation::two_lane_test_world();
    world.step(0.05).unwrap();
    let mut step = LongitudinalStep {
        agent_action: None,
        start_speed: 10.,
        requested_speed: 10.05,
        stop_reason: None,
        stop_distance_m: None,
        leader_gap_m: None,
        emergency_braking: false,
        ..world.vehicles()[0].longitudinal_step.unwrap()
    };
    let mut cond = approach(world.traffic_model_params(), 0.05, 10., f64::INFINITY);
    let pressure = 0.25;
    let config = BrakeConfig::default();
    let initial = config.deceleration(pressure, 1.);
    let released = cond.pedal_request(config, &step, pressure, LongitudinalCause::Cruise);
    assert!((released + initial - SERVICE_JERK * cond.dt).abs() < 1e-9);
    step.stop_reason = Some(StopReason::Pedestrian);
    step.stop_distance_m = Some(6.);
    let mut driver = Driver::default();
    cond.stop_id = Some(7);
    let motion = driver.actuate(&world, &mut step, &cond, pressure, LongitudinalCause::Stop);
    assert!(step.emergency_braking && motion.at(cond.dt).brake_fraction > pressure);
}

// Drive the actual world across a section seam, with and without
// advance warning. The same profile also applies inside a lane.
#[test]
fn native_limit_drop_previews_the_route_and_recovers_after_fast_handback() {
    use crate::{ControlMode, EntityId, RoadNetwork, TrafficModelPreset, WorldConfig, parse_xodr};
    let xml = include_str!("../../../../tests/data/signal_queue.xodr");
    let road = parse_xodr(&xml.replace(
        &xml[xml.find("<signals>").unwrap()..xml.find("</signals>").unwrap() + 10],
        "",
    ))
    .unwrap();
    for dt in [0.02, 0.05, 0.1] {
        for (late, inside) in [(false, false), (false, true), (true, false)] {
            let mut net = RoadNetwork::from_xodr(&road, 2.5).unwrap();
            let fast = 80. / 3.6;
            let slow = 40. / 3.6;
            let seam = net.driving_lanes[0].length;
            net.driving_lanes[0].speed_limit = fast;
            net.driving_lanes[1].speed_limit = slow;
            if inside {
                net.driving_lanes[0].speed_changes.push((170., slow));
            }
            let boundary = if inside { 170. } else { seam };
            let mut world = World::new(
                net,
                WorldConfig {
                    target_vehicle_count: 1,
                    target_cyclist_count: Some(0),
                    target_pedestrian_count: Some(0),
                    traffic_model: TrafficModelPreset::MovaraNative,
                    heterogeneity: 0.,
                    cruise_speed_mps: fast,
                    ..Default::default()
                },
                42,
            )
            .unwrap();
            let lane = usize::from(late);
            let pose = world.network().sample_lane_pose(lane, 5.).unwrap();
            let car = &mut world.traffic.vehicles[0];
            car.lane_index = lane;
            car.s_along_lane = 5.;
            car.pose = pose;
            car.speed = fast;
            car.course = None;
            if late {
                let id = EntityId(car.id);
                world
                    .set_ego_control_mode(id, ControlMode::ExternalControl)
                    .unwrap();
                world
                    .set_ego_control_mode(id, ControlMode::CoreRuleCruise)
                    .unwrap();
                assert_eq!(world.vehicles()[0].speed, fast);
            }
            let (mut first, mut at_limit, mut peak, mut jerk, mut last) =
                (None, None, 0_f64, 0_f64, 0.);
            for _ in 0..(18. / dt) as usize {
                world.step(dt).unwrap();
                let car = &world.vehicles()[0];
                let step = car.longitudinal_step.unwrap();
                assert!(!step.emergency_braking && !step.swept_clipped);
                let a = (car.speed - step.start_speed) / dt;
                if a < -0.01 {
                    first.get_or_insert(boundary - car.pose.position.x);
                }
                if car.pose.position.x >= boundary {
                    at_limit.get_or_insert(car.speed);
                }
                peak = peak.max(-a);
                jerk = jerk.max((a - last).abs() / dt);
                last = a;
            }
            eprintln!(
                "dt={dt} late={late} inside={inside} brake lead={first:.1?} m crossing={at_limit:.2?} m/s peak brake={peak:.2} jerk={jerk:.2}"
            );
            if !late {
                assert!(first.unwrap() > 110. && (at_limit.unwrap() - slow).abs() < 0.15);
            }
            assert!(peak <= 2.01 && jerk <= SERVICE_JERK + 0.01);
            assert!((world.vehicles()[0].speed - slow).abs() < 0.05);
        }
    }
}

#[test]
fn the_most_restrictive_observation_wins_without_composing_brake_commands() {
    let (world, _) = crate::simulation::two_lane_test_world();
    let mut car = world.vehicles()[0].clone();
    car.speed = 10.;
    let params = crate::TrafficModelPreset::MovaraNative.default_params();
    let config = BrakeConfig::default();
    let pace = RoadPace::new(10., params.comfort_decel, 1., 0.05, config);
    let evaluate = |input: &Constraints| input.native_response(&car, pace, config, None);
    let mut input = approach(params, 0.05, 10., f64::INFINITY);
    input.cruise = 5.;
    input.road_speed = 5.;
    let road = evaluate(&input);
    assert_eq!(road.cause, LongitudinalCause::RoadSpeed);
    assert!((road.requested_speed - 9.9).abs() < 1e-8);
    input.stop_reason = Some(StopReason::Signal);
    input.stop_distance = 95.;
    assert_eq!(evaluate(&input).cause, LongitudinalCause::RoadSpeed);
    input.adjacent = Some(Leader {
        gap: 8.,
        speed: 10.,
        apparent_decel: params.comfort_decel,
    });
    let cut_in = evaluate(&input);
    assert_eq!(cut_in.cause, LongitudinalCause::Following);
    assert!(cut_in.requested_speed >= 10. - params.comfort_decel * input.dt - 1e-9);
    // The same clearance with a stationary car requires a much stronger
    // response. Neither the sign nor the far signal may mask it.
    input.adjacent.as_mut().unwrap().speed = 0.;
    let blocked = evaluate(&input);
    assert!(blocked.requested_speed < cut_in.requested_speed - 0.2);
    input.stop_distance = 0.;
    assert_eq!(evaluate(&input).requested_speed, 0.);
}
