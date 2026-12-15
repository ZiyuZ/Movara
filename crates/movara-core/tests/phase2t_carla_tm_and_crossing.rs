use movara_core::contact::footprints_overlap;
use movara_core::{
    JunctionSignalOverride, JunctionTiming, OpenWorldTraffic, PedestrianBehaviorState, Pose3,
    RoadNetwork, SignalColor, SignalGroup, TrafficFlowConfig, TrafficModelPreset, Vec3, parse_xodr,
};

const DT: f64 = 0.02;

fn network(sidewalks: bool, signal: bool) -> RoadNetwork {
    RoadNetwork::from_layout(&layout(sidewalks, signal), 2.).unwrap()
}

fn layout(sidewalks: bool, signal: bool) -> movara_core::RoadLayout {
    let width = r#"<width sOffset="0" a="2.5" b="0" c="0" d="0"/>"#;
    let left = if sidewalks {
        format!(r#"<left><lane id="1" type="sidewalk">{width}</lane></left>"#)
    } else {
        String::new()
    };
    let right = if sidewalks {
        format!(r#"<lane id="-2" type="sidewalk">{width}</lane>"#)
    } else {
        String::new()
    };
    let signal = if signal {
        r#"<signals><signal id="1" dynamic="yes" s="178" t="0" zOffset="0"
            orientation="+" type="1000001"/></signals>"#
    } else {
        ""
    };
    let xml = format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="180" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="180"><line/></geometry></planView>
        <lanes><laneSection s="0">{left}<right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane>{right}</right></laneSection></lanes>{signal}</road></OpenDRIVE>"#,
    );
    parse_xodr(&xml).unwrap().layout
}

fn assert_separated(world: &OpenWorldTraffic) {
    let snapshot = world.entity_snapshots();
    for (index, a) in snapshot.iter().enumerate() {
        for b in &snapshot[index + 1..] {
            assert!(
                !footprints_overlap(a.footprint, a.pose, b.footprint, b.pose),
                "{a:?} / {b:?}"
            );
        }
    }
}

fn place_ego(world: &mut OpenWorldTraffic, x: f64, speed: f64) {
    world.set_ego_external_physics(true).unwrap();
    world
        .sync_ego_pose(Pose3::planar(x, -1.75, 0.0), Vec3::new(speed, 0.0, 0.0))
        .unwrap();
    world.set_ego_external_physics(false).unwrap();
}

#[test]
fn changing_density_fills_clear_slots_immediately_and_lets_excess_traffic_exit() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 2,
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(true, false), config, 42).unwrap();
    let mut params = world.traffic_model_params();
    params.target_vehicle_count = Some(8);
    world.set_traffic_params(params).unwrap();
    assert_eq!(world.vehicles().len(), 8);
    assert_eq!(world.total_spawned(), 8);
    assert_separated(&world);
    let mut stations: Vec<_> = world
        .vehicles()
        .iter()
        .map(|car| car.s_along_lane)
        .collect();
    stations.sort_by(f64::total_cmp);
    assert!(
        stations
            .windows(2)
            .all(|pair| pair[1] - pair[0] >= config.min_spawn_clearance_m)
    );
    params.target_vehicle_count = Some(2);
    world.set_traffic_params(params).unwrap();
    assert_eq!(world.vehicles().len(), 8);
    for _ in 0..1600 {
        let stats = world.step(DT).unwrap();
        assert_separated(&world);
        if world.vehicles().len() == 2 {
            assert_eq!(world.total_spawned(), 8);
            return;
        }
        assert_eq!(stats.spawned_count, 0);
    }
    panic!("vehicles did not drain to the lower target");
}

#[test]
fn krauss_dawdle_is_seeded_and_reduces_speed() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        traffic_model: TrafficModelPreset::Krauss,
        ..Default::default()
    };
    let mut slowed = OpenWorldTraffic::new(network(false, false), config, 42).unwrap();
    let mut unchanged = slowed.clone();
    let mut params = slowed.traffic_model_params();
    params.dawdle = 1.0;
    slowed.set_traffic_params(params).unwrap();
    let mut replay = slowed.clone();
    params.dawdle = 0.0;
    unchanged.set_traffic_params(params).unwrap();
    for _ in 0..20 {
        slowed.step(DT).unwrap();
        replay.step(DT).unwrap();
        unchanged.step(DT).unwrap();
        assert_eq!(slowed.vehicles(), replay.vehicles());
        assert!(slowed.vehicles()[0].speed < unchanged.vehicles()[0].speed);
    }
}

#[test]
fn carla_tm_speed_offset_changes_cruise_in_both_directions() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        heterogeneity: 0.0,
        traffic_model: TrafficModelPreset::CarlaTm,
        ..Default::default()
    };
    let world = OpenWorldTraffic::new(network(false, false), config, 42).unwrap();
    let speed_at = |offset| {
        let mut world = world.clone();
        let mut params = world.traffic_model_params();
        params.speed_diff_pct = offset;
        world.set_traffic_params(params).unwrap();
        for _ in 0..150 {
            world.step(DT).unwrap();
        }
        world.vehicles()[0].speed
    };
    let baseline = speed_at(0.0);
    assert!(speed_at(-0.30) < baseline * 0.75);
    assert!(speed_at(0.40) > baseline * 1.2);
}

#[test]
fn carla_tm_replays_and_replenishes_without_overlap() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 8,
        traffic_model: TrafficModelPreset::CarlaTm,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(false, true), config, 42).unwrap();
    let mut replay = world.clone();
    assert_eq!(world.traffic_model_params().ignore_lights_ratio, 0.0);
    assert_eq!("CarlaTm".parse(), Ok(TrafficModelPreset::CarlaTm));
    for _ in 0..3500 {
        world.step(DT).unwrap();
        replay.step(DT).unwrap();
        assert_eq!(world.vehicles(), replay.vehicles());
        assert_separated(&world);
    }
    assert!(world.total_despawned() > 8);
    assert!(world.total_spawned() > 8);
}

#[test]
fn carla_tm_light_ratio_controls_late_yellow_entry() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        traffic_model: TrafficModelPreset::CarlaTm,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(false, true), config, 42).unwrap();
    let lane = &world.network().driving_lanes[0];
    let id = lane.signal_junction_id.unwrap();
    let group = lane.signal_group.unwrap();
    world
        .set_junction_signal(
            id,
            JunctionTiming {
                yellow_s: 1.0,
                ..Default::default()
            },
            match group {
                SignalGroup::NorthSouth => JunctionSignalOverride::HoldNorthSouthGreen,
                SignalGroup::EastWest => JunctionSignalOverride::HoldEastWestGreen,
            },
        )
        .unwrap();
    let color = |world: &OpenWorldTraffic| {
        let snapshot = world.signal_snapshot();
        match group {
            SignalGroup::NorthSouth => snapshot.north_south,
            SignalGroup::EastWest => snapshot.east_west,
        }
    };
    for _ in 0..400 {
        if color(&world) == SignalColor::Green {
            break;
        }
        world.step(DT).unwrap();
    }
    assert_eq!(color(&world), SignalColor::Green);
    place_ego(&mut world, 175.0, 8.0);
    world.advance_junction_signal_phase(id).unwrap();
    assert_eq!(color(&world), SignalColor::Yellow);
    let mut stopped = world.clone();
    for (world, ratio) in [(&mut world, 1.0), (&mut stopped, 0.0)] {
        let mut params = world.traffic_model_params();
        params.ignore_lights_ratio = ratio;
        world
            .set_traffic_model_with_params(TrafficModelPreset::CarlaTm, params)
            .unwrap();
    }
    for _ in 0..48 {
        world.step(DT).unwrap();
        stopped.step(DT).unwrap();
    }
    assert_eq!(world.total_despawned(), 1);
    assert_eq!(stopped.total_despawned(), 0);
    assert!(stopped.vehicles()[0].brake_light);
}

#[test]
fn sidewalk_cyclist_cruises_and_yields_to_walkers() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 0,
        target_cyclist_count: Some(2),
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(true, false), config, 42).unwrap();
    assert_eq!(world.cyclists().len(), 1);
    assert_eq!(world.sidewalk_cyclists().len(), 1);
    let mut cruised = false;
    let mut yielded = false;
    for _ in 0..5500 {
        let before = &world.sidewalk_cyclists()[0];
        let direction = before.direction;
        let station = before.s_along_path;
        world.step(DT).unwrap();
        let bike = &world.sidewalk_cyclists()[0];
        assert!(bike.speed <= 4.6);
        cruised |= bike.speed >= 2.8;
        yielded |= (bike.speed < 2.8 || bike.direction != direction)
            && (5.0..175.0).contains(&station)
            && world.pedestrians().iter().any(|ped| {
                ped.sidewalk_index == bike.sidewalk_index
                    && (station - ped.s_along_path).abs() < 5.0
            });
        assert_separated(&world);
    }
    assert!(cruised && yielded);
}

#[test]
fn sudden_cross_brakes_approaching_ego_and_returns_to_sidewalk() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(true, false), config, 42).unwrap();
    let candidate = world
        .pedestrians()
        .iter()
        .find(|ped| (30.0..150.0).contains(&ped.pose.position.x))
        .unwrap();
    let start = candidate.pose.position.x;
    place_ego(&mut world, start - 18.0, 10.0);
    assert!(world.trigger_sudden_cross());
    assert!(!world.trigger_sudden_cross());
    let crossing = world
        .pedestrians()
        .iter()
        .find(|ped| matches!(ped.behavior, PedestrianBehaviorState::SuddenCross { .. }))
        .unwrap();
    let id = crossing.id;
    let source = crossing.sidewalk_index;
    let initial_speed = world.vehicles()[0].speed;
    let mut braked = false;
    let mut ran = false;
    let mut checked_contact = false;
    for _ in 0..350 {
        world.step(DT).unwrap();
        assert_separated(&world);
        let ego = &world.vehicles()[0];
        braked |= ego.brake_light && ego.speed < initial_speed - 0.5;
        let ped = world.pedestrians().iter().find(|ped| ped.id == id).unwrap();
        ran |= (2.8..=3.5).contains(&ped.speed);
        if !checked_contact && (ped.pose.position.y + 1.75).abs() < 0.4 {
            let mut external = world.clone();
            external.set_ego_external_physics(true).unwrap();
            external
                .sync_ego_pose(Pose3::planar(ped.pose.position.x, -1.75, 0.0), Vec3::ZERO)
                .unwrap();
            external.step(DT).unwrap();
            assert_eq!(external.ego_contact_other_id(), Some(id));
            checked_contact = true;
        }
        if ped.sidewalk_index != source {
            assert!(matches!(
                ped.behavior,
                PedestrianBehaviorState::SidewalkWalk { .. }
            ));
            assert!(braked && ran && checked_contact);
            return;
        }
    }
    panic!("crossing did not finish");
}

#[test]
fn sidewalk_cyclist_can_suddenly_cross_and_resume_riding() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(2),
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(true, false), config, 42).unwrap();
    let bike = &world.sidewalk_cyclists()[0];
    let origin = bike.sidewalk_index;
    let x = bike.pose.position.x;
    place_ego(&mut world, x - 14.0, 8.0);
    assert!(world.trigger_sudden_cross());
    assert!(matches!(world.sidewalk_cyclists()[0].behavior,
        PedestrianBehaviorState::SuddenCross { speed, .. } if (4.0..=5.2).contains(&speed)));
    for _ in 0..350 {
        world.step(DT).unwrap();
        assert_separated(&world);
        let bike = &world.sidewalk_cyclists()[0];
        if bike.sidewalk_index != origin {
            assert!(matches!(
                bike.behavior,
                PedestrianBehaviorState::SidewalkRide { .. }
            ));
            return;
        }
    }
    panic!("cyclist did not return to the sidewalk");
}

#[test]
fn initial_speed_refresh_respects_external_ego_pose_without_moving_it() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 2,
        target_cyclist_count: Some(0),
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(false, false), config, 42).unwrap();
    world.set_ego_external_physics(true).unwrap();
    world
        .sync_ego_pose(Pose3::planar(31.0, -1.75, 0.0), Vec3::ZERO)
        .unwrap();
    let ego = world.vehicles()[0].clone();
    world.refresh_initial_traffic_speeds().unwrap();
    assert_eq!(world.vehicles()[0], ego);
    assert!(world.vehicles()[1].speed < 4.0);
}

#[test]
fn initial_speed_refresh_can_raise_speed_but_runtime_edits_preserve_motion() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 3,
        target_cyclist_count: Some(0),
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network(false, false), config, 42).unwrap();
    let initial = world.vehicles().to_vec();
    let mut params = world.traffic_model_params();
    params.time_headway_s = 4.0;
    world.set_traffic_params(params).unwrap();
    world.refresh_initial_traffic_speeds().unwrap();
    assert!(world.vehicles()[0].speed < initial[0].speed);
    world.set_traffic_model(config.traffic_model);
    world.refresh_initial_traffic_speeds().unwrap();
    assert_eq!(world.vehicles(), initial);
    world.step(DT).unwrap();
    let moving = world.vehicles().to_vec();
    world.set_traffic_model(TrafficModelPreset::Gipps);
    world.refresh_initial_traffic_speeds().unwrap();
    assert_eq!(world.vehicles(), moving);
}

#[test]
fn seeded_followers_start_without_a_braking_wave() {
    for model in [
        TrafficModelPreset::IdmStandard,
        TrafficModelPreset::Krauss,
        TrafficModelPreset::Gipps,
        TrafficModelPreset::CarlaTm,
    ] {
        let config = TrafficFlowConfig {
            traffic_model: model,
            target_vehicle_count: 10,
            target_cyclist_count: Some(0),
            heterogeneity: 0.0,
            ..Default::default()
        };
        let mut world = OpenWorldTraffic::new(network(false, false), config, 42).unwrap();
        let mut params = model.default_params();
        params.dawdle = 0.0;
        world.set_traffic_params(params).unwrap();
        let before: Vec<_> = world.vehicles().iter().map(|v| v.speed).collect();
        assert!(before[0] > 0.0 && before[0] < config.cruise_speed_mps);
        let free_speed = if model == TrafficModelPreset::CarlaTm {
            world.network().driving_lanes[0].speed_limit
        } else {
            config.cruise_speed_mps
        };
        assert_eq!(before[9], free_speed);
        world.step(DT).unwrap();
        for (car, speed) in world.vehicles().iter().zip(before) {
            let drag = if model == TrafficModelPreset::CarlaTm {
                assert_eq!(car.tm_control().unwrap().brake, 0.0);
                (0.12 + 0.002 * speed * speed + 0.05 * speed) * DT
            } else {
                0.0
            };
            assert!(car.speed >= speed - drag - 1e-9, "{model:?} {car:?}");
        }
    }
}

#[test]
fn identical_followers_use_the_same_start_of_step_leader_state() {
    for model in [
        TrafficModelPreset::IdmStandard,
        TrafficModelPreset::Krauss,
        TrafficModelPreset::Gipps,
        TrafficModelPreset::CarlaTm,
    ] {
        let config = TrafficFlowConfig {
            traffic_model: model,
            target_vehicle_count: 10,
            target_cyclist_count: Some(0),
            heterogeneity: 0.0,
            ..Default::default()
        };
        let mut world = OpenWorldTraffic::new_at_cruise(network(false, false), config, 42).unwrap();
        world
            .set_traffic_params(movara_core::traffic_model::TrafficModelParams {
                dawdle: 0.0,
                ..model.default_params()
            })
            .unwrap();
        let cars = world.vehicles();
        assert_eq!(cars.len(), 10);
        let gap = cars[1].s_along_lane - cars[0].s_along_lane - config.vehicle_length;
        let expected = model.next_speed(
            cars[0].speed,
            config.cruise_speed_mps,
            gap,
            cars[1].speed,
            1.0,
            DT,
        );
        world.step(DT).unwrap();
        for car in &world.vehicles()[..9] {
            assert!(
                (car.speed - expected).abs() < 1e-9,
                "{model:?} car {} got {} expected {expected}",
                car.id,
                car.speed
            );
        }
    }
}

#[test]
fn snapshot_reports_velocity_change_after_following_constraints() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 2,
        target_cyclist_count: Some(0),
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut map = layout(false, false);
    map.roads[0].elevations.push(movara_core::CubicPoly {
        s0: 0.,
        a: 0.,
        b: 0.1,
        c: 0.,
        d: 0.,
    });
    let net = RoadNetwork::from_layout(&map, 2.).unwrap();
    let mut world = OpenWorldTraffic::new_at_cruise(net, config, 42).unwrap();
    let before = world.entity_snapshots();
    assert_eq!(before[0].acceleration, Vec3::ZERO);
    assert!(before[0].linear_velocity.z > 0.0);
    world.step(DT).unwrap();
    let after = world.entity_snapshots();
    assert!(after[0].acceleration.x < 0.0);
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(a.id, b.id);
        for (start, end, acceleration) in [
            (a.linear_velocity.x, b.linear_velocity.x, b.acceleration.x),
            (a.linear_velocity.y, b.linear_velocity.y, b.acceleration.y),
            (a.linear_velocity.z, b.linear_velocity.z, b.acceleration.z),
        ] {
            assert!((end - start - acceleration * DT).abs() < 1e-9);
        }
    }
    world.set_ego_external_physics(true).unwrap();
    assert_eq!(world.entity_snapshots()[0].acceleration, Vec3::ZERO);
}

#[test]
fn external_policy_cannot_override_a_signal_stop() {
    let mut world = OpenWorldTraffic::new(
        network(false, true),
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            heterogeneity: 0.0,
            ..Default::default()
        },
        4,
    )
    .unwrap();
    let lane = &world.network().driving_lanes[0];
    let junction = lane.signal_junction_id.unwrap();
    world
        .set_junction_signal(
            junction,
            JunctionTiming::default(),
            JunctionSignalOverride::HoldAllRed,
        )
        .unwrap();
    let mut reference = world.clone();
    let action = movara_core::AgentAction {
        vehicle_id: world.vehicles()[0].id,
        acceleration_mps2: 100.0,
        next_lane_index: None,
    };
    for _ in 0..1300 {
        world.step_with_actions(DT, &[action]).unwrap();
        let car = &world.vehicles()[0];
        assert_eq!(car.id, action.vehicle_id);
        reference.step(DT).unwrap();
        // This network locates the stop line 1.5 m before the lane end.
        assert!(car.s_along_lane <= 178.5);
        assert!(car.s_along_lane <= reference.vehicles()[0].s_along_lane + 1e-8);
    }
    assert!(world.vehicles()[0].s_along_lane > 150.);
    assert!(world.vehicles()[0].speed < 0.2);
}
