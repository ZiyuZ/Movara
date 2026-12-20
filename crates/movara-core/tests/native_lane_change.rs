use movara_core::*;

fn highway(count: usize, first_lane: i32, perception: PerceptionConfig) -> World {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="1" length="300" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="300"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
    <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes></road></OpenDRIVE>"#;
    let mut net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 2.).unwrap();
    for lane in &mut net.driving_lanes {
        lane.speed_limit = if lane.key.lane_id == -2 { 8. } else { 24. };
        if lane.key.lane_id == first_lane {
            net.entry_lanes = vec![lane.index];
        }
    }
    let config = WorldConfig {
        target_vehicle_count: count,
        target_cyclist_count: Some(0),
        target_pedestrian_count: Some(0),
        cruise_speed_mps: 24.,
        min_spawn_clearance_m: 40.,
        heterogeneity: 0.,
        traffic_model: TrafficModelPreset::MovaraNative,
        native_driver: NativeDriverConfig {
            perception,
            ..Default::default()
        },
        ..Default::default()
    };
    World::new_at_cruise(net, config, 42).unwrap()
}

#[test]
fn delayed_sample_allows_a_clear_merge_with_partial_rear_coverage() {
    for fov_rad in [std::f64::consts::TAU, 350_f64.to_radians()] {
        let mut world = highway(
            1,
            -2,
            PerceptionConfig {
                reaction_delay_s: 0.3,
                sample_period_s: 0.5,
                fov_rad,
                ..Default::default()
            },
        );
        let lane = world.vehicles()[0].lane_index;
        for _ in 0..3 {
            world.step(0.1).unwrap();
            assert!(world.vehicles()[0].lane_change.is_none());
        }
        world.step(0.1).unwrap();
        let car = &world.vehicles()[0];
        assert!(car.lane_change.is_some() && car.left_blinker);
        assert_eq!(
            car.longitudinal_step
                .unwrap()
                .native_driver
                .unwrap()
                .observation_time_s,
            Some(0.)
        );
        for _ in 0..35 {
            world.step(0.1).unwrap();
            assert!(world.impacts().is_empty());
        }
        assert_ne!(world.vehicles()[0].lane_index, lane);
    }
}

#[test]
fn insufficient_coverage_and_old_frames_are_not_clearance() {
    for perception in [
        PerceptionConfig {
            fov_rad: std::f64::consts::PI,
            ..Default::default()
        },
        PerceptionConfig {
            range_m: 10.,
            ..Default::default()
        },
        PerceptionConfig {
            reaction_delay_s: 1.5,
            ..Default::default()
        },
    ] {
        let mut world = highway(1, -2, perception);
        for _ in 0..22 {
            world.step(0.1).unwrap();
            assert!(world.vehicles()[0].lane_change.is_none());
        }
    }
}

#[test]
fn closing_follower_prevents_a_merge_on_delayed_observations() {
    let mut world = highway(
        3,
        -2,
        PerceptionConfig {
            reaction_delay_s: 0.3,
            ..Default::default()
        },
    );
    let cars = world.vehicles();
    let rear = cars[1].id;
    let subject = cars[2].id;
    assert_eq!(cars[2].s_along_lane - cars[1].s_along_lane, 40.);
    assert_eq!(cars[1].speed - cars[2].speed, 16.);
    for _ in 0..15 {
        world.step(0.1).unwrap();
        assert!(world.vehicles()[2].lane_change.is_none());
    }
    assert!(
        world
            .native_driver_observations(subject)
            .unwrap()
            .iter()
            .any(|r| r.id == rear && r.available)
    );
}

#[test]
fn rear_occlusion_clears_only_after_the_next_sample_arrives() {
    let mut world = highway(
        2,
        -1,
        PerceptionConfig {
            reaction_delay_s: 0.3,
            ..Default::default()
        },
    );
    world
        .set_ego_control_mode(
            world.ego_entity_id().unwrap(),
            movara_core::ControlMode::ExternalPhysics,
        )
        .unwrap();
    let mut pose = world.vehicles()[1].pose;
    pose.position.x -= 8.;
    world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
    world.step(0.1).unwrap();
    pose.position.y -= 8.;
    for _ in 0..3 {
        world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
        world.step(0.1).unwrap();
        assert!(world.vehicles()[1].lane_change.is_none());
    }
    world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
    world.step(0.1).unwrap();
    assert!(world.vehicles()[1].lane_change.is_some());
}
