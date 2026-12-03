use std::{collections::BTreeMap, path::Path, time::Instant};

use movara_core::contact::footprints_overlap;
use movara_core::{
    ConflictKind, Footprint, OpenWorldTraffic, Pose3, RoadNetwork, SignalColor, SignalGroup,
    TrafficFlowConfig, TrafficModelPreset, Vec3, are_vertically_separated, parse_xodr,
    parse_xodr_file,
};

const PRESETS: [TrafficModelPreset; 5] = [
    TrafficModelPreset::IdmStandard,
    TrafficModelPreset::IdmCautious,
    TrafficModelPreset::IdmAggressive,
    TrafficModelPreset::Krauss,
    TrafficModelPreset::Gipps,
];

fn road(id: usize, x: f64, y: f64, heading: f64, length: f64, successor: Option<usize>) -> String {
    let (link, lane_link) = successor.map_or_else(
        || (String::new(), String::new()),
        |next| (
            format!(r#"<link><successor elementType="road" elementId="{next}" contactPoint="start"/></link>"#),
            r#"<link><successor id="-1"/></link>"#.to_owned(),
        ),
    );
    format!(
        r#"<road id="{id}" length="{length}" junction="-1">{link}
        <planView><geometry s="0" x="{x}" y="{y}" hdg="{heading}" length="{length}"><line/></geometry></planView>
        <lanes><laneOffset s="0" a="1.75" b="0" c="0" d="0"/>
        <laneSection s="0"><right><lane id="-1" type="driving">{lane_link}
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes></road>"#
    )
}

fn network(roads: &[String]) -> RoadNetwork {
    let xml = format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{}</OpenDRIVE>"#,
        roads.concat(),
    );
    RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.5).unwrap()
}

fn oblique() -> RoadNetwork {
    let diagonal = 40.0 * 2.0_f64.sqrt();
    network(&[
        road(1, -40.0, 0.0, 0.0, 80.0, None),
        road(
            2,
            -40.0,
            -40.0,
            std::f64::consts::FRAC_PI_4,
            2.0 * diagonal,
            None,
        ),
    ])
}

fn y_merge() -> RoadNetwork {
    let angle = 8.0_f64.to_radians();
    let (x, y) = (-60.0 * angle.cos(), 60.0 * angle.sin());
    network(&[
        road(1, x, -y, angle, 60.0, Some(3)),
        road(2, x, y, -angle, 60.0, Some(3)),
        road(3, 0.0, 0.0, 0.0, 80.0, None),
    ])
}

#[test]
fn conflict_graph_builds_fast_and_finds_real_junction_zones() {
    let parallel = network(&[
        road(1, 0.0, 0.0, 0.0, 80.0, None),
        road(2, 0.0, 2.22, 0.0, 80.0, None),
    ]);
    assert!(parallel.lane_conflicts(0).is_empty() && parallel.lane_conflicts(1).is_empty());
    let crossing = oblique();
    let zones = crossing.conflict_graph().lane_conflicts(0);
    assert_eq!(zones.len(), 1);
    assert_eq!(zones[0].kind, ConflictKind::Crossing);
    assert!((zones[0].my_s_enter..zones[0].my_s_exit).contains(&40.0));
    let overpass = road(2, -40.0, -40.0, std::f64::consts::FRAC_PI_4, 120.0, None).replace(
        "<lanes>",
        r#"<elevationProfile><elevation s="0" a="3" b="0" c="0" d="0"/></elevationProfile><lanes>"#,
    );
    let separated = network(&[road(1, -40.0, 0.0, 0.0, 80.0, None), overpass]);
    assert!(separated.lane_conflicts(0).is_empty());
    let merging = y_merge();
    assert_eq!(merging.lane_conflicts(0)[0].kind, ConflictKind::Merging);
    assert!(
        merging.lane_conflicts(2).is_empty(),
        "direct upstream lanes must be excluded"
    );

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/maps");
    let mut found = (false, false);
    for name in [
        "ScenarioBasic",
        "TunnelAndBridge",
        "USCityBlockBidirectional",
    ] {
        let path = root.join(name).join(format!("{name}.xodr"));
        if !path.is_file() {
            continue;
        }
        let map = parse_xodr_file(&path).unwrap();
        let start = Instant::now();
        let network = RoadNetwork::from_opendrive(&map, 2.5).unwrap();
        let elapsed = start.elapsed();
        let mut count = 0;
        for lane in &network.driving_lanes {
            let zones = network.lane_conflicts(lane.index);
            assert!(
                zones
                    .windows(2)
                    .all(|pair| pair[0].my_s_enter <= pair[1].my_s_enter)
            );
            for zone in zones {
                assert!(zone.my_s_enter < zone.my_s_exit && zone.my_s_exit <= lane.length);
                assert!(
                    network
                        .lane_conflicts(zone.other_lane)
                        .iter()
                        .any(|reverse| {
                            reverse.other_lane == lane.index
                                && reverse.my_s_enter == zone.other_s_enter
                                && reverse.my_s_exit == zone.other_s_exit
                                && reverse.kind == zone.kind
                        })
                );
                found.0 |= zone.kind == ConflictKind::Crossing;
                found.1 |= zone.kind == ConflictKind::Merging;
                count += 1;
            }
        }
        assert!(count > 0, "{name}: no geometrical conflicts");
        println!("{name}: {count} directed zones in {elapsed:?}");
        assert!(
            elapsed.as_millis() < 50,
            "{name}: offline graph build took {elapsed:?}"
        );
    }
    if root.is_dir() {
        assert_eq!(found, (true, true));
    }
}

#[test]
fn synthetic_oblique_and_y_merge_no_deadlock_or_overlap() {
    for (name, network) in [("45-degree crossing", oblique()), ("Y merge", y_merge())] {
        for traffic_model in PRESETS {
            let config = TrafficFlowConfig {
                target_vehicle_count: 8,
                traffic_model,
                heterogeneity: 1.0,
                ..TrafficFlowConfig::default()
            };
            let mut world = OpenWorldTraffic::new(network.clone(), config, 2026).unwrap();
            let mut anchors = BTreeMap::new();
            for tick in 1..=1_000 {
                world.step(0.02).unwrap();
                assert_no_overlap(&world, config);
                for vehicle in world.vehicles() {
                    let (point, since) = anchors
                        .entry(vehicle.id)
                        .or_insert((vehicle.pose.position, tick));
                    if (point.x - vehicle.pose.position.x).hypot(point.y - vehicle.pose.position.y)
                        > 0.1
                    {
                        (*point, *since) = (vehicle.pose.position, tick);
                    }
                    assert!(
                        tick - *since < 500,
                        "{name} {traffic_model:?}: stalled {vehicle:?}"
                    );
                }
            }
            assert!(
                world.total_despawned() > 0,
                "{name} {traffic_model:?}: no completed trips"
            );
        }
    }
}

#[test]
fn real_maps_with_full_driver_diversity() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/maps");
    for (name, steps) in [
        ("ScenarioBasic", 1_500),
        ("TunnelAndBridge", 12_000),
        ("USCityBlockBidirectional", 1_500),
    ] {
        let path = root.join(name).join(format!("{name}.xodr"));
        if !path.is_file() {
            continue;
        }
        let network = RoadNetwork::from_opendrive(&parse_xodr_file(&path).unwrap(), 2.5).unwrap();
        for traffic_model in PRESETS {
            let config = TrafficFlowConfig {
                traffic_model,
                heterogeneity: 1.0,
                ..TrafficFlowConfig::default()
            };
            let mut world = OpenWorldTraffic::new(network.clone(), config, 2026).unwrap();
            let mut anchors = BTreeMap::new();
            let (mut speed_sum, mut samples) = (0.0, 0);
            for tick in 1..=steps {
                world.step(0.02).unwrap();
                assert_no_overlap(&world, config);
                let signals = world.signal_snapshot();
                for vehicle in world.vehicles() {
                    if tick > steps - 500 {
                        speed_sum += vehicle.speed;
                        samples += 1;
                    }
                    let lane = &world.network().driving_lanes[vehicle.lane_index];
                    let waiting_at_signal = lane.signal_group.is_some_and(|group| match group {
                        SignalGroup::NorthSouth => signals.north_south != SignalColor::Green,
                        SignalGroup::EastWest => signals.east_west != SignalColor::Green,
                    });
                    let (point, green_ticks) = anchors
                        .entry(vehicle.id)
                        .or_insert((vehicle.pose.position, 0));
                    if (point.x - vehicle.pose.position.x).hypot(point.y - vehicle.pose.position.y)
                        > 0.1
                    {
                        (*point, *green_ticks) = (vehicle.pose.position, 0);
                    } else if !waiting_at_signal && lane.speed_limit > 0.0 {
                        *green_ticks += 1;
                    }
                    assert!(
                        *green_ticks < 500,
                        "{name} {traffic_model:?} step {tick}: stalled {:?} {vehicle:?}",
                        lane.key
                    );
                }
            }
            let mean = speed_sum / f64::from(samples);
            assert!(
                mean > 3.0,
                "{name} {traffic_model:?}: last window mean speed {mean}"
            );
        }
    }
}

#[test]
fn safety_filter_stops_npc_for_off_lane_external_ego() {
    let net = network(&[road(1, 0.0, 0.0, 0.0, 150.0, None)]);
    let config = TrafficFlowConfig {
        target_vehicle_count: 2,
        heterogeneity: 0.0,
        ..TrafficFlowConfig::default()
    };
    let mut world = OpenWorldTraffic::new(net, config, 42).unwrap();
    world.set_ego_external_physics(true).unwrap();
    let ego = Pose3::planar(45.0, 1.2, std::f64::consts::FRAC_PI_2);
    world.sync_ego_pose(ego, Vec3::ZERO).unwrap();
    let npc = world.vehicles()[1].id;
    let mut braking_while_moving = false;
    for _ in 0..600 {
        world.step(0.02).unwrap();
        assert_eq!(world.vehicles()[0].pose, ego);
        assert!(!world.ego_contact_active());
        assert_no_overlap(&world, config);
        let car = &world.vehicles()[1];
        assert_eq!(car.id, npc);
        braking_while_moving |= car.brake_light && car.speed > 0.5;
    }
    let stopped = &world.vehicles()[1];
    assert!(
        braking_while_moving && stopped.brake_light && stopped.speed < 0.1,
        "{stopped:?}"
    );
    assert!(
        (39.0..42.0).contains(&stopped.pose.position.x),
        "{stopped:?}"
    );
    let collision = stopped.pose;
    world.sync_ego_pose(collision, Vec3::ZERO).unwrap();
    world.step(0.02).unwrap();
    assert_eq!(world.vehicles()[0].pose, collision);
    assert_eq!(world.ego_contact_other_id(), Some(npc));
}

#[test]
fn safety_filter_checks_the_sweep_after_crossing_a_lane_boundary() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 2,
        heterogeneity: 0.0,
        ..TrafficFlowConfig::default()
    };
    let mut world = OpenWorldTraffic::new(y_merge(), config, 42).unwrap();
    world.set_ego_external_physics(true).unwrap();
    let ego = Pose3::planar(20.0, 0.7, std::f64::consts::FRAC_PI_2);
    world.sync_ego_pose(ego, Vec3::ZERO).unwrap();
    // Unconstrained travel would reach 35 m on the downstream lane, beyond the ego.
    world.step(8.0).unwrap();
    assert_no_overlap(&world, config);
    let npc = &world.vehicles()[1];
    assert_eq!(npc.lane_index, 2);
    assert!(
        (15.0..17.0).contains(&npc.s_along_lane) && npc.brake_light,
        "{npc:?}"
    );
}

fn assert_no_overlap(world: &OpenWorldTraffic, config: TrafficFlowConfig) {
    let footprint = Footprint::Rectangle {
        length: config.vehicle_length,
        width: config.vehicle_width,
    };
    let cars = world.vehicles();
    for (index, car) in cars.iter().enumerate() {
        for other in &cars[index + 1..] {
            assert!(
                are_vertically_separated(
                    car.pose.position.z,
                    config.vehicle_height,
                    other.pose.position.z,
                    config.vehicle_height
                ) || !footprints_overlap(footprint, car.pose, footprint, other.pose),
                "same-level overlap: {car:?} / {other:?}"
            );
        }
    }
}
