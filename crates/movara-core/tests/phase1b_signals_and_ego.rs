//! Phase 1B acceptance tests: OpenDRIVE traffic signal binding, red-light stopping,
//! external Jolt ego pose sync, and 3D vertical separation contact filtering.

use std::path::PathBuf;

use movara_core::{
    CoreError, OpenWorldTraffic, Pose3, RoadNetwork, SignalColor, SignalGroup, TrafficFlowConfig,
    Vec3, parse_xodr, parse_xodr_file,
};

#[test]
fn opendrive_signal_binding_and_red_light_compliance() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(".local")
        .join("maps")
        .join("ScenarioBasic")
        .join("ScenarioBasic.xodr");
    if !path.exists() {
        return;
    }

    let xodr = parse_xodr_file(&path).expect("parse ScenarioBasic");
    let net = RoadNetwork::from_opendrive(&xodr, 2.5).expect("build network");

    let controlled_lanes: Vec<_> = net
        .driving_lanes
        .iter()
        .filter(|l| l.signal_group.is_some())
        .collect();
    assert!(
        !controlled_lanes.is_empty(),
        "ScenarioBasic must bind at least one approach lane to a traffic signal group"
    );

    let dynamic_signals: Vec<_> = net
        .signals
        .iter()
        .filter(|s| s.dynamic && s.signal_group.is_some())
        .collect();
    assert!(
        !dynamic_signals.is_empty(),
        "ScenarioBasic dynamic signals must be assigned a SignalGroup"
    );

    // Force both groups Red and verify vehicles approaching a signalized lane stop before entering junction
    let mut flow = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 16,
            ..TrafficFlowConfig::default()
        },
        42,
    )
    .expect("create flow");
    flow.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Red));
    flow.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));

    for _ in 0..200 {
        flow.step(0.05).expect("step under all-red");
    }

    // Verify at least one vehicle is queued/stopped on a signalized lane
    let stopped_on_signal = flow.vehicles().iter().any(|v| {
        let lane = &flow.network().driving_lanes[v.lane_index];
        lane.signal_group.is_some() && v.speed < 0.2
    });
    assert!(
        stopped_on_signal,
        "at least one vehicle should stop at red light in ScenarioBasic"
    );

    // Release override and verify signal controller advances normally
    flow.set_signal_override(SignalGroup::NorthSouth, None);
    flow.set_signal_override(SignalGroup::EastWest, None);
    let snap0 = flow.signal_snapshot();
    for _ in 0..400 {
        flow.step(0.05).expect("step after release");
    }
    let snap1 = flow.signal_snapshot();
    assert_ne!(snap0, snap1, "signal phases must cycle over 20s");
}

#[test]
fn opendrive_auto_cruise_yields_without_self_contact() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/maps/USCityBlockBidirectional/USCityBlockBidirectional.xodr");
    if path.exists() {
        let map = parse_xodr_file(&path).expect("parse USCityBlockBidirectional");
        let net = RoadNetwork::from_opendrive(&map, 2.5).expect("build real network");
        for (dt, steps) in [(0.05, 400), (0.02, 1_000)] {
            let mut traffic =
                OpenWorldTraffic::new(net.clone(), TrafficFlowConfig::default(), 2026)
                    .expect("initialize real traffic");
            let mut distance = 0.0;
            let mut samples = 0;
            for step in 0..steps {
                let previous = traffic.vehicles().to_vec();
                traffic.step(dt).expect("step real traffic");
                assert!(
                    !traffic.ego_contact_active(),
                    "auto ego contact at step {step} with dt={dt}"
                );
                if step >= steps * 3 / 4 {
                    for vehicle in traffic.vehicles() {
                        if let Ok(index) = previous.binary_search_by_key(&vehicle.id, |v| v.id) {
                            let from = previous[index].pose.position;
                            let to = vehicle.pose.position;
                            distance += (to.x - from.x).hypot(to.y - from.y);
                            samples += 1;
                        }
                    }
                }
            }
            assert!(
                samples > 0 && distance / f64::from(samples) > 0.0,
                "traffic stopped moving with dt={dt}"
            );
        }
    }

    // Two equal-speed approaches reach an unsignalized crossing at the same time.
    let lane = r#"<lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes>"#;
    let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
    for (id, x, y, heading) in [
        (1, -18.0, 1.75, 0.0),
        (2, -1.75, -18.0, std::f64::consts::FRAC_PI_2),
    ] {
        xml += &format!(
            r#"<road id="{id}" length="50" junction="-1"><planView>
            <geometry s="0" x="{x}" y="{y}" hdg="{heading}" length="50"><line/></geometry>
            </planView>{lane}</road>"#
        );
    }
    xml += "</OpenDRIVE>";
    let map = parse_xodr(&xml).expect("parse synthetic crossing");
    let net = RoadNetwork::from_opendrive(&map, 2.5).expect("build synthetic crossing");
    let config = TrafficFlowConfig {
        target_vehicle_count: 2,
        ..TrafficFlowConfig::default()
    };
    let mut traffic = OpenWorldTraffic::new(net, config, 42).expect("initialize crossing traffic");
    let mut cleared = [false; 2];
    let mut saw_yield = false;
    for step in 0..400 {
        traffic.step(0.05).expect("step crossing traffic");
        assert!(
            !traffic.ego_contact_active(),
            "synthetic crossing contact at step {step}"
        );
        for vehicle in traffic.vehicles() {
            if vehicle.id <= 2 {
                cleared[vehicle.lane_index] |= vehicle.s_along_lane > 25.0;
                saw_yield |= vehicle.brake_light;
            }
        }
    }
    assert!(saw_yield, "one vehicle must brake to yield");
    assert!(
        cleared.into_iter().all(|passed| passed),
        "both approaches must clear the crossing"
    );
}

#[test]
fn opendrive_ego_external_physics_and_vertical_separation() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(".local")
        .join("maps")
        .join("TunnelAndBridge")
        .join("TunnelAndBridge.xodr");
    if !path.exists() {
        return;
    }

    let xodr = parse_xodr_file(&path).expect("parse TunnelAndBridge");
    let net = RoadNetwork::from_opendrive(&xodr, 2.5).expect("build network");
    let mut flow = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 8,
            ..TrafficFlowConfig::default()
        },
        7,
    )
    .expect("create flow");

    // Syncing pose before enabling external physics must fail fast
    assert!(matches!(
        flow.sync_ego_pose(Pose3::planar(0.0, 0.0, 0.0), Vec3::ZERO),
        Err(CoreError::InvalidStateTransition { .. })
    ));

    flow.set_ego_external_physics(true)
        .expect("enable external physics");

    // Non-finite pose must fail fast
    assert!(matches!(
        flow.sync_ego_pose(Pose3::planar(f64::NAN, 0.0, 0.0), Vec3::ZERO),
        Err(CoreError::NonFiniteValue { .. })
    ));

    // Place ego directly above another vehicle's XY, separated by +10m in Z (overpass): must NOT trigger contact
    let other_pose = flow.vehicles()[1].pose;
    let overpass_pose = Pose3 {
        position: Vec3::new(
            other_pose.position.x,
            other_pose.position.y,
            other_pose.position.z + 10.0,
        ),
        ..other_pose
    };
    flow.sync_ego_pose(overpass_pose, Vec3::ZERO)
        .expect("sync overpass pose");
    flow.step(0.02).expect("step overpass");
    assert!(
        !flow.ego_contact_active(),
        "vehicles separated by 10m vertically must not collide"
    );

    // Place ego at the exact same 3D pose as another vehicle: MUST trigger contact
    let other_pose_now = flow.vehicles()[1].pose;
    flow.sync_ego_pose(other_pose_now, Vec3::ZERO)
        .expect("sync colliding pose");
    flow.step(0.02).expect("step collision");
    assert!(
        flow.ego_contact_active(),
        "overlapping vehicles at same elevation must trigger contact"
    );

    // Clear contact restores clean state
    flow.clear_ego_contact().expect("clear ego contact");
    assert!(!flow.ego_contact_active());
}

#[test]
fn smooth_turning_yaw_and_vehicle_light_signals() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(".local")
        .join("maps")
        .join("ScenarioBasic")
        .join("ScenarioBasic.xodr");
    if !path.exists() {
        return;
    }

    let xodr = parse_xodr_file(&path).expect("parse ScenarioBasic");
    let net = RoadNetwork::from_opendrive(&xodr, 2.5).expect("build network");

    // 1. Verify sample_lane_pose yaw varies smoothly across polyline vertices (no step jumps)
    let curved_lane = net
        .driving_lanes
        .iter()
        .find(|l| l.is_junction_lane && l.polyline.len() >= 5 && l.length >= 10.0)
        .expect("has curved junction lane");
    let mut prev_yaw = net
        .sample_lane_pose(curved_lane.index, 0.0)
        .expect("start pose")
        .yaw;
    let steps = 40;
    for i in 1..=steps {
        let s = curved_lane.length * (i as f64 / steps as f64);
        let yaw = net
            .sample_lane_pose(curved_lane.index, s)
            .expect("mid pose")
            .yaw;
        let mut dyaw = (yaw - prev_yaw).abs();
        if dyaw > std::f64::consts::PI {
            dyaw = std::f64::consts::TAU - dyaw;
        }
        assert!(
            dyaw < 0.12,
            "curved lane {} had abrupt yaw jump {dyaw:.4} rad at s={s:.2}",
            curved_lane.index
        );
        prev_yaw = yaw;
    }

    // 2. Verify brake lights activate under red light stopping and blinkers activate on turns
    let mut flow = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 20,
            ..TrafficFlowConfig::default()
        },
        42,
    )
    .expect("create flow");
    flow.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Red));
    flow.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
    let mut saw_brake = false;
    for _ in 0..160 {
        flow.step(0.05).expect("step");
        if flow.vehicles().iter().any(|v| v.brake_light) {
            saw_brake = true;
        }
    }
    assert!(
        saw_brake,
        "stopped/braking vehicles must illuminate brake_light"
    );

    flow.set_signal_override(SignalGroup::NorthSouth, None);
    flow.set_signal_override(SignalGroup::EastWest, None);
    let mut saw_blinker = false;
    for _ in 0..300 {
        flow.step(0.05).expect("step");
        if flow
            .vehicles()
            .iter()
            .any(|v| v.left_blinker || v.right_blinker)
        {
            saw_blinker = true;
            break;
        }
    }
    assert!(
        saw_blinker,
        "turning vehicles at intersections must activate left_blinker or right_blinker"
    );
}
