use movara_core::*;

fn road() -> RoadNetwork {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="1" length="200" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="200"><line/></geometry></planView>
    <lanes><laneSection s="0"><right><lane id="-1" type="driving">
    <width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="12" unit="m/s"/>
    </lane></right></laneSection></lanes></road></OpenDRIVE>"#;
    RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.0).unwrap()
}

fn experiment(gap: f64, native: NativeConfig) -> OpenWorldTraffic {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(0),
        target_pedestrian_count: Some(0),
        cruise_speed_mps: 12.,
        heterogeneity: 0.,
        traffic_model: TrafficModelPreset::MovaraNative,
        native,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new_at_cruise(road(), config, 42).unwrap();
    let kind = HazardKind::Debris;
    world
        .spawn_hazard_ahead_of_ego(kind, gap + 0.5 * config.vehicle_length + 0.55)
        .unwrap();
    assert_eq!(world.hazards()[0].length, 1.1);
    assert_eq!(world.vehicles()[0].speed, 12.);
    world
}

fn ideal() -> NativeConfig {
    NativeConfig {
        braking: BrakeConfig {
            brake_response_time_s: 0.0,
            mass_kg: 1500.,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 2e-5,
        "{actual} expected {expected}"
    );
}

fn run(world: &mut OpenWorldTraffic, dt: f64) -> NativeStep {
    for _ in 0..(4.0 / dt) as usize {
        world.step(dt).unwrap();
        let car = &world.vehicles()[0];
        let step = car.longitudinal_step.unwrap();
        let physical = step.native.unwrap();
        assert!(physical.peak_decel_mps2 <= physical.physical_limit_mps2 + 1e-10);
        assert!(!step.swept_clipped && !step.travel_limited);
        if car.speed == 0. {
            return physical;
        }
    }
    panic!("vehicle did not stop");
}

#[test]
fn braking_distance_and_contact_speed_match_continuous_motion() {
    for dt in [0.1, 0.02, 0.01] {
        for case in ["visible", "range", "delay", "force", "grip", "fog", "load"] {
            let mut config = ideal();
            match case {
                "range" => config.perception.range_m = 6.,
                "delay" => config.perception.reaction_delay_s = 0.5,
                "force" => config.braking.max_brake_force_n = 7500.,
                "load" => config.braking.mass_kg = 2400.,
                _ => (),
            }
            let mut world = experiment(12., config);
            if case == "fog" || case == "grip" {
                let mut env = EnvironmentState::clear();
                if case == "fog" {
                    env.fog_visibility_m = 6.;
                } else {
                    env.global_friction_scale = 5. / 9.80665;
                }
                world.set_environment(env).unwrap();
            }
            let car = &world.vehicles()[0];
            let id = car.id;
            let start = car.pose.position.x;
            let step = run(&mut world, dt);
            let row = world.native_observations(id).unwrap()[0];
            let seen = if matches!(case, "range" | "fog") {
                0.5
            } else {
                0.
            };
            let request = if case == "delay" { 0.5 } else { seen };
            near(row.first_visible_s.unwrap(), seen);
            near(row.first_detected_s.unwrap(), seen);
            near(step.first_brake_request_s.unwrap(), request);
            near(step.brake_start_s.unwrap(), request);
            let distance = world.vehicles()[0].pose.position.x - start;
            if case == "visible" {
                near(distance, 9.);
                near(step.stop_time_s.unwrap(), 1.5);
                assert!(world.native_impacts().is_empty());
                continue;
            }
            let hit = &world.native_impacts()[0];
            let limit = if matches!(case, "load" | "force" | "grip") {
                5.
            } else {
                8.
            };
            let expected = (144.0_f64 - 2. * limit * (12. - 12. * request)).sqrt();
            near(distance, 12.);
            near(hit.relative_speed_mps, expected);
            near(hit.time_s, request + (12. - expected) / limit);
            near(step.peak_decel_mps2, limit);
            assert!(step.stop_time_s.is_none());
            assert_eq!(world.ego_contact_record().unwrap().id, hit.id);
            let before = world.vehicles()[0].pose;
            world.step(dt).unwrap();
            assert!(world.native_impacts().is_empty());
            assert_eq!(world.vehicles()[0].pose, before);
            assert!(matches!(
                world.entity_snapshots()[0].motion_status,
                MotionStatus::AccidentStopped { .. }
            ));
        }
    }
}

#[test]
fn delayed_samples_gate_the_policy_but_not_external_actions() {
    let mut config = ideal();
    config.perception.range_m = 10.;
    config.perception.sample_period_s = 0.25;
    config.perception.reaction_delay_s = 0.1;
    let mut world = experiment(12., config);
    let id = world.vehicles()[0].id;
    for tick in 0..=7 {
        world.step(0.05).unwrap();
        let row = world.native_observations(id).unwrap()[0];
        let step = world.vehicles()[0].longitudinal_step.unwrap();
        assert_eq!(row.visible, tick >= 4);
        assert_eq!(row.available, tick >= 7);
        assert_eq!(row.first_detected_s.is_some(), tick >= 5);
        assert_eq!(step.stop_reason.is_some(), tick >= 7);
        if tick < 7 {
            near(world.vehicles()[0].speed, 12.);
        } else {
            near(step.native.unwrap().first_brake_request_s.unwrap(), 0.35);
        }
    }
    let mut world = experiment(12., config);
    world
        .step_with_actions(
            0.05,
            &[AgentAction {
                vehicle_id: id,
                acceleration_mps2: -8.,
                next_lane_index: None,
            }],
        )
        .unwrap();
    near(world.vehicles()[0].speed, 11.6);
}

#[test]
fn a_finite_pressure_ramp_delays_stopping() {
    let mut config = ideal();
    config.braking.brake_response_time_s = 0.16;
    let mut world = experiment(12., config);
    let x = world.vehicles()[0].pose.position.x;
    let step = run(&mut world, 0.02);
    let ramp = 0.16;
    let after = 12. - 4. * ramp;
    near(
        world.vehicles()[0].pose.position.x - x,
        12. * ramp - 8. * ramp * ramp / 6. + after * after / 16.,
    );
    near(step.stop_time_s.unwrap(), ramp + after / 8.);
}

#[test]
fn required_deceleration_is_not_the_executed_deceleration() {
    let mut world = experiment(4.75, ideal());
    world.step(0.1).unwrap();
    let step = world.vehicles()[0]
        .longitudinal_step
        .unwrap()
        .native
        .unwrap();
    near(step.required_decel_mps2.unwrap(), 18.);
    near(step.requested_decel_mps2, 9.);
    near(step.applied_decel_mps2, 8.);
}

#[test]
fn blind_driver_crosses_red_line_without_a_phantom_collision() {
    let mut network = road();
    let lane = &mut network.driving_lanes[0];
    lane.signal_group = Some(SignalGroup::EastWest);
    lane.signal_junction_id = Some(1);
    let length = lane.length;
    let mut config = ideal();
    config.perception.range_m = 0.1;
    let mut world = OpenWorldTraffic::new_at_cruise(
        network,
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 1,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            native: config,
            cruise_speed_mps: 12.,
            heterogeneity: 0.,
            ..Default::default()
        },
        42,
    )
    .unwrap();
    world.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
    let mut seen = world.clone();
    seen.set_native_config(None, ideal()).unwrap();
    let mut crossed = false;
    for _ in 0..200 {
        world.step(0.1).unwrap();
        seen.step(0.1).unwrap();
        let car = &world.vehicles()[0];
        let step = car.longitudinal_step.unwrap();
        assert!(step.stop_reason.is_none());
        assert!(world.native_impacts().is_empty());
        if step.native.unwrap().crossed_stop_line {
            near(car.speed, 12.);
            assert!(car.s_along_lane > length - 1.5);
            assert!(seen.vehicles()[0].s_along_lane < length - 1.5);
            assert!(seen.vehicles()[0].speed < car.speed);
            crossed = true;
            break;
        }
    }
    assert!(crossed);
}

#[test]
fn removing_a_blocking_hazard_releases_its_stop() {
    let mut world = experiment(4., ideal());
    run(&mut world, 0.05);
    assert!(world.ego_contact_active());
    world.clear_road_hazards();
    assert!(!world.ego_contact_active());
    for _ in 0..5 {
        world.step(0.05).unwrap();
    }
    assert!(world.vehicles()[0].speed > 0.0);
    assert!(world.native_impacts().is_empty());
}

#[test]
fn clearance_can_be_lost_without_contact() {
    let mut world = experiment(9.25, ideal());
    let x = world.vehicles()[0].pose.position.x;
    let step = run(&mut world, 0.02);
    assert!(step.available_distance_m.unwrap() <= 0.0);
    assert!(step.required_decel_mps2.is_none());
    near(world.vehicles()[0].pose.position.x - x, 9.);
    assert!(world.native_impacts().is_empty());
}
