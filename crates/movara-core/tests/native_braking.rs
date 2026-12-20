use movara_core::*;

fn road() -> RoadNetwork {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="1" length="200" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="200"><line/></geometry></planView>
    <lanes><laneSection s="0"><right><lane id="-1" type="driving">
    <width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="12" unit="m/s"/>
    </lane></right></laneSection></lanes></road></OpenDRIVE>"#;
    RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 2.0).unwrap()
}

fn experiment(gap: f64, native_driver: NativeDriverConfig) -> World {
    let config = WorldConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(0),
        target_pedestrian_count: Some(0),
        cruise_speed_mps: 12.,
        heterogeneity: 0.,
        traffic_model: TrafficModelPreset::MovaraNative,
        native_driver,
        ..Default::default()
    };
    let mut world = World::new_at_cruise(road(), config, 42).unwrap();
    let kind = HazardKind::Debris;
    world
        .spawn_hazard_ahead_of_ego(kind, gap + 0.5 * config.vehicle_length + 0.55)
        .unwrap();
    assert_eq!(world.hazards()[0].length, 1.1);
    assert_eq!(world.vehicles()[0].speed, 12.);
    world
}

fn ideal() -> NativeDriverConfig {
    NativeDriverConfig {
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

fn run(world: &mut World, dt: f64) -> NativeDriverStep {
    for _ in 0..(4.0 / dt) as usize {
        world.step(dt).unwrap();
        let car = &world.vehicles()[0];
        let step = car.longitudinal_step.unwrap();
        let physical = step.native_driver.unwrap();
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
            let row = world.native_driver_observations(id).unwrap()[0];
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
                assert!(world.impacts().is_empty());
                continue;
            }
            let hit = &world.impacts()[0];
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
            assert!(world.impacts().is_empty());
            assert_eq!(world.vehicles()[0].pose, before);
            assert!(matches!(
                world.entity_snapshots()[0].motion_status,
                MotionStatus::AccidentStopped { .. }
            ));
        }
    }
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
        .native_driver
        .unwrap();
    near(step.required_decel_mps2.unwrap(), 18.);
    near(step.requested_decel_mps2, 9.);
    near(step.applied_decel_mps2, 8.);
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
            assert!((-0.8..=1e-6).contains(&lateral));
            if (v.pose.position.x - pos.x).abs() < 0.5 {
                assert!(lateral < -0.18, "insufficient lateral clearance {lateral}");
                clearance = true;
            }
            assert!(world.impacts().is_empty());
        }
        assert!(clearance);
        near(world.vehicles()[0].pose.position.y, origin.y);
    }
}
