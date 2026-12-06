use movara_core::{
    Command, ControlMode, CoreError, DomainEvent, EntityId, EntityKind, EnvironmentState,
    HazardKind, MotionStatus, OpenWorldTraffic, Pose3, Precipitation, RoadNetwork, Simulation,
    SimulationConfig, TrafficFlowConfig, Vec3, VehicleSpawnSpec, parse_xodr,
};

#[test]
fn continuous_environment_validates_and_derives_grip() {
    assert_eq!(EnvironmentState::clear().cloud_cover, 0.15);
    assert_eq!(EnvironmentState::fog().cloud_cover, 0.65);
    assert_eq!(EnvironmentState::rain().cloud_cover, 0.85);
    assert_eq!(EnvironmentState::snow().cloud_cover, 0.90);
    let build = |clouds, wetness, snow| {
        EnvironmentState::from_params(
            28.0,
            -45.0,
            Precipitation::Rain { intensity: 0.4 },
            400.0,
            clouds,
            wetness,
            snow,
        )
    };
    let wet = build(0.6, 0.5, 0.1).expect("wet environment");
    let snowy = build(0.6, 0.5, 0.7).expect("snowy environment");
    assert!((wet.global_friction_scale - 0.84).abs() < 1e-12);
    assert!((snowy.global_friction_scale - 0.594).abs() < 1e-12);
    for (clouds, wetness, snow) in [
        (1.01, 0.5, 0.7),
        (f64::NAN, 0.5, 0.7),
        (0.6, -0.01, 0.7),
        (0.6, 0.5, 1.2),
    ] {
        assert!(build(clouds, wetness, snow).is_err());
    }
    assert!(Precipitation::from_weather("Clear", f64::INFINITY).is_err());
}

#[test]
fn sandstorm_preset_and_continuous_grip() {
    let preset = EnvironmentState::sandstorm();
    assert_eq!(
        EnvironmentState::from_presets("Sandstorm", "Noon").unwrap(),
        preset
    );
    assert_eq!(
        preset.precipitation,
        Precipitation::Sandstorm { intensity: 0.85 }
    );
    assert_eq!(preset.fog_visibility_m, 85.0);
    assert_eq!(preset.cloud_cover, 0.85);
    assert_eq!(preset.sand_cover, 0.75);
    assert_eq!(preset.global_friction_scale, 0.60);
    assert_eq!(EnvironmentState::clear().sand_cover, 0.0);

    let precipitation = Precipitation::from_weather("Sandstorm", 0.5).unwrap();
    let continuous = |weather, wet, snow| {
        EnvironmentState::from_params(15.0, 160.0, weather, 100.0, 0.85, wet, snow)
    };
    for (wet, snow, grip) in [(0.25, 0.1, 0.83), (1.0, 0.1, 0.68), (1.0, 1.0, 0.42)] {
        let state = continuous(precipitation, wet, snow).unwrap();
        assert_eq!(state.precipitation, precipitation);
        assert!((state.sand_cover - 0.425).abs() < 1e-12);
        assert!((state.effective_friction_at(Vec3::ZERO, &[]) - grip).abs() < 1e-12);
    }
    let state = continuous(precipitation, 1.0, 0.1).unwrap();
    let explicit = state.with_sand_cover(1.0).unwrap();
    assert_eq!(explicit.sand_cover, 1.0);
    assert!((explicit.global_friction_scale - 0.60).abs() < 1e-12);
    assert_eq!(state.with_sand_cover(0.0).unwrap().sand_cover, 0.0);
    assert!(continuous(Precipitation::Sandstorm { intensity: 1.01 }, 0.0, 0.0).is_err());
    assert!(Precipitation::from_weather("Sandstorm", f64::NAN).is_err());
    let mut traffic = road_traffic();
    traffic.set_environment(preset).unwrap();
    for sand_cover in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            state.with_sand_cover(sand_cover),
            Err(CoreError::InvalidParameter { field, .. }) if field == "sand_cover"
        ));
        assert!(
            traffic
                .set_environment(EnvironmentState {
                    sand_cover,
                    ..preset
                })
                .is_err()
        );
        assert_eq!(*traffic.environment(), preset);
    }
}

#[test]
fn night_preset_combines_with_weather() {
    let night = EnvironmentState::night();
    assert_eq!(
        (night.sun_elevation_deg, night.sun_azimuth_deg),
        (-12.0, 160.0)
    );
    assert_eq!((night.cloud_cover, night.fog_visibility_m), (0.25, 1200.0));
    assert_eq!(
        EnvironmentState::from_presets("Clear", "Night").unwrap(),
        night
    );
    assert_eq!(
        EnvironmentState::from_presets("Rain", "Night").unwrap(),
        EnvironmentState {
            sun_elevation_deg: night.sun_elevation_deg,
            sun_azimuth_deg: night.sun_azimuth_deg,
            ..EnvironmentState::rain()
        }
    );
}

#[test]
fn opendrive_brakes_for_light_debris_and_cargo_but_crosses_potholes() {
    for kind in [
        HazardKind::Cone,
        HazardKind::Debris,
        HazardKind::FallenCargo,
    ] {
        let mut traffic = road_traffic();
        let start = traffic.vehicles()[0].pose.position;
        assert!(traffic.spawn_hazard_ahead_of_ego(kind, 2.0).is_err());
        assert!(
            traffic
                .spawn_road_hazard(kind, Vec3::new(1.0, 0.0, f64::NAN), 0.0)
                .is_err()
        );
        assert!(traffic.hazards().is_empty());
        let bump = traffic
            .spawn_hazard_ahead_of_ego(HazardKind::Pothole, 8.0)
            .unwrap();
        let id = traffic.spawn_hazard_ahead_of_ego(kind, 29.0).unwrap();
        let blocker = &traffic.hazards()[1];
        assert!(id > bump && traffic.vehicles().iter().all(|vehicle| vehicle.id != id));
        assert_eq!(
            (blocker.length, blocker.width, blocker.height),
            kind.dimensions()
        );
        assert_eq!(blocker.pose.position.x, start.x + 29.0);
        let hazard_x = blocker.pose.position.x;

        let mut braked_while_moving = false;
        for _ in 0..400 {
            traffic.step(0.05).unwrap();
            let vehicle = &traffic.vehicles()[0];
            braked_while_moving |= vehicle.brake_light && vehicle.speed > 0.5;
        }
        let stopped = &traffic.vehicles()[0];
        assert!(braked_while_moving);
        assert!(
            stopped.pose.position.x > start.x + 8.0,
            "pothole must not block"
        );
        assert!(stopped.pose.position.x + 2.2 + kind.dimensions().0 * 0.5 < hazard_x);
        assert!(stopped.speed < 0.05 && stopped.brake_light);
        let stopped_speed = stopped.speed;
        assert!(!traffic.ego_contact());
        traffic.clear_road_hazards();
        assert!(traffic.hazards().is_empty());
        traffic.step(0.05).unwrap();
        let first_speed_gain = traffic.vehicles()[0].speed - stopped_speed;
        assert!(first_speed_gain > 0.0 && first_speed_gain <= 2.4 * 0.05 * 0.05 + 1e-9);
        for _ in 1..6 {
            traffic.step(0.05).unwrap();
        }
        assert!(traffic.vehicles()[0].speed > 0.05);
        assert!(traffic.spawn_hazard_ahead_of_ego(kind, 10.0).unwrap() > id);
    }
}

#[test]
fn opendrive_external_ego_locks_only_for_same_level_cargo() {
    let mut traffic = road_traffic();
    traffic.set_ego_external_physics(true).unwrap();
    let pose = traffic.vehicles()[0].pose;
    for kind in [HazardKind::Cone, HazardKind::Debris, HazardKind::Pothole] {
        traffic
            .spawn_road_hazard(kind, pose.position, pose.yaw)
            .unwrap();
    }
    let above = Vec3::new(pose.position.x, pose.position.y, pose.position.z + 5.0);
    let cargo = traffic
        .spawn_road_hazard(HazardKind::FallenCargo, above, pose.yaw)
        .unwrap();
    traffic.step(0.02).unwrap();
    assert_eq!(traffic.ego_contact_other_id(), None);
    let past_debris = Pose3 {
        position: Vec3::new(pose.position.x + 8.0, pose.position.y, pose.position.z),
        ..pose
    };
    traffic
        .sync_ego_pose(past_debris, Vec3::new(8.0, 0.0, 0.0))
        .unwrap();
    traffic.step(0.02).unwrap();
    assert_eq!(traffic.vehicles()[0].pose, past_debris);
    assert!(!traffic.ego_contact());
    traffic
        .sync_ego_pose(
            Pose3 {
                position: above,
                ..pose
            },
            Vec3::ZERO,
        )
        .unwrap();
    traffic.step(0.02).unwrap();
    assert_eq!(traffic.ego_contact_other_id(), Some(cargo));
    assert_eq!(
        traffic.ego_contact_record().unwrap().contact_point,
        Some(above)
    );
    traffic.clear_road_hazards();
    assert!(!traffic.ego_contact());
}

#[test]
fn local_external_ego_sweeps_into_cargo_and_can_clear_it() {
    let mut world = Simulation::new_empty(SimulationConfig::default()).unwrap();
    let hazard = world
        .spawn_road_hazard(HazardKind::FallenCargo, Vec3::ZERO, 0.0)
        .unwrap();
    let ego = world
        .spawn_vehicle(vehicle(
            EntityKind::EgoVehicle,
            ControlMode::ExternalPhysics,
            Vec3::new(-10.0, 0.0, 5.0),
        ))
        .unwrap();
    assert_ne!(ego.0, hazard);
    let sync = |x, z| Command::SyncExternalPose {
        entity_id: ego,
        pose: Pose3 {
            position: Vec3::new(x, 0.0, z),
            ..Pose3::default()
        },
        linear_velocity: Vec3::ZERO,
        angular_velocity: Vec3::ZERO,
    };
    for (x, z) in [(10.0, 5.0), (10.0, 0.0)] {
        world.submit_command(sync(x, z)).unwrap();
        world.step().unwrap();
        assert!(world.snapshot().active_contacts.is_empty());
    }
    world.submit_command(sync(-10.0, 0.0)).unwrap();
    let step = world.step_with_dt(0.4).unwrap();
    assert!(step.events.iter().any(|event| matches!(
        event,
        DomainEvent::ContactStarted { first, second, time_in_step, .. }
            if *first == EntityId(hazard) && *second == ego && (0.0..0.4).contains(time_in_step)
    )));
    let snapshot = world.snapshot();
    assert_eq!(snapshot.hazards[0].id, hazard);
    assert!(matches!(
        snapshot.entities[0].motion_status,
        MotionStatus::AccidentStopped { .. }
    ));
    world.clear_road_hazards();
    let cleared = world.snapshot();
    assert!(cleared.active_contacts.is_empty() && cleared.hazards.is_empty());
    assert_eq!(cleared.entities[0].motion_status, MotionStatus::Active);
    assert!(world.step().unwrap().events.iter().any(|event| matches!(
        event, DomainEvent::ContactEnded { first, second, .. } if *first == EntityId(hazard) && *second == ego
    )));
}

#[test]
fn local_external_ego_remains_active_after_sweeping_through_light_debris() {
    let mut world = Simulation::new_empty(SimulationConfig::default()).unwrap();
    let ego = world
        .spawn_vehicle(vehicle(
            EntityKind::EgoVehicle,
            ControlMode::ExternalPhysics,
            Vec3::new(-10.0, 0.0, 0.0),
        ))
        .unwrap();
    world
        .spawn_road_hazard(HazardKind::Cone, Vec3::new(-2.0, 0.0, 0.0), 0.0)
        .unwrap();
    world
        .spawn_road_hazard(HazardKind::Debris, Vec3::new(2.0, 0.0, 0.0), 0.0)
        .unwrap();
    let destination = Pose3::planar(10.0, 0.0, 0.0);
    world
        .submit_command(Command::SyncExternalPose {
            entity_id: ego,
            pose: destination,
            linear_velocity: Vec3::new(50.0, 0.0, 0.0),
            angular_velocity: Vec3::ZERO,
        })
        .unwrap();
    let step = world.step_with_dt(0.4).unwrap();
    assert!(
        !step
            .events
            .iter()
            .any(|event| matches!(event, DomainEvent::ContactStarted { .. }))
    );
    let snapshot = world.snapshot();
    assert!(snapshot.active_contacts.is_empty());
    assert_eq!(snapshot.entities[0].motion_status, MotionStatus::Active);
    assert_eq!(snapshot.entities[0].pose, destination);
}

#[test]
fn local_automatic_traffic_stops_for_a_cone() {
    let mut world = Simulation::new_empty(SimulationConfig::default()).unwrap();
    world
        .spawn_vehicle(vehicle(
            EntityKind::BackgroundVehicle,
            ControlMode::CoreRuleCruise,
            Vec3::ZERO,
        ))
        .unwrap();
    world
        .spawn_road_hazard(HazardKind::Cone, Vec3::new(30.0, 0.0, 0.0), 0.0)
        .unwrap();
    for _ in 0..400 {
        world.step().unwrap();
    }
    let stopped = world.snapshot().entities[0];
    assert!(stopped.speed < 0.2 && stopped.brake_light, "{stopped:?}");
    assert!(stopped.pose.position.x + 2.2 + 0.275 < 30.0, "{stopped:?}");
}

fn road_traffic() -> OpenWorldTraffic {
    let map = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="80" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes></road></OpenDRIVE>"#,
    )
    .unwrap();
    let road = RoadNetwork::from_opendrive(&map, 2.5).unwrap();
    OpenWorldTraffic::new(
        road,
        TrafficFlowConfig {
            target_vehicle_count: 1,
            ..Default::default()
        },
        42,
    )
    .unwrap()
}

fn vehicle(kind: EntityKind, control_mode: ControlMode, position: Vec3) -> VehicleSpawnSpec {
    VehicleSpawnSpec {
        kind,
        control_mode,
        pose: Pose3 {
            position,
            ..Pose3::default()
        },
        initial_speed: 0.0,
        initial_steering_angle: 0.0,
        length: 4.4,
        width: 1.9,
        height: 1.5,
        params: Default::default(),
        lane_id: None,
    }
}
