//! Phase 1B acceptance tests: OpenDRIVE traffic signal binding, red-light stopping,
//! external Jolt ego pose sync, and 3D vertical separation contact filtering.

use std::path::PathBuf;

use movara_core::{
    CoreError, OpenWorldTraffic, Pose3, RoadNetwork, SignalColor, SignalGroup, TrafficFlowConfig,
    Vec3, parse_xodr_file,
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
