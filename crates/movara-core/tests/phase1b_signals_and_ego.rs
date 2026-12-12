//! Phase 1B acceptance tests: OpenDRIVE traffic signal binding, red-light stopping,
//! external Jolt ego pose sync, and 3D vertical separation contact filtering.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use movara_core::contact::footprints_overlap;
use movara_core::traffic_model::{
    DriverProfile, DriverStyle, TrafficModelParams, sample_driver_profile,
};
use movara_core::{
    CoreError, EnvironmentState, Footprint, HazardKind, OpenWorldTraffic, PedestrianBehaviorState,
    Pose3, RoadNetwork, SignalColor, SignalGroup, Simulation, SimulationConfig, SurfacePatch,
    SurfacePatchShape, TrafficFlowConfig, TrafficModelPreset, Vec2, Vec3, are_vertically_separated,
    parse_xodr, parse_xodr_file,
};

#[test]
fn tunnel_and_bridge_long_run_no_guardrail_stall() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/maps/TunnelAndBridge/TunnelAndBridge.xodr");
    if !path.exists() {
        return;
    }
    let map = parse_xodr_file(&path).expect("parse TunnelAndBridge");
    let network = RoadNetwork::from_opendrive(&map, 2.5).expect("build TunnelAndBridge");
    let taper = network
        .driving_lanes
        .iter()
        .find(|lane| {
            lane.key.road_id == "7" && lane.key.section_index == 0 && lane.key.lane_id == -2
        })
        .expect("find the guardrail taper");
    assert!(taper.length < 153.3 && taper.widths.last().unwrap() >= &2.0);
    assert!(taper.successors.is_empty() && network.exit_lanes.contains(&taper.index));
    for preset in [
        TrafficModelPreset::IdmStandard,
        TrafficModelPreset::IdmCautious,
        TrafficModelPreset::IdmAggressive,
        TrafficModelPreset::Krauss,
        TrafficModelPreset::Gipps,
    ] {
        let config = TrafficFlowConfig {
            traffic_model: preset,
            ..TrafficFlowConfig::default()
        };
        let footprint = Footprint::Rectangle {
            length: config.vehicle_length,
            width: config.vehicle_width,
        };
        let mut traffic =
            OpenWorldTraffic::new(network.clone(), config, 2026).expect("spawn client traffic");
        let mut last_motion = BTreeMap::new();
        let mut first_stall = None;
        let mut on_taper = BTreeSet::new();
        let mut exited_taper = false;
        let mut last_window_speed = 0.0;
        let mut last_window_samples = 0;
        for tick in 1..=12_000 {
            traffic.step(0.02).expect("step TunnelAndBridge");
            let cars = traffic.vehicles();
            let signals = traffic.signal_snapshot();
            // A vehicle that disappears after occupying the taper must have exited there.
            exited_taper |= on_taper
                .iter()
                .any(|id| !cars.iter().any(|car| car.id == *id));
            on_taper.clear();
            last_motion.retain(|id, _| cars.iter().any(|car| car.id == *id));
            for (index, car) in cars.iter().enumerate() {
                if car.lane_index == taper.index {
                    on_taper.insert(car.id);
                }
                if tick > 11_000 {
                    last_window_speed += car.speed;
                    last_window_samples += 1;
                }
                let lane = &traffic.network().driving_lanes[car.lane_index];
                let waiting_at_signal = lane.signal_group.is_some_and(|group| match group {
                    SignalGroup::NorthSouth => signals.north_south != SignalColor::Green,
                    SignalGroup::EastWest => signals.east_west != SignalColor::Green,
                });
                let (last_tick, last_position, green_ticks) = last_motion
                    .entry(car.id)
                    .or_insert((tick, car.pose.position, 0));
                let point = car.pose.position;
                let displacement = (point.x - last_position.x)
                    .hypot(point.y - last_position.y)
                    .hypot(point.z - last_position.z);
                if displacement > 0.1 {
                    (*last_tick, *last_position, *green_ticks) = (tick, car.pose.position, 0);
                } else if !waiting_at_signal {
                    *green_ticks += 1;
                }
                if *green_ticks >= 500 && first_stall.is_none() {
                    let nearby: Vec<_> = cars
                        .iter()
                        .filter(|other| {
                            (other.pose.position.x - car.pose.position.x)
                                .hypot(other.pose.position.y - car.pose.position.y)
                                < 13.0
                        })
                        .map(|other| {
                            let other_lane = &traffic.network().driving_lanes[other.lane_index];
                            (
                                other.id,
                                other_lane.key.clone(),
                                other.s_along_lane,
                                other_lane.length,
                                other.speed,
                                other.pose,
                            )
                        })
                        .collect();
                    first_stall = Some((
                        tick,
                        *last_tick,
                        car.id,
                        lane.key.clone(),
                        lane.successors.clone(),
                        nearby,
                    ));
                }
                for other in &cars[index + 1..] {
                    assert!(
                        are_vertically_separated(
                            car.pose.position.z,
                            config.vehicle_height,
                            other.pose.position.z,
                            config.vehicle_height,
                        ) || !footprints_overlap(footprint, car.pose, footprint, other.pose),
                        "overlap at step {tick}: {car:?} / {other:?}",
                    );
                }
            }
        }
        let mean_speed = last_window_speed / f64::from(last_window_samples);
        println!("TunnelAndBridge {preset:?}: last 20 s mean {mean_speed:.2} m/s");
        assert!(
            exited_taper,
            "{preset:?}: no vehicle exited the guardrail taper"
        );
        assert!(
            first_stall.is_none(),
            "{preset:?}: stall {first_stall:#?}; last 20 s mean {mean_speed:.2} m/s"
        );
        assert!(mean_speed > 3.0, "last 20 s mean {mean_speed:.2} m/s");
    }
}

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
        let config = TrafficFlowConfig::default();
        let footprint = Footprint::Rectangle {
            length: config.vehicle_length,
            width: config.vehicle_width,
        };
        let height = config.vehicle_height;
        for (dt, steps) in [(0.05, 400), (0.02, 1_000)] {
            let mut traffic =
                OpenWorldTraffic::new(net.clone(), config, 2026).expect("initialize real traffic");
            let mut distance = 0.0;
            let mut samples = 0;
            for step in 0..steps {
                let previous = traffic.vehicles().to_vec();
                traffic.step(dt).expect("step real traffic");
                assert!(
                    !traffic.ego_contact_active(),
                    "auto ego contact at step {step} with dt={dt}"
                );
                for (index, first) in traffic.vehicles().iter().enumerate() {
                    for second in &traffic.vehicles()[index + 1..] {
                        assert!(
                            are_vertically_separated(
                                first.pose.position.z,
                                height,
                                second.pose.position.z,
                                height
                            ) || !footprints_overlap(footprint, first.pose, footprint, second.pose),
                            "overlap at step {step} with dt={dt}: {first:?} / {second:?}",
                        );
                    }
                }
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
fn scenario_basic_1000_steps_no_traffic_deadlock() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.local/maps/ScenarioBasic/ScenarioBasic.xodr");
    if !path.exists() {
        return;
    }
    let map = parse_xodr_file(&path).expect("parse ScenarioBasic");
    let network = RoadNetwork::from_opendrive(&map, 2.5).expect("build ScenarioBasic");
    let config = TrafficFlowConfig::default();
    let footprint = Footprint::Rectangle {
        length: config.vehicle_length,
        width: config.vehicle_width,
    };
    let mut traffic =
        OpenWorldTraffic::new(network, config, 2026).expect("spawn ScenarioBasic traffic");
    let mut first_contact = None;
    let mut first_overlap = None;
    let mut windows = Vec::new();
    for window in 0..3 {
        let mut positions: BTreeMap<_, _> = traffic
            .vehicles()
            .iter()
            .map(|car| (car.id, (car.pose.position, car.pose.position)))
            .collect();
        let mut speed_sum = 0.0;
        let mut samples = 0;
        for step in 0..500 {
            traffic.step(0.02).expect("step ScenarioBasic");
            let tick = window * 500 + step + 1;
            if first_contact.is_none() {
                first_contact = traffic.ego_contact_record().map(|contact| (tick, contact));
            }
            let cars = traffic.vehicles();
            for (index, car) in cars.iter().enumerate() {
                speed_sum += car.speed;
                samples += 1;
                if let Some((_, last)) = positions.get_mut(&car.id) {
                    *last = car.pose.position;
                }
                if first_overlap.is_none() {
                    first_overlap = cars[index + 1..]
                        .iter()
                        .find(|other| {
                            !are_vertically_separated(
                                car.pose.position.z,
                                config.vehicle_height,
                                other.pose.position.z,
                                config.vehicle_height,
                            ) && footprints_overlap(footprint, car.pose, footprint, other.pose)
                        })
                        .map(|other| (tick, car.clone(), other.clone()));
                }
            }
        }
        let moved = positions
            .values()
            .filter(|(start, end)| (end.x - start.x).hypot(end.y - start.y) > 10.0)
            .count();
        windows.push((speed_sum / f64::from(samples), moved, positions.len()));
    }
    let (mean_speed, moved, count) = windows[2];
    println!("ScenarioBasic (mean m/s, moved >10 m, initial count) per 10 s: {windows:?}");
    assert!(
        windows.iter().all(|&(speed, _, _)| speed > 0.0),
        "a 10 s window had no traffic movement"
    );
    assert!(
        mean_speed > 2.0 && moved * 2 > count,
        "ScenarioBasic traffic stalled: {windows:?}; first overlap: {first_overlap:?}"
    );
    assert!(
        first_contact.is_none(),
        "ego contact: {first_contact:?}; first overlap: {first_overlap:?}; {windows:?}"
    );
    assert!(
        first_overlap.is_none(),
        "vehicle overlap: {first_overlap:?}"
    );
}

#[test]
fn parallel_opendrive_lanes_do_not_brake_for_each_other() {
    let lane = r#"<lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="2.8" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes>"#;
    for (x, y, yaw) in [(7.0, 4.2, 0.0), (28.0, 1.4, std::f64::consts::PI)] {
        let map = parse_xodr(&format!(
            r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
            <road id="1" junction="-1" length="60"><planView>
            <geometry s="0" x="0" y="1.4" hdg="0" length="60"><line/></geometry>
            </planView>{lane}</road>
            <road id="2" junction="-1" length="60"><planView>
            <geometry s="0" x="{x}" y="{y}" hdg="{yaw}" length="60"><line/></geometry>
            </planView>{lane}</road></OpenDRIVE>"#
        ))
        .expect("parse parallel lanes");
        let network = RoadNetwork::from_opendrive(&map, 2.5).expect("build parallel lanes");
        let config = TrafficFlowConfig {
            target_vehicle_count: 2,
            heterogeneity: 0.0,
            ..Default::default()
        };
        let mut flow =
            OpenWorldTraffic::new(network, config, 2026).expect("spawn parallel traffic");
        for _ in 0..100 {
            flow.step(0.02).expect("step parallel traffic");
            assert_eq!(flow.vehicles().len(), 2);
            assert!(
                flow.vehicles()
                    .iter()
                    .all(|car| car.speed == config.cruise_speed_mps && !car.brake_light),
                "parallel lane caused braking: {:?}",
                flow.vehicles()
            );
        }
        assert!(!flow.ego_contact_active());
    }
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
    let other_id = flow.vehicles()[1].id;
    let other_pose_now = flow.vehicles()[1].pose;
    flow.sync_ego_pose(other_pose_now, Vec3::ZERO)
        .expect("sync colliding pose");
    flow.step(0.02).expect("step collision");
    assert!(
        flow.ego_contact_active(),
        "overlapping vehicles at same elevation must trigger contact"
    );
    assert_eq!(flow.ego_contact_other_id(), Some(other_id));
    let contact = flow.ego_contact_record().expect("contact details");
    assert_eq!(contact.first.0, flow.vehicles()[0].id);
    assert_eq!(contact.second.0, other_id);
    let a = flow.vehicles()[0].pose.position;
    let b = flow.vehicles()[1].pose.position;
    assert_eq!(
        contact.contact_point,
        Some(Vec3::new(
            a.x.midpoint(b.x),
            a.y.midpoint(b.y),
            a.z.midpoint(b.z)
        ))
    );

    // Clear contact restores clean state
    flow.clear_ego_contact().expect("clear ego contact");
    assert!(!flow.ego_contact_active());
    assert_eq!(flow.ego_contact_other_id(), None);
}

fn short_junction_traffic() -> OpenWorldTraffic {
    let road = |id, junction, x, length, link, lane_link| {
        format!(
            r#"<road id="{id}" junction="{junction}" length="{length}">
        <link>{link}</link><planView><geometry s="0" x="{x}" y="0" hdg="0" length="{length}"><line/></geometry></planView>
        <lanes><laneOffset s="0" a="1.75" b="0" c="0" d="0"/><laneSection s="0"><right>
        <lane id="-1" type="driving"><link>{lane_link}</link><width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        <speed sOffset="0" max="11" unit="m/s"/></lane></right></laneSection></lanes></road>"#
        )
    };
    let approach = road(
        0,
        -1,
        0,
        30,
        r#"<successor elementType="junction" elementId="1"/>"#,
        "",
    );
    let connector = road(
        1,
        1,
        30,
        3,
        r#"<predecessor elementType="road" elementId="0" contactPoint="end"/><successor elementType="road" elementId="2" contactPoint="start"/>"#,
        r#"<predecessor id="-1"/><successor id="-1"/>"#,
    );
    let exit = road(
        2,
        -1,
        33,
        77,
        r#"<predecessor elementType="junction" elementId="1"/>"#,
        "",
    );
    let map = parse_xodr(&format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{approach}{connector}{exit}
        <junction id="1"><connection id="0" incomingRoad="0" connectingRoad="1" contactPoint="start">
        <laneLink from="-1" to="-1"/></connection></junction></OpenDRIVE>"#
    )).expect("parse short junction");
    let network = RoadNetwork::from_opendrive(&map, 2.5).expect("build short junction");
    OpenWorldTraffic::new(
        network,
        TrafficFlowConfig {
            target_vehicle_count: 2,
            min_spawn_clearance_m: 10.0,
            ..TrafficFlowConfig::default()
        },
        42,
    )
    .expect("spawn one car on each side of the junction")
}

#[test]
fn opendrive_clear_contact_allows_driving_away_while_overlapping() {
    let mut flow = short_junction_traffic();
    flow.set_ego_external_physics(true)
        .expect("enable external physics");
    let other_id = flow.vehicles()[1].id;
    flow.sync_ego_pose(flow.vehicles()[1].pose, Vec3::ZERO)
        .expect("collide with NPC");
    flow.step(0.02).expect("detect contact");
    assert_eq!(flow.ego_contact_other_id(), Some(other_id));

    flow.clear_ego_contact().expect("clear contact");
    for _ in 0..4 {
        flow.step(0.02).expect("advance while still overlapping");
        assert_eq!(flow.ego_contact_other_id(), None);
        assert!(footprints_overlap(
            Footprint::Rectangle {
                length: 4.4,
                width: 1.8
            },
            flow.vehicles()[0].pose,
            Footprint::Rectangle {
                length: 4.4,
                width: 1.8
            },
            flow.vehicles()[1].pose,
        ));
    }

    let mut separated = flow.vehicles()[1].pose;
    separated.position.x -= 8.0;
    flow.sync_ego_pose(separated, Vec3::ZERO)
        .expect("back away");
    flow.step(0.02).expect("record separation");
    assert_eq!(flow.ego_contact_other_id(), None);
    flow.sync_ego_pose(flow.vehicles()[1].pose, Vec3::ZERO)
        .expect("hit the same NPC again");
    flow.step(0.02).expect("detect new contact");
    assert_eq!(flow.ego_contact_other_id(), Some(other_id));
}

#[test]
fn idm_traffic_model_presets_and_intersection_anti_gridlock() {
    use TrafficModelPreset::{IdmAggressive, IdmCautious, IdmStandard};

    let presets = [IdmCautious, IdmStandard, IdmAggressive];
    let headways = presets.map(|preset| preset.parameters().time_headway_s);
    assert!(headways[0] > headways[1] && headways[1] > headways[2]);
    let acceleration =
        presets.map(|preset| preset.compute_idm_acceleration(8.0, 11.0, 18.0, 2.0, 1.0));
    assert!(acceleration[0] < acceleration[1] && acceleration[1] < acceleration[2]);
    assert!(IdmStandard.compute_idm_acceleration(8.0, 11.0, 18.0, 2.0, 0.42) < acceleration[1]);

    let mut flow = short_junction_traffic();
    assert_eq!(flow.traffic_model(), IdmStandard);
    flow.set_traffic_model(IdmCautious);
    assert_eq!(flow.traffic_model(), IdmCautious);
    flow.spawn_road_hazard(HazardKind::FallenCargo, Vec3::new(41.5, 0.0, 0.0), 0.0)
        .expect("block the exit");
    for _ in 0..500 {
        flow.step(0.02).expect("step with blocked exit");
        assert_eq!(flow.vehicles()[0].lane_index, 0);
    }
    let waiting = &flow.vehicles()[0];
    assert!(
        (27.0..=28.5).contains(&waiting.s_along_lane)
            && waiting.speed < 0.35
            && waiting.brake_light,
        "{waiting:?}"
    );
    flow.clear_road_hazards();
    for _ in 0..500 {
        flow.step(0.02).expect("step with open exit");
    }
    assert_eq!(
        flow.vehicles()[0].lane_index,
        2,
        "the waiting vehicle must clear the junction"
    );

    assert_traffic_runs_without_deadlock_or_overlap(&presets, 0.35);
}

#[test]
fn traffic_model_parameters_validate_and_change_following() {
    use TrafficModelPreset::{Gipps, IdmStandard, Krauss};

    assert_eq!("Idm".parse(), Ok(IdmStandard));
    assert_eq!(TrafficModelParams::default(), IdmStandard.default_params());
    let network = red_light_approach_network();
    for preset in [IdmStandard, Krauss, Gipps] {
        let config = TrafficFlowConfig {
            target_vehicle_count: 2,
            min_spawn_clearance_m: 24.0,
            traffic_model: preset,
            ..TrafficFlowConfig::default()
        };
        let mut standard = OpenWorldTraffic::new(network.clone(), config, 42).unwrap();
        let mut tuned = standard.clone();
        let defaults = preset.default_params();
        assert_eq!(tuned.traffic_model_params(), defaults);
        let params = TrafficModelParams {
            time_headway_s: 4.0,
            min_gap_m: 8.0,
            ..defaults
        };
        tuned.set_traffic_model_with_params(preset, params).unwrap();
        for invalid in [
            TrafficModelParams {
                time_headway_s: 0.39,
                ..params
            },
            TrafficModelParams {
                min_gap_m: 8.01,
                ..params
            },
            TrafficModelParams {
                max_accel: f64::NAN,
                ..params
            },
            TrafficModelParams {
                comfort_decel: f64::INFINITY,
                ..params
            },
        ] {
            assert!(
                tuned
                    .set_traffic_model_with_params(IdmStandard, invalid)
                    .is_err()
            );
            assert_eq!(tuned.traffic_model(), preset);
            assert_eq!(tuned.traffic_model_params(), params);
        }
        standard.step(0.02).unwrap();
        tuned.step(0.02).unwrap();
        assert!(
            tuned.vehicles()[0].speed < standard.vehicles()[0].speed,
            "{preset:?}"
        );
        tuned.set_traffic_model(preset);
        assert_eq!(tuned.traffic_model_params(), defaults);
    }
}

#[test]
fn keep_clear_can_be_disabled_without_disabling_collision_avoidance() {
    let mut enabled = short_junction_traffic();
    enabled
        .spawn_road_hazard(HazardKind::FallenCargo, Vec3::new(41.5, 0.0, 0.0), 0.0)
        .unwrap();
    let mut disabled = enabled.clone();
    disabled
        .set_traffic_model_with_params(
            disabled.traffic_model(),
            TrafficModelParams {
                keep_clear: false,
                ..disabled.traffic_model_params()
            },
        )
        .unwrap();

    for _ in 0..500 {
        enabled.step(0.02).unwrap();
        disabled.step(0.02).unwrap();
        assert!(!disabled.ego_contact_active());
    }
    assert_eq!(enabled.vehicles()[0].lane_index, 0);
    assert_eq!(disabled.vehicles()[0].lane_index, 1);
    assert!(disabled.vehicles()[0].speed < 0.35);
}

#[test]
fn heterogeneous_traffic_mixes_driver_styles_safely() {
    use DriverStyle::{Aggressive, Cautious, SlowReaction, Standard};

    let mut network = red_light_approach_network();
    let lane = network.driving_lanes[0].clone();
    network.driving_lanes = (0..24)
        .map(|index| {
            let mut lane = lane.clone();
            lane.index = index;
            lane.key.road_id = index.to_string();
            for point in &mut lane.polyline {
                point.y += index as f64 * 20.0;
            }
            lane
        })
        .collect();
    network.entry_lanes = (0..24).collect();
    network.exit_lanes = network.entry_lanes.clone();
    network.bounds_max.y += 23.0 * 20.0;

    let config = TrafficFlowConfig::default();
    assert_eq!(config.heterogeneity, 0.35);
    assert!(
        OpenWorldTraffic::new(
            network.clone(),
            TrafficFlowConfig {
                heterogeneity: 1.01,
                ..config
            },
            42,
        )
        .is_err()
    );
    let mut traffic = OpenWorldTraffic::new(
        network.clone(),
        TrafficFlowConfig {
            heterogeneity: 0.0,
            ..config
        },
        42,
    )
    .unwrap();
    assert_eq!(traffic.vehicles().len(), 24);
    assert!(
        traffic
            .vehicles()
            .iter()
            .all(|car| car.driver_profile == DriverProfile::default())
    );
    for invalid in [-0.01, 1.01, f64::NAN, f64::INFINITY] {
        assert!(traffic.set_traffic_heterogeneity(invalid).is_err());
        assert_eq!(traffic.traffic_heterogeneity(), 0.0);
    }
    traffic.set_traffic_heterogeneity(0.5).unwrap();
    for car in traffic.vehicles() {
        let full = sample_driver_profile(car.id, 1.0);
        assert_eq!(car.driver_profile.style, full.style);
        assert!((car.driver_profile.speed_scale - (1.0 + full.speed_scale) * 0.5).abs() < 1e-12);
        assert_eq!(
            car.driver_profile.reaction_delay_s,
            full.reaction_delay_s * 0.5
        );
    }
    let config = TrafficFlowConfig {
        heterogeneity: 1.0,
        ..config
    };
    let mut cruise = OpenWorldTraffic::new(network.clone(), config, 42).unwrap();
    traffic.set_traffic_heterogeneity(1.0).unwrap();
    for (updated, spawned) in traffic.vehicles().iter().zip(cruise.vehicles()) {
        assert_eq!(updated.driver_profile, spawned.driver_profile);
    }
    cruise.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Green));
    for _ in 0..225 {
        cruise.step(0.02).unwrap();
    }
    let driver = |style| {
        cruise
            .vehicles()
            .iter()
            .find(|car| car.driver_profile.style == style)
            .unwrap()
    };
    let (cautious_speed, aggressive_speed) = (driver(Cautious).speed, driver(Aggressive).speed);
    let (slow_id, slow_speed) = (driver(SlowReaction).id, driver(SlowReaction).speed);
    let (standard_id, standard_speed) = (driver(Standard).id, driver(Standard).speed);
    assert!(aggressive_speed - cautious_speed > 2.0);
    assert!((0.45..=0.75).contains(&driver(SlowReaction).driver_profile.reaction_delay_s));
    // Begin a perception interval at the light change while both drivers are cruising.
    cruise.set_traffic_heterogeneity(0.0).unwrap();
    cruise.set_traffic_heterogeneity(1.0).unwrap();
    cruise.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
    cruise.step(0.02).unwrap();
    assert_eq!(cruise.vehicles()[(slow_id - 1) as usize].speed, slow_speed);
    assert!(cruise.vehicles()[(standard_id - 1) as usize].speed < standard_speed);
    for _ in 0..500 {
        cruise.step(0.02).unwrap();
        assert_eq!(cruise.vehicles().len(), 24);
        assert!(cruise.vehicles().iter().all(|car| car.s_along_lane <= 78.5));
    }
    let slow = &cruise.vehicles()[(slow_id - 1) as usize];
    assert!(slow.speed < 0.1 && slow.brake_light);

    let mut following = OpenWorldTraffic::new(
        network,
        TrafficFlowConfig {
            target_vehicle_count: 48,
            ..config
        },
        42,
    )
    .unwrap();
    following.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Green));
    for _ in 0..150 {
        following.step(0.02).unwrap();
    }
    let gap_behind_standard_leader = |style| {
        following.vehicles()[..24]
            .iter()
            .zip(&following.vehicles()[24..])
            .find(|(follower, leader)| {
                follower.driver_profile.style == style && leader.driver_profile.style == Standard
            })
            .map(|(follower, leader)| {
                assert_eq!(follower.lane_index, leader.lane_index);
                assert_eq!(leader.speed, config.cruise_speed_mps);
                leader.s_along_lane - follower.s_along_lane
            })
            .unwrap()
    };
    assert!(gap_behind_standard_leader(Cautious) > gap_behind_standard_leader(Aggressive) + 2.0);

    assert_traffic_runs_without_deadlock_or_overlap(&[TrafficModelPreset::IdmStandard], 1.0);
}

fn assert_traffic_runs_without_deadlock_or_overlap(
    presets: &[TrafficModelPreset],
    heterogeneity: f64,
) {
    for map_name in ["ScenarioBasic", "USCityBlockBidirectional"] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../.local/maps/{map_name}/{map_name}.xodr"));
        if !path.exists() {
            continue;
        }
        let map = parse_xodr_file(&path).expect("parse real map");
        let network = RoadNetwork::from_opendrive(&map, 2.5).expect("build real map");
        for &preset in presets {
            let config = TrafficFlowConfig {
                traffic_model: preset,
                heterogeneity,
                ..TrafficFlowConfig::default()
            };
            let footprint = Footprint::Rectangle {
                length: config.vehicle_length,
                width: config.vehicle_width,
            };
            let mut traffic = OpenWorldTraffic::new(network.clone(), config, 2026)
                .expect("spawn real map traffic");
            let mut window_speed = 0.0;
            for tick in 1..=1_500 {
                traffic.step(0.02).expect("step real map traffic");
                assert!(
                    !traffic.ego_contact_active(),
                    "{map_name} {preset:?} contact at tick {tick}"
                );
                for (index, car) in traffic.vehicles().iter().enumerate() {
                    assert_eq!(
                        car.driver_profile,
                        sample_driver_profile(car.id, heterogeneity)
                    );
                    window_speed += car.speed;
                    for other in &traffic.vehicles()[index + 1..] {
                        assert!(
                            are_vertically_separated(
                                car.pose.position.z,
                                config.vehicle_height,
                                other.pose.position.z,
                                config.vehicle_height
                            ) || !footprints_overlap(footprint, car.pose, footprint, other.pose),
                            "{map_name} {preset:?} overlap at tick {tick}: {} / {}",
                            car.id,
                            other.id,
                        );
                    }
                }
                if tick % 500 == 0 {
                    assert!(
                        window_speed / (500 * config.target_vehicle_count) as f64 > 1.0,
                        "{map_name} {preset:?} stalled at tick {tick}"
                    );
                    window_speed = 0.0;
                }
            }
        }
    }
}

#[test]
fn krauss_and_gipps_use_their_speed_envelopes() {
    use TrafficModelPreset::{Gipps, Krauss};

    // The leader continues braking, while the follower spends one second
    // reaching the target speed and then brakes to rest (SUMO ballistic).
    let b = 4.5_f64 * 0.68;
    let available = 9.0 - 2.5 - 0.001 + 4.0_f64.powi(2) / (2.0 * b);
    let krauss = ((b * 0.5).powi(2) + b * (2.0 * available - 8.0)).sqrt() - b * 0.5;
    for (model, expected_safe, expected_free) in [
        (Krauss, krauss, 8.48),
        (Gipps, 3.323_413_371_312_564, 8.246_227_799_541_77),
    ] {
        let safe = model.next_speed(8.0, 13.0, 9.0, 4.0, 0.68, 0.2);
        let free = model.next_speed(8.0, 13.0, f64::INFINITY, 0.0, 0.68, 0.2);
        let expected_tick = 8.0 + (expected_safe - 8.0) * 0.2;
        assert!((safe - expected_tick).abs() < 1e-10, "{model:?}: {safe}");
        assert!((free - expected_free).abs() < 1e-10, "{model:?}: {free}");
        assert_eq!(
            model.next_speed(8.0, 0.0, f64::INFINITY, 0.0, 0.68, 0.2),
            8.0 - model.default_params().comfort_decel * 0.68 * 0.2
        );
        assert_eq!(model.next_speed(8.0, 13.0, 2.5, 0.0, 0.68, 0.2), 0.0);
    }
}

#[test]
fn gipps_free_acceleration_scales_with_the_tick() {
    let model = TrafficModelPreset::Gipps;
    for initial in [0.0, 2.0, 5.0, 10.0] {
        let mut previous_accel = None::<f64>;
        for dt in [0.001, 0.02, 0.1, 1.0] {
            let speed = model.next_speed(initial, 13.0, f64::INFINITY, initial, 1.0, dt);
            let acceleration = (speed - initial) / dt;
            assert!(acceleration > 0.0 && acceleration <= model.default_params().max_accel);
            if let Some(previous) = previous_accel {
                assert!((acceleration - previous).abs() < 1e-9);
            }
            previous_accel = Some(acceleration);
        }
    }
}

#[test]
fn stopped_traffic_builds_acceleration_gradually_when_the_light_turns_green() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 2,
        heterogeneity: 0.0,
        traffic_model: TrafficModelPreset::Gipps,
        ..Default::default()
    };
    let mut flow = OpenWorldTraffic::new(red_light_approach_network(), config, 42).unwrap();
    flow.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
    let dt = 0.02;
    for _ in 0..1300 {
        flow.step(dt).unwrap();
    }
    let mut leader = flow.vehicles()[1].clone();
    assert!(leader.speed < 0.01 && leader.brake_light);
    flow.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Green));
    let mut previous_accel = 0.0;
    for _ in 0..12 {
        flow.step(dt).unwrap();
        let next = &flow.vehicles()[1];
        let acceleration = (next.speed - leader.speed) / dt;
        assert!(acceleration > previous_accel && acceleration <= previous_accel + 2.4 * dt + 1e-9);
        assert!(!next.brake_light);
        previous_accel = acceleration;
        leader = next.clone();
    }
    assert!(previous_accel > 0.5);
}

#[test]
fn sharp_turns_slow_traffic_before_entry_and_signal_in_both_directions() {
    use std::f64::consts::FRAC_PI_2;

    for direction in [-1.0, 1.0] {
        let radius = 12.5;
        let end_y = direction * radius;
        let end_heading = direction * FRAC_PI_2;
        let arc_length = radius * FRAC_PI_2;
        let curvature = direction / radius;
        let lanes = |next| {
            let link = if next {
                r#"<link><successor id="-1"/></link>"#
            } else {
                ""
            };
            format!(
                r#"<lanes><laneOffset s="0" a="1.75" b="0" c="0" d="0"/>
                <laneSection s="0"><right><lane id="-1" type="driving">{link}
                <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes>"#
            )
        };
        let through = lanes(true);
        let exit = lanes(false);
        let map = parse_xodr(&format!(
            r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
            <road id="1" length="65" junction="-1">
            <link><successor elementType="road" elementId="2" contactPoint="start"/></link>
            <planView><geometry s="0" x="-65" y="0" hdg="0" length="65"><line/></geometry></planView>{through}</road>
            <road id="2" length="{arc_length}" junction="-1">
            <link><successor elementType="road" elementId="3" contactPoint="start"/></link>
            <planView><geometry s="0" x="0" y="0" hdg="0" length="{arc_length}">
            <arc curvature="{curvature}"/></geometry></planView>{through}</road>
            <road id="3" length="85" junction="-1">
            <planView><geometry s="0" x="{radius}" y="{end_y}" hdg="{end_heading}" length="85"><line/></geometry></planView>{exit}</road>
            </OpenDRIVE>"#
        )).unwrap();
        let network = RoadNetwork::from_opendrive(&map, 2.5).unwrap();
        let config = TrafficFlowConfig {
            target_vehicle_count: 1,
            heterogeneity: 0.0,
            ..Default::default()
        };
        let mut flow = OpenWorldTraffic::new(network, config, 2026).unwrap();
        let mut brake_before_turn = false;
        let mut signalled_before_turn = false;
        let mut curve_samples = 0;
        let mut recovered = false;
        for _ in 0..900 {
            let before = flow.vehicles()[0].speed;
            flow.step(0.02).unwrap();
            let car = &flow.vehicles()[0];
            if car.id != 1 {
                break;
            }
            assert!(
                (before - car.speed).abs() <= 0.16,
                "abrupt speed change: {car:?}"
            );
            if car.lane_index == 0 {
                brake_before_turn |= car.brake_light && car.speed < before;
                signalled_before_turn |= if direction > 0.0 {
                    car.left_blinker && !car.right_blinker
                } else {
                    car.right_blinker && !car.left_blinker
                };
            } else if car.lane_index == 1 {
                assert!(car.speed <= 6.1, "curve entered too quickly: {car:?}");
                curve_samples += 1;
            } else {
                recovered |= car.speed > 8.5;
            }
        }
        assert!(brake_before_turn && signalled_before_turn && curve_samples > 50 && recovered);
    }
}

#[test]
fn krauss_and_gipps_classic_models_run_without_deadlock_or_overlap() {
    use TrafficModelPreset::{Gipps, Krauss};

    let presets = [Krauss, Gipps];
    let network = red_light_approach_network();
    for preset in presets {
        assert_eq!(preset.as_str().parse::<TrafficModelPreset>(), Ok(preset));
        let config = TrafficFlowConfig {
            target_vehicle_count: 2,
            min_spawn_clearance_m: 8.0,
            traffic_model: preset,
            heterogeneity: 0.0,
            ..TrafficFlowConfig::default()
        };
        let footprint = Footprint::Rectangle {
            length: config.vehicle_length,
            width: config.vehicle_width,
        };
        let brake_stations = [
            EnvironmentState::clear(),
            EnvironmentState::rain(),
            EnvironmentState::snow(),
        ]
        .map(|environment| {
            let mut traffic = OpenWorldTraffic::new(network.clone(), config, 42)
                .expect("spawn leader and follower");
            traffic.set_environment(environment).unwrap();
            traffic.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
            let (mut first_brake, mut slowed_for_leader) = (None, false);
            for _ in 0..500 {
                traffic.step(0.05).expect("step red-light traffic");
                let [follower, leader] = traffic.vehicles() else {
                    panic!("expected both vehicles to remain on the red-light approach");
                };
                assert!(!traffic.ego_contact_active());
                assert!(!footprints_overlap(
                    footprint,
                    follower.pose,
                    footprint,
                    leader.pose
                ));
                assert!(leader.s_along_lane - follower.s_along_lane >= config.vehicle_length);
                assert!(
                    leader.speed <= config.cruise_speed_mps
                        && follower.speed <= config.cruise_speed_mps
                );
                assert!(
                    leader.s_along_lane <= 78.5,
                    "{preset:?} crossed the stop line"
                );
                if leader.brake_light {
                    first_brake.get_or_insert(leader.s_along_lane);
                } else if first_brake.is_none() && follower.speed < leader.speed {
                    slowed_for_leader = true;
                }
            }
            assert!(slowed_for_leader, "{preset:?} did not slow for its leader");
            assert!(traffic.vehicles().iter().all(|car| car.speed < 0.05));
            first_brake.expect("the leader must brake for red")
        });
        assert!(
            brake_stations[2] < brake_stations[1] && brake_stations[1] < brake_stations[0],
            "{preset:?} should brake progressively earlier in rain and snow: {brake_stations:?}"
        );
    }
    assert_traffic_runs_without_deadlock_or_overlap(&presets, 0.35);
}

#[test]
fn weather_presets_and_surface_patches_respect_elevation() {
    let rain = EnvironmentState::rain();
    assert_eq!(rain.global_friction_scale, 0.68);
    assert_eq!(EnvironmentState::snow().global_friction_scale, 0.42);
    let ice = SurfacePatch {
        center: Vec3::ZERO,
        shape: SurfacePatchShape::Circle { radius: 4.0 },
        z_min: -0.1,
        z_max: 0.1,
        friction_scale: 0.25,
    };
    let bridge = SurfacePatch {
        center: Vec3::new(0.0, 0.0, 6.0),
        shape: SurfacePatchShape::Box {
            half_extents: Vec2::new(2.0, 1.0),
        },
        z_min: 5.9,
        z_max: 6.1,
        friction_scale: 0.5,
    };
    let mut sim = Simulation::new_empty(SimulationConfig::default()).expect("empty world");
    sim.set_environment(rain).expect("set rain");
    sim.set_surface_patches(vec![ice, bridge])
        .expect("set patches");
    assert_eq!(sim.snapshot().environment, rain);
    assert_eq!(sim.effective_friction_at(Vec3::ZERO), 0.25);
    assert_eq!(sim.effective_friction_at(Vec3::new(2.0, 1.0, 6.0)), 0.5);
    assert_eq!(sim.effective_friction_at(Vec3::new(0.0, 0.0, 3.0)), 0.68);
    assert_eq!(sim.effective_friction_at(Vec3::new(5.0, 0.0, 0.0)), 0.68);
    assert!(
        sim.set_environment(EnvironmentState {
            global_friction_scale: f64::NAN,
            ..rain
        })
        .is_err()
    );
    assert_eq!(sim.snapshot().environment, rain);
}

#[test]
fn opendrive_pedestrians_patrol_and_crosswalk_compliance() {
    for name in [
        "ScenarioBasic",
        "USCityBlockBidirectional",
        "SyntheticCrosswalk",
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../.local/maps/{name}/{name}.xodr"));
        let network = if path.exists() {
            RoadNetwork::from_opendrive(&parse_xodr_file(&path).expect("parse pedestrian map"), 2.5)
                .expect("build pedestrian map")
        } else if name == "SyntheticCrosswalk" {
            pedestrian_test_network()
        } else {
            continue;
        };
        let config = TrafficFlowConfig {
            target_vehicle_count: 1,
            ..Default::default()
        };
        let mut flow = OpenWorldTraffic::new(network, config, 2026).expect("spawn pedestrians");
        assert!(
            !flow.pedestrians().is_empty(),
            "{name}: no pedestrians spawned"
        );
        let initial = flow.pedestrians().to_vec();
        flow.set_ego_external_physics(true)
            .expect("enable ego physics");
        flow.sync_ego_pose(Pose3::planar(1_000.0, 1_000.0, 0.0), Vec3::ZERO)
            .expect("park ego away");
        for group in [SignalGroup::NorthSouth, SignalGroup::EastWest] {
            flow.set_signal_override(group, Some(SignalColor::Red));
        }
        for _ in 0..120 {
            flow.step(0.05).expect("step under red");
            for p in flow.pedestrians() {
                p.pose
                    .validate_finite("pedestrian pose")
                    .expect("finite pose");
                assert!((0.0..=1.45).contains(&p.speed));
                assert!(!matches!(
                    p.behavior,
                    PedestrianBehaviorState::Crossing { .. }
                ));
            }
        }
        assert!(
            flow.pedestrians()
                .iter()
                .zip(&initial)
                .any(|(p, start)| p.pose.position != start.pose.position)
        );
        let waiting = flow
            .pedestrians()
            .iter()
            .find(|p| {
                matches!(
                    p.behavior,
                    PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                )
            })
            .unwrap_or_else(|| panic!("{name}: no pedestrian waited at a crosswalk"))
            .clone();
        flow.step(0.05).expect("remain at red");
        assert_eq!(
            flow.pedestrians().iter().find(|p| p.id == waiting.id),
            Some(&waiting)
        );
        for group in [SignalGroup::NorthSouth, SignalGroup::EastWest] {
            flow.set_signal_override(group, Some(SignalColor::Green));
        }
        let mut contact_target = None;
        for _ in 0..300 {
            flow.step(0.05).expect("step under green");
            for p in flow.pedestrians() {
                p.pose
                    .validate_finite("pedestrian pose")
                    .expect("finite pose");
                assert!((0.0..=1.45).contains(&p.speed));
            }
            contact_target = flow
                .pedestrians()
                .iter()
                .find(|p| {
                    let PedestrianBehaviorState::Crossing { crosswalk_id, .. } = p.behavior else {
                        return false;
                    };
                    let center = flow.network().crosswalks[crosswalk_id as usize].center;
                    (p.pose.position.x - center.x).hypot(p.pose.position.y - center.y) < 1.0
                        && (p.id == flow.pedestrians()[0].id
                            || flow.pedestrians().iter().all(|other| {
                                p.id == other.id
                                    || (p.pose.position.x - other.pose.position.x)
                                        .hypot(p.pose.position.y - other.pose.position.y)
                                        > 3.0
                            }))
                })
                .map(|p| (p.id, p.pose));
            if contact_target.is_some() {
                break;
            }
        }
        let (pedestrian_id, pose) =
            contact_target.unwrap_or_else(|| panic!("{name}: no pedestrian crossed on green"));
        assert!(flow.vehicles().iter().all(|v| v.id != pedestrian_id));
        let above = Pose3 {
            position: Vec3::new(pose.position.x, pose.position.y, pose.position.z + 8.0),
            ..pose
        };
        flow.sync_ego_pose(above, Vec3::ZERO)
            .expect("sync above crossing");
        flow.step(0.02).expect("step above pedestrian");
        assert_eq!(flow.ego_contact_other_id(), None);
        flow.sync_ego_pose(pose, Vec3::ZERO)
            .expect("sync onto crossing");
        flow.step(0.02).expect("step at pedestrian elevation");
        assert_eq!(flow.ego_contact_other_id(), Some(pedestrian_id), "{name}");
        flow.clear_ego_contact().expect("clear pedestrian contact");
        flow.sync_ego_pose(Pose3::planar(1_000.0, 1_000.0, 0.0), Vec3::ZERO)
            .expect("move ego away from crossing");
        let source = flow
            .pedestrians()
            .iter()
            .find(|p| p.id == pedestrian_id)
            .unwrap()
            .sidewalk_index;
        for group in [SignalGroup::NorthSouth, SignalGroup::EastWest] {
            flow.set_signal_override(group, Some(SignalColor::Red));
        }
        let mut finished = false;
        for _ in 0..300 {
            flow.step(0.05)
                .expect("finish crossing after signal changes");
            let p = flow
                .pedestrians()
                .iter()
                .find(|p| p.id == pedestrian_id)
                .unwrap();
            if p.sidewalk_index != source
                && matches!(p.behavior, PedestrianBehaviorState::SidewalkWalk { .. })
            {
                finished = true;
                break;
            }
        }
        assert!(
            finished,
            "{name}: pedestrian did not reach the opposite sidewalk"
        );
    }
}

#[test]
fn opendrive_automatic_vehicle_waits_for_crossing_pedestrians() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        ..Default::default()
    };
    let mut flow =
        OpenWorldTraffic::new(pedestrian_test_network(), config, 2026).expect("spawn traffic");
    flow.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Green));
    let mut saw_brake = false;
    let mut saw_passage = false;
    for _ in 0..350 {
        flow.step(0.05).expect("step traffic");
        assert!(!flow.ego_contact_active());
        let car = &flow.vehicles()[0];
        saw_brake |=
            car.id == 1 && car.brake_light && car.speed < 1.0 && car.pose.position.x < 47.0;
        saw_passage |= car.id == 1 && car.pose.position.x > 50.0;
    }
    assert!(saw_brake, "vehicle did not slow for crossing pedestrians");
    assert!(
        saw_passage,
        "vehicle did not continue after pedestrians cleared"
    );
}

fn pedestrian_test_network() -> RoadNetwork {
    let map = parse_xodr(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="80" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
        <lanes><laneSection s="0">
        <left><lane id="1" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane></left>
        <right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane></right>
        </laneSection></lanes>
        <objects><object id="1" type="crosswalk" s="47" t="-1.75" zOffset="0"
        hdg="1.5707963267948966" length="5.5" width="3" height="0"/></objects>
        </road></OpenDRIVE>"#).expect("parse crossing");
    RoadNetwork::from_opendrive(&map, 2.5).expect("build crossing")
}

fn red_light_approach_network() -> RoadNetwork {
    let map = parse_xodr(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="80" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes>
        <signals><signal id="1" dynamic="yes" s="78" t="0" zOffset="0" orientation="+" type="1000001"/></signals>
        </road></OpenDRIVE>"#).expect("parse approach");
    RoadNetwork::from_opendrive(&map, 2.5).expect("build approach")
}

#[test]
fn slippery_roads_brake_earlier_at_a_red_light() {
    let network = red_light_approach_network();
    let braking_station = |environment, patches| {
        let config = TrafficFlowConfig {
            target_vehicle_count: 1,
            ..Default::default()
        };
        let mut traffic =
            OpenWorldTraffic::new(network.clone(), config, 42).expect("initialize approach");
        traffic.set_environment(environment).unwrap();
        traffic.set_surface_patches(patches).unwrap();
        traffic.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
        for _ in 0..180 {
            traffic.step(0.05).unwrap();
            let car = &traffic.vehicles()[0];
            if car.brake_light {
                return car.s_along_lane;
            }
        }
        panic!("car did not brake");
    };
    let clear = braking_station(EnvironmentState::clear(), Vec::new());
    let rain = braking_station(EnvironmentState::rain(), Vec::new());
    let snow = braking_station(EnvironmentState::snow(), Vec::new());
    let ice = braking_station(
        EnvironmentState::clear(),
        vec![SurfacePatch {
            center: Vec3::new(40.0, 0.0, 0.0),
            shape: SurfacePatchShape::Box {
                half_extents: Vec2::new(40.0, 5.0),
            },
            z_min: -0.1,
            z_max: 0.1,
            friction_scale: 0.25,
        }],
    );
    assert!(
        ice < snow && snow < rain && rain < clear,
        "braking stations: {ice}, {snow}, {rain}, {clear}"
    );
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
