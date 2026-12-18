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

// Exercise the period *after* the first stop and changes during active braking.
#[test]
fn live_brake_tuning_preserves_observations_and_ongoing_braking() {
    let dt = 0.02;
    let mut config = ideal();
    config.perception.reaction_delay_s = 0.2;
    config.perception.sample_period_s = 0.04;
    let mut baseline = experiment(12., config);
    let mut fleet = baseline.clone();
    let mut single = baseline.clone();
    let id = baseline.vehicles()[0].id;
    for tick in 0..120 {
        if tick == 13 {
            let mut tuned = config;
            tuned.braking.tire_mu_dry = 1.01; // mechanical limit unchanged
            fleet.set_native_config(None, tuned).unwrap();
            single.set_native_config(Some(id), tuned).unwrap();
        }
        if tick == 22 {
            single.set_native_config(None, config).unwrap();
        }
        baseline.step(dt).unwrap();
        for world in [&mut fleet, &mut single] {
            world.step(dt).unwrap();
            assert_eq!(
                world.native_observations(id).unwrap(),
                baseline.native_observations(id).unwrap(),
                "tick {tick}"
            );
            assert_eq!(
                world.vehicles()[0].longitudinal_step,
                baseline.vehicles()[0].longitudinal_step,
                "tick {tick}"
            );
            assert_eq!(world.vehicles()[0].pose, baseline.vehicles()[0].pose);
            assert!(world.native_impacts().is_empty());
        }
    }
}

#[test]
fn stopped_driver_waits_for_the_same_obstruction_then_restarts() {
    for response in [0.0, 0.16] {
        let mut config = ideal();
        config.braking.brake_response_time_s = response;
        let mut world = experiment(12., config);
        run(&mut world, 0.02);
        let position = world.vehicles()[0].pose;
        for _ in 0..500 {
            world.step(0.02).unwrap();
            let car = &world.vehicles()[0];
            assert_eq!(car.pose, position);
            assert_eq!(car.speed, 0.);
            assert!(car.brake_light);
        }
        world.clear_road_hazards();
        for _ in 0..30 {
            world.step(0.02).unwrap();
        }
        assert!(world.vehicles()[0].pose.position.x > position.position.x);
        assert!(!world.vehicles()[0].brake_light);
    }
}

#[test]
fn new_obstacle_after_an_unrelated_brake_has_its_own_reaction_time() {
    let mut world = experiment(100., ideal());
    world.clear_road_hazards();
    let car = world.vehicles()[0].id;
    world
        .step_with_actions(
            0.02,
            &[AgentAction {
                vehicle_id: car,
                acceleration_mps2: -0.5,
                next_lane_index: None,
            }],
        )
        .unwrap();
    for _ in 1..100 {
        world.step(0.02).unwrap();
    }
    world
        .spawn_hazard_ahead_of_ego(HazardKind::Debris, 14.75)
        .unwrap();
    world.step(0.02).unwrap();
    let step = world.vehicles()[0]
        .longitudinal_step
        .unwrap()
        .native
        .unwrap();
    near(step.first_brake_request_s.unwrap(), 2.);
    near(step.brake_start_s.unwrap(), 2.);
}

#[test]
fn episode_ids_follow_targets_and_do_not_survive_a_new_hazard() {
    let mut w = experiment(12., ideal());
    let id = w.hazards()[0].id;
    let stop = run(&mut w, 0.02);
    assert_eq!(stop.brake_target_id, Some(id));
    assert_eq!(stop.brake_episode_id, Some(1));
    w.step(0.02).unwrap();
    let held = w.vehicles()[0].longitudinal_step.unwrap().native.unwrap();
    assert!(held.holding_stop);
    assert_eq!(held.stop_time_s, stop.stop_time_s);
    w.clear_road_hazards();
    w.spawn_hazard_ahead_of_ego(HazardKind::Debris, 35.)
        .unwrap();
    w.step(0.02).unwrap();
    let departing = w.vehicles()[0].longitudinal_step.unwrap().native.unwrap();
    assert!(!departing.holding_stop);
    assert_eq!(departing.brake_episode_id, None);
    assert!(w.vehicles()[0].speed > 0.);
}

#[test]
fn same_maximum_brake_prediction_and_execution_across_response_times() {
    for response in [0.0, 0.04, 0.16] {
        let mut cfg = ideal();
        cfg.braking.brake_response_time_s = response;
        let mut w = experiment(12., cfg);
        let start = w.vehicles()[0].pose.position.x;
        w.step(0.02).unwrap();
        let first = w.vehicles()[0].longitudinal_step.unwrap().native.unwrap();
        run(&mut w, 0.02);
        near(
            first.estimated_stop_distance_m.unwrap(),
            w.vehicles()[0].pose.position.x - start,
        );
    }
}

#[test]
fn real_signal_marker_controls_perception_without_an_invisible_fallback() {
    // An elevated off-axis marker on this approach. The historical virtual
    // point is straight ahead and must not leak a colour into a narrow FOV.
    let mut network = road();
    let lane = &mut network.driving_lanes[0];
    lane.signal_group = Some(SignalGroup::EastWest);
    lane.signal_junction_id = Some(1);
    let length = lane.length;
    network.signals.push(SignalMarker3D {
        stop_line: false,
        id: "light".into(),
        name: "".into(),
        position: Vec3::new(length - 6., 8., 4.),
        heading: 0.,
        dynamic: true,
        sign: None,
        conditional: None,
        lane_indices: vec![0],
        road_s: length - 6.,
        references: vec![],
        z_offset: 4.,
        signal_group: Some(SignalGroup::EastWest),
    });
    for (fov, expected) in [(0.05, false), (1., true)] {
        let mut native = ideal();
        native.perception.fov_rad = fov;
        native.perception.range_m = 250.;
        let mut world = OpenWorldTraffic::new_at_cruise(
            network.clone(),
            TrafficFlowConfig {
                native,
                traffic_model: TrafficModelPreset::MovaraNative,
                target_vehicle_count: 1,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap();
        world.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
        world.step(0.02).unwrap();
        assert_eq!(
            world.vehicles()[0]
                .longitudinal_step
                .unwrap()
                .stop_reason
                .is_some(),
            expected
        );
    }
}

#[test]
fn sustained_external_braking_is_one_episode_even_when_a_stop_becomes_infeasible() {
    let mut cfg = ideal();
    cfg.braking.max_brake_force_n = 7500.;
    let mut w = experiment(12., cfg);
    let applied = AgentAction {
        vehicle_id: w.vehicles()[0].id,
        acceleration_mps2: -9.,
        next_lane_index: None,
    };
    for _ in 0..30 {
        w.step_with_actions(0.1, &[applied]).unwrap();
        let step = w.vehicles()[0].longitudinal_step.unwrap().native.unwrap();
        assert_eq!(step.brake_episode_id, Some(1));
        assert_eq!(step.first_brake_request_s, Some(0.));
        assert_eq!(step.brake_start_s, Some(0.));
        if !w.native_impacts().is_empty() {
            return;
        }
    }
    panic!("expected a collision with the original hazard");
}

#[test]
fn delayed_driver_keeps_the_sampled_ego_across_a_control_handoff() {
    let mut world = OpenWorldTraffic::new_at_cruise(
        road(),
        TrafficFlowConfig {
            target_vehicle_count: 2,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            traffic_model: TrafficModelPreset::MovaraNative,
            cruise_speed_mps: 12.,
            heterogeneity: 0.,
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let follower = &world.vehicles()[1];
    let id = follower.id;
    let mut pose = follower.pose;
    pose.position.x += 19.;
    let mut config = ideal();
    config.perception.reaction_delay_s = 0.2;
    world.set_native_config(Some(id), config).unwrap();
    world.set_ego_external_physics(true).unwrap();
    world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
    world.step(0.1).unwrap();
    world.set_ego_external_physics(false).unwrap();
    world.step(0.1).unwrap();
    world.step(0.1).unwrap();
    let step = world.vehicles()[1].longitudinal_step.unwrap();
    assert_eq!(step.native.unwrap().observation_time_s, Some(0.));
    assert_eq!(
        step.stop_reason,
        Some(road_network::StopReason::ExternalEgo)
    );
    assert_eq!(
        step.native.unwrap().brake_target_id,
        Some(world.vehicles()[0].id)
    );
    world.step(0.1).unwrap();
    let next = world.vehicles()[1].longitudinal_step.unwrap();
    assert_eq!(next.leader_id, Some(world.vehicles()[0].id));
    assert_ne!(
        next.stop_reason,
        Some(road_network::StopReason::ExternalEgo)
    );
}

#[test]
fn an_external_controller_can_hold_and_release_a_stopped_vehicle() {
    let mut world = experiment(100., ideal());
    world.clear_road_hazards();
    let action = AgentAction {
        vehicle_id: world.vehicles()[0].id,
        acceleration_mps2: -8.,
        next_lane_index: None,
    };
    for i in 0..40 {
        world.step_with_actions(0.1, &[action]).unwrap();
        let step = world.vehicles()[0]
            .longitudinal_step
            .unwrap()
            .native
            .unwrap();
        assert_eq!(step.brake_episode_id, Some(1));
        assert_eq!(step.brake_start_s, Some(0.0));
        if i >= 16 {
            assert!(step.holding_stop);
            near(step.stop_time_s.unwrap(), 1.5);
            assert_eq!(step.applied_decel_mps2, 0.);
        }
    }
    world.step(0.1).unwrap();
    let car = &world.vehicles()[0];
    assert!(car.speed > 0.);
    let step = car.longitudinal_step.unwrap().native.unwrap();
    assert!(!step.holding_stop);
    assert_eq!(step.brake_episode_id, None);
}

#[test]
fn brake_ids_and_single_car_tuning_survive_policy_changes_without_old_decisions() {
    let mut world = experiment(100., ideal());
    world.clear_road_hazards();
    let id = world.vehicles()[0].id;
    let mut vehicle = ideal();
    vehicle.braking.mass_kg = 1830.;
    world.set_native_config(Some(id), vehicle).unwrap();
    let brake = AgentAction {
        vehicle_id: id,
        acceleration_mps2: -3.,
        next_lane_index: None,
    };
    for i in 1..=3 {
        assert_eq!(world.native_config(Some(id)).unwrap(), vehicle);
        world.step_with_actions(0.1, &[brake]).unwrap();
        let step = world.vehicles()[0]
            .longitudinal_step
            .unwrap()
            .native
            .unwrap();
        assert_eq!(step.brake_episode_id, Some(i));
        near(step.first_brake_request_s.unwrap(), (i - 1) as f64 * 0.1);
        if i == 1 {
            world.set_traffic_model(TrafficModelPreset::Krauss);
            world.set_traffic_model(TrafficModelPreset::MovaraNative);
        } else if i == 2 {
            let pose = world.vehicles()[0].pose;
            world.set_ego_external_physics(true).unwrap();
            world.sync_ego_pose(pose, Vec3::new(10., 0., 0.)).unwrap();
            world.set_ego_external_physics(false).unwrap();
        }
    }
}

#[test]
fn native_vehicle_can_give_a_roadside_cone_space_without_leaving_its_lane() {
    for side in [-1., 1.] {
        let mut world = experiment(25., ideal());
        world.clear_road_hazards();
        let origin = world.vehicles()[0].pose.position;
        let mut pos = origin;
        pos.x += 26.;
        pos.y += side * 1.37;
        world.spawn_road_hazard(HazardKind::Cone, pos, 0.).unwrap();
        let mut clearance = false;
        for _ in 0..250 {
            world.step(0.02).unwrap();
            let v = &world.vehicles()[0];
            let lateral = (v.pose.position.y - origin.y) * side;
            assert!(lateral <= 1e-6 && lateral >= -0.8);
            if (v.pose.position.x - pos.x).abs() < 0.5 {
                assert!(lateral < -0.18, "insufficient lateral clearance {lateral}");
                clearance = true;
            }
            assert!(world.native_impacts().is_empty());
        }
        assert!(clearance);
        near(world.vehicles()[0].pose.position.y, origin.y);
    }
}

#[test]
fn update_the_return_path_for_a_second_obstacle_without_a_steering_jump() {
    for side in [-1., 1.] {
        let mut world = experiment(25., ideal());
        world.clear_road_hazards();
        let origin = world.vehicles()[0].pose.position;
        let cone = |x, y| Vec3::new(origin.x + x, origin.y + y, origin.z);
        world
            .spawn_road_hazard(HazardKind::Cone, cone(26., 1.37), 0.)
            .unwrap();
        let mut cleared = [false; 2];
        for tick in 0..390 {
            let prev = world.vehicles()[0].pose;
            if tick == 80 {
                assert!(prev.position.y < origin.y - 0.18);
                world
                    .spawn_road_hazard(HazardKind::Cone, cone(49., side * 1.31), 0.)
                    .unwrap();
            }
            world.step(0.02).unwrap();
            let v = &world.vehicles()[0];
            let y = v.pose.position.y - origin.y;
            let x = v.pose.position.x - origin.x;
            assert!(
                (v.pose.yaw - prev.yaw).abs() < 0.01 && y.abs() < 0.8,
                "{tick} {x} {y}"
            );
            assert!(world.native_impacts().is_empty());
            for (i, (station, sign)) in [(26., 1.), (49., side)].into_iter().enumerate() {
                if (x - station).abs() < 0.2 {
                    assert!(y * sign < -0.18, "{i} {x} {y} {side}");
                    cleared[i] = true;
                }
            }
        }
        assert_eq!(cleared, [true, true]);
        near(world.vehicles()[0].pose.position.y, origin.y);
    }
}

#[test]
fn a_blocked_return_requires_braking_and_the_stopped_car_cannot_slide() {
    let mut world = experiment(25., ideal());
    world.clear_road_hazards();
    let origin = world.vehicles()[0].pose.position;
    let mut cone = origin;
    cone.x += 26.;
    cone.y += 1.37;
    world.spawn_road_hazard(HazardKind::Cone, cone, 0.).unwrap();
    for _ in 0..65 {
        world.step(0.02).unwrap();
    }
    assert!(world.vehicles()[0].pose.position.y < origin.y - 0.18);
    let mut cargo = origin;
    cargo.x += 42.;
    let id = world
        .spawn_road_hazard(HazardKind::FallenCargo, cargo, 0.)
        .unwrap();
    let mut held = None;
    for _ in 0..350 {
        world.step(0.02).unwrap();
        let v = &world.vehicles()[0];
        assert!(world.native_impacts().is_empty());
        if v.speed == 0. {
            assert_eq!(v.longitudinal_step.unwrap().stop_id, Some(id));
            assert!(v.pose.position.x < cargo.x - 3.);
            assert_eq!(v.pose, *held.get_or_insert(v.pose));
        }
    }
    assert!(held.is_some());
    world.clear_road_hazards();
    for _ in 0..350 {
        world.step(0.02).unwrap();
    }
    assert!(world.vehicles()[0].pose.position.x > cargo.x + 5.);
    near(world.vehicles()[0].pose.position.y, origin.y);
}
