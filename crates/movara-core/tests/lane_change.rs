use std::{collections::BTreeMap, path::Path};

use movara_core::contact::footprints_overlap;
use movara_core::{
    Footprint, HazardKind, OpenWorldTraffic, RoadNetwork, SignalColor, SignalGroup,
    TrafficFlowConfig, TrafficModelPreset, are_vertically_separated, parse_xodr, parse_xodr_file,
};

const DT: f64 = 0.02;
const WIDTH: &str = r#"<width sOffset="0" a="3.5" b="0" c="0" d="0"/>"#;

#[allow(clippy::too_many_arguments)]
fn road(
    id: usize,
    junction: i32,
    x: f64,
    y: f64,
    length: f64,
    links: &str,
    lanes: &str,
    signals: &str,
) -> String {
    format!(
        r#"<road id="{id}" length="{length}" junction="{junction}">{links}
        <planView><geometry s="0" x="{x}" y="{y}" hdg="0" length="{length}"><line/></geometry></planView>
        <lanes><laneSection s="0">{lanes}</laneSection></lanes>{signals}</road>"#
    )
}

fn lane(id: i32) -> String {
    format!(r#"<lane id="{id}" type="driving">{WIDTH}</lane>"#)
}

fn network(roads: &str) -> RoadNetwork {
    let xml = format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{roads}</OpenDRIVE>"#);
    RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.0).unwrap()
}

fn straight(two_lanes: bool, signal: bool) -> RoadNetwork {
    let second = if two_lanes { lane(-2) } else { String::new() };
    let incoming = format!("<right>{}{second}</right>", lane(-1));
    let lanes = if two_lanes {
        format!("<left>{}</left>{incoming}", lane(1))
    } else {
        incoming
    };
    let marker = if signal {
        r#"<signals><signal id="1" dynamic="yes" s="198" t="0" zOffset="0" orientation="+" type="1000001"/></signals>"#
    } else {
        ""
    };
    network(&road(1, -1, 0.0, 0.0, 200.0, "", &lanes, marker))
}

fn assert_no_overlap(world: &OpenWorldTraffic, config: TrafficFlowConfig) {
    let shape = Footprint::Rectangle {
        length: config.vehicle_length,
        width: config.vehicle_width,
    };
    for (i, a) in world.vehicles().iter().enumerate() {
        for b in &world.vehicles()[i + 1..] {
            assert!(
                are_vertically_separated(
                    a.pose.position.z,
                    config.vehicle_height,
                    b.pose.position.z,
                    config.vehicle_height
                ) || !footprints_overlap(shape, a.pose, shape, b.pose),
                "overlap: {a:?} / {b:?}"
            );
        }
        for hazard in world
            .hazards()
            .iter()
            .filter(|hazard| hazard.kind.is_blocking())
        {
            assert!(
                are_vertically_separated(
                    a.pose.position.z,
                    config.vehicle_height,
                    hazard.pose.position.z,
                    hazard.height
                ) || !footprints_overlap(
                    shape,
                    a.pose,
                    Footprint::Rectangle {
                        length: hazard.length,
                        width: hazard.width
                    },
                    hazard.pose
                )
            );
        }
    }
}

#[test]
fn debris_bypass_signals_then_uses_a_continuous_lateral_path() {
    let mut net = straight(true, false);
    let source = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.lane_id == -2)
        .unwrap()
        .index;
    let target = net.driving_lanes[source].left_adjacent_lane.unwrap();
    assert_eq!(net.driving_lanes[target].key.lane_id, -1);
    assert_eq!(net.driving_lanes[target].right_adjacent_lane, Some(source));
    assert_eq!(
        net.driving_lanes[target].left_adjacent_lane, None,
        "oncoming lane"
    );
    net.entry_lanes = vec![source];
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut traffic = OpenWorldTraffic::new(net, config, 42).unwrap();
    let obstacle = traffic.network().sample_lane_pose(source, 46.0).unwrap();
    traffic
        .spawn_road_hazard(HazardKind::Debris, obstacle.position, obstacle.yaw)
        .unwrap();
    let id = traffic.vehicles()[0].id;
    let mut previous = traffic.vehicles()[0].pose;
    let mut pre_signal = 0;
    let mut lateral = 0;
    let mut cooldown = 0;
    for _ in 0..520 {
        traffic.step(DT).unwrap();
        assert_no_overlap(&traffic, config);
        let car = &traffic.vehicles()[0];
        assert_eq!(car.id, id);
        let dy = car.pose.position.y - previous.position.y;
        assert!((-1e-9..0.07).contains(&dy), "lateral discontinuity: {dy}");
        assert!((car.pose.yaw - previous.yaw).abs() < 0.09);
        if let Some(change) = car.lane_change {
            assert_eq!((change.source_lane, change.target_lane), (source, target));
            assert!(car.left_blinker && !car.right_blinker);
            if change.progress == 0.0 {
                pre_signal += 1;
            } else {
                lateral += 1;
            }
        } else if car.lane_index == target && car.lane_change_cooldown_s > 0.0 {
            cooldown += 1;
        }
        previous = car.pose;
    }
    let car = &traffic.vehicles()[0];
    assert_eq!(car.lane_index, target);
    assert!(car.pose.position.x > obstacle.position.x + 20.0);
    assert!(pre_signal >= 12 && lateral >= 100 && cooldown >= 170);
}

#[test]
fn debris_bypass_obeys_the_shared_boundary_across_presets() {
    for model in [
        TrafficModelPreset::IdmStandard,
        TrafficModelPreset::Krauss,
        TrafficModelPreset::Gipps,
        TrafficModelPreset::CarlaTm,
        TrafficModelPreset::MovaraNative,
    ] {
        let mut baseline = None;
        for (kind, permission, allowed) in [
            ("broken", "both", true),
            ("solid", "none", false),
            ("broken solid", "decrease", false),
            ("broken solid", "increase", true),
            ("solid", "", true),
        ] {
            let attr = if permission.is_empty() {
                String::new()
            } else {
                format!(r#"laneChange="{permission}""#)
            };
            let lanes = format!(
                r#"<right>
                <lane id="-1" type="driving">{WIDTH}<roadMark sOffset="0" type="{kind}" {attr}/></lane>
                <lane id="-2" type="driving">{WIDTH}<roadMark sOffset="0" type="solid" laneChange="none"/></lane>
                </right>"#
            );
            let mut net = network(&road(1, -1, 0., 0., 200., "", &lanes, ""));
            let source = net
                .driving_lanes
                .iter()
                .find(|l| l.key.lane_id == -2)
                .unwrap()
                .index;
            let target = net.driving_lanes[source].left_adjacent_lane.unwrap();
            net.entry_lanes = vec![source];
            let cfg = TrafficFlowConfig {
                traffic_model: model,
                target_vehicle_count: 1,
                heterogeneity: 0.0,
                ..Default::default()
            };
            let obstacle = net.sample_lane_pose(source, 46.0).unwrap();
            let mut world = OpenWorldTraffic::new(net, cfg, 42).unwrap();
            world
                .spawn_road_hazard(HazardKind::Debris, obstacle.position, obstacle.yaw)
                .unwrap();
            let mut trace = Vec::new();
            for _ in 0..520 {
                world.step(DT).unwrap();
                assert_no_overlap(&world, cfg);
                let car = &world.vehicles()[0];
                if !allowed {
                    assert_eq!(car.lane_index, source, "{model:?} {permission}");
                    assert!(car.lane_change.is_none(), "{model:?} {permission}");
                }
                trace.push((car.pose, car.speed, car.lane_index));
            }
            let car = &world.vehicles()[0];
            if allowed {
                assert_eq!(car.lane_index, target);
                assert!(car.pose.position.x > 66.);
                if let Some(reference) = &baseline {
                    assert_eq!(&trace, reference, "{model:?} {permission}");
                } else {
                    baseline = Some(trace);
                }
            } else {
                assert!(
                    car.pose.position.x < 46. && car.speed < 0.1,
                    "{model:?} {car:?}"
                );
            }
        }
    }
}

#[test]
fn green_releases_a_queue_one_driver_at_a_time() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 4,
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut traffic = OpenWorldTraffic::new(straight(false, true), config, 42).unwrap();
    traffic.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
    for _ in 0..2_500 {
        traffic.step(DT).unwrap();
    }
    assert!(traffic.vehicles().iter().all(|car| car.speed < 0.05));
    let mut queue: Vec<_> = traffic
        .vehicles()
        .iter()
        .map(|car| (car.id, car.s_along_lane))
        .collect();
    queue.sort_by(|a, b| b.1.total_cmp(&a.1));
    traffic.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Green));
    let mut starts = BTreeMap::new();
    for tick in 0..240 {
        traffic.step(DT).unwrap();
        assert_no_overlap(&traffic, config);
        for car in traffic.vehicles() {
            if car.speed >= 0.05 {
                starts.entry(car.id).or_insert(tick);
            }
        }
        if queue.iter().all(|(id, _)| starts.contains_key(id)) {
            break;
        }
    }
    let starts: Vec<_> = queue.iter().map(|(id, _)| starts[id]).collect();
    assert!(
        starts.windows(2).all(|pair| pair[1] - pair[0] >= 18),
        "{starts:?}"
    );
}

#[test]
fn mobil_overtakes_slower_drivers_and_replays_exactly() {
    let lanes = format!("<right>{}{}</right>", lane(-1), lane(-2));
    let mut net = network(&road(1, -1, 0.0, 0.0, 600.0, "", &lanes, ""));
    let source = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.lane_id == -2)
        .unwrap()
        .index;
    net.driving_lanes[source].speed_limit = 6.0;
    net.entry_lanes = vec![source];
    let config = TrafficFlowConfig {
        target_vehicle_count: 3,
        heterogeneity: 1.0,
        ..Default::default()
    };
    let mut traffic = OpenWorldTraffic::new(net.clone(), config, 7).unwrap();
    let mut replay = OpenWorldTraffic::new(net, config, 7).unwrap();
    let mut source_by_id = BTreeMap::new();
    let mut overtakes = 0;
    for _ in 0..1_500 {
        traffic.step(DT).unwrap();
        replay.step(DT).unwrap();
        assert_eq!(traffic.vehicles(), replay.vehicles());
        assert_no_overlap(&traffic, config);
        for car in traffic.vehicles() {
            if let Some(change) = car.lane_change {
                let left = traffic.network().driving_lanes[change.source_lane].left_adjacent_lane
                    == Some(change.target_lane);
                assert_eq!((car.left_blinker, car.right_blinker), (left, !left));
                source_by_id.insert(car.id, change.source_lane);
            } else if let Some(source) = source_by_id.remove(&car.id) {
                assert_ne!(source, car.lane_index);
                assert!(car.lane_change_cooldown_s >= 3.5);
                overtakes += 1;
            }
        }
    }
    assert!(overtakes > 0);
}

#[test]
fn mobil_aggression_changes_the_discretionary_incentive_threshold() {
    let mut net = straight(true, false);
    let source = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.lane_id == -2)
        .unwrap()
        .index;
    net.driving_lanes[source].speed_limit = 10.5;
    net.entry_lanes = vec![source];
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut cautious = OpenWorldTraffic::new(net, config, 42).unwrap();
    let mut eager = cautious.clone();
    for (world, aggression) in [(&mut cautious, 0.2), (&mut eager, 2.5)] {
        let mut params = world.traffic_model_params();
        params.lane_change_aggression = aggression;
        world.set_traffic_params(params).unwrap();
        world.step(DT).unwrap();
        assert_no_overlap(world, config);
    }
    assert!(cautious.vehicles()[0].lane_change.is_none());
    assert!(eager.vehicles()[0].lane_change.is_some());
}

#[test]
fn mandatory_change_reaches_the_planned_junction_connector() {
    let links = r#"<link><successor elementType="junction" elementId="10"/></link>"#;
    let approach = road(
        1,
        -1,
        0.0,
        0.0,
        100.0,
        links,
        &format!("<right>{}{}</right>", lane(-1), lane(-2)),
        "",
    );
    let connect = road(
        2,
        10,
        100.0,
        0.0,
        45.0,
        "",
        &format!("<right>{}</right>", lane(-1)),
        "",
    );
    let junction = r#"<junction id="10" name="test"><connection id="0" incomingRoad="1" connectingRoad="2" contactPoint="start"><laneLink from="-1" to="-1"/></connection></junction>"#;
    let mut net = network(&format!("{approach}{connect}{junction}"));
    let source = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.lane_id == -2)
        .unwrap()
        .index;
    net.entry_lanes = vec![source];
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut traffic = OpenWorldTraffic::new(net, config, 42).unwrap();
    let id = traffic.vehicles()[0].id;
    let mut changed = false;
    for _ in 0..850 {
        traffic.step(DT).unwrap();
        let car = &traffic.vehicles()[0];
        assert_eq!(car.id, id);
        let lane = &traffic.network().driving_lanes[car.lane_index];
        if !changed && car.lane_change.is_some() {
            assert!((25.0..=60.0).contains(&(lane.length - car.s_along_lane)));
            changed = true;
        }
        if lane.is_junction_lane {
            assert!(changed);
            return;
        }
    }
    panic!("vehicle did not reach its junction connector");
}

#[test]
fn three_real_maps_keep_traffic_moving_without_overlap() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.local/maps");
    for (name, steps) in [
        ("ScenarioBasic", 3_000),
        ("TunnelAndBridge", 12_000),
        ("USCityBlockBidirectional", 3_600),
    ] {
        let path = root.join(name).join(format!("{name}.xodr"));
        if !path.is_file() {
            eprintln!("Optional fixture missing: {}", path.display());
            continue;
        }
        let net = RoadNetwork::from_opendrive(&parse_xodr_file(&path).unwrap(), 2.5).unwrap();
        let config = TrafficFlowConfig {
            heterogeneity: 1.0,
            ..Default::default()
        };
        let mut traffic = OpenWorldTraffic::new(net, config, 2026).unwrap();
        let mut anchors = BTreeMap::new();
        let (mut speed_sum, mut samples) = (0.0, 0_u32);
        for tick in 0..steps {
            traffic.step(DT).unwrap();
            assert_no_overlap(&traffic, config);
            let signals: BTreeMap<_, _> = traffic
                .junction_signals()
                .into_iter()
                .map(|signal| (signal.junction_id, signal))
                .collect();
            for car in traffic.vehicles() {
                let lane = &traffic.network().driving_lanes[car.lane_index];
                let red =
                    lane.signal_junction_id
                        .zip(lane.signal_group)
                        .is_some_and(|(id, group)| match group {
                            SignalGroup::NorthSouth => {
                                signals[&id].north_south != SignalColor::Green
                            }
                            SignalGroup::EastWest => signals[&id].east_west != SignalColor::Green,
                        });
                let (point, stalled) = anchors.entry(car.id).or_insert((car.pose.position, 0));
                if (point.x - car.pose.position.x).hypot(point.y - car.pose.position.y) > 0.1 {
                    (*point, *stalled) = (car.pose.position, 0);
                } else if !red && lane.speed_limit > 0.0 {
                    *stalled += 1;
                }
                assert!(
                    *stalled < 900,
                    "{name} tick {tick}: stalled at {:?} {car:?}",
                    lane.key
                );
                if tick >= steps - 500 {
                    speed_sum += car.speed;
                    samples += 1;
                }
            }
        }
        assert!(speed_sum / f64::from(samples) > 3.0, "{name}");
    }
}

#[test]
fn obstacle_bypass_waits_for_a_fast_rear_vehicle() {
    let lanes = format!("<right>{}{}</right>", lane(-1), lane(-2));
    let mut net = network(&road(1, -1, 0.0, 0.0, 200.0, "", &lanes, ""));
    let source = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.lane_id == -2)
        .unwrap()
        .index;
    let target = net.driving_lanes[source].left_adjacent_lane.unwrap();
    net.entry_lanes = vec![source];
    let config = TrafficFlowConfig {
        target_vehicle_count: 3,
        heterogeneity: 1.0,
        ..Default::default()
    };
    let mut traffic = OpenWorldTraffic::new(net, config, 42).unwrap();
    let rear = &traffic.vehicles()[1];
    let candidate = &traffic.vehicles()[2];
    assert_eq!((rear.lane_index, candidate.lane_index), (target, source));
    assert!(rear.speed > candidate.speed + 2.0 && rear.s_along_lane < candidate.s_along_lane);
    let id = candidate.id;
    let rear_id = rear.id;
    let pose = traffic
        .network()
        .sample_lane_pose(source, candidate.s_along_lane + 24.0)
        .unwrap();
    traffic
        .spawn_road_hazard(HazardKind::Cone, pose.position, pose.yaw)
        .unwrap();
    let mut started = false;
    for _ in 0..700 {
        traffic.step(DT).unwrap();
        assert_no_overlap(&traffic, config);
        let car = traffic.vehicles().iter().find(|car| car.id == id).unwrap();
        let rear = traffic
            .vehicles()
            .iter()
            .find(|car| car.id == rear_id)
            .unwrap();
        if car.lane_change.is_some() && !started {
            assert!(rear.s_along_lane > car.s_along_lane + config.vehicle_length);
            started = true;
        }
        if car.lane_index == target {
            assert!(started);
            return;
        }
    }
    panic!("vehicle never bypassed the cone after the gap opened");
}
