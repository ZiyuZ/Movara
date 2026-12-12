use std::{collections::BTreeMap, path::Path, time::Instant};

use movara_core::contact::footprints_overlap;
use movara_core::{
    ConflictKind, Footprint, OpenWorldTraffic, Pose3, RoadNetwork, SignalColor, SignalGroup,
    TrafficFlowConfig, TrafficModelPreset, Vec3, are_vertically_separated, parse_xodr,
    parse_xodr_file,
};

const PRESETS: [TrafficModelPreset; 7] = [
    TrafficModelPreset::IdmStandard,
    TrafficModelPreset::IdmCautious,
    TrafficModelPreset::IdmAggressive,
    TrafficModelPreset::Krauss,
    TrafficModelPreset::Gipps,
    TrafficModelPreset::CarlaTm,
    TrafficModelPreset::MovaraNative,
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
fn overlapping_merge_tails_follow_the_front_car_in_either_id_order() {
    // Two connectors share the final 90 m leading into a single lane.
    // Their local stations differ by 20 m even at identical world positions.
    for (a, b) in [(110., 90.), (90., 110.)] {
        let net = network(&[
            road(1, -a, 0., 0., a, Some(3)),
            road(2, -b, 0., 0., b, Some(3)),
            road(3, 0., 0., 0., 100., None),
        ]);
        let cfg = TrafficFlowConfig {
            target_vehicle_count: 2,
            traffic_model: TrafficModelPreset::MovaraNative,
            heterogeneity: 0.,
            ..Default::default()
        };
        let mut world = OpenWorldTraffic::new(net, cfg, 42).unwrap();
        let rear =
            usize::from(world.vehicles()[0].pose.position.x > world.vehicles()[1].pose.position.x);
        let front = 1 - rear;
        assert_ne!(
            world.vehicles()[rear].lane_index,
            world.vehicles()[front].lane_index
        );
        let mut tracked = false;
        for _ in 0..280 {
            world.step(0.02).unwrap();
            assert!(world.native_impacts().is_empty());
            let follower = &world.vehicles()[rear];
            let leader = &world.vehicles()[front];
            assert!(leader.speed > 9., "front car yielded to a follower");
            let step = follower.longitudinal_step.unwrap();
            if step.leader_id == Some(leader.id) {
                let gap = leader.pose.position.x - follower.pose.position.x - cfg.vehicle_length;
                assert!((step.leader_gap_m.unwrap() - gap).abs() < 0.3);
                tracked = true;
            }
        }
        assert!(tracked, "missed the car ahead on the shared exit");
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
                    // A FIFO can hold a queued actor for several crossings. Reset the
                    // stall timer only when a different actor actually wins the junction.
                    let released = vehicle.tm_junction().and_then(|(junction, _)| {
                        world
                            .vehicles()
                            .iter()
                            .find(|c| c.tm_junction() == Some((junction, true)))
                            .map(|c| c.id)
                    });
                    let (point, green_ticks, last_release) =
                        anchors
                            .entry(vehicle.id)
                            .or_insert((vehicle.pose.position, 0, None));
                    if released.is_some() && released != *last_release {
                        *green_ticks = 0;
                        *last_release = released;
                    }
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
    let start = world.vehicles()[1].s_along_lane;
    // Unconstrained travel would reach 35 m on the downstream lane, beyond the ego.
    world.step(8.0).unwrap();
    assert_no_overlap(&world, config);
    let npc = &world.vehicles()[1];
    assert_eq!(npc.lane_index, 2);
    let step = npc.longitudinal_step.unwrap();
    assert!(step.swept_clipped && step.swept_clipped_m > 10.0);
    let distance = 60.0 - start + npc.s_along_lane;
    assert!(
        (step.requested_travel_m
            - step.travel_limited_m
            - step.path_limited_m
            - step.swept_clipped_m
            - distance)
            .abs()
            < 1e-7
    );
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

#[test]
fn ego_and_background_signal_at_least_fifteen_metres_before_turning() {
    use std::f64::consts::FRAC_PI_2;

    for direction in [-1.0, 1.0] {
        let radius = 14.0;
        let arc = radius * FRAC_PI_2;
        let total = 140.0 + arc;
        let road = road(1, -80.0, 0.0, 0.0, total, None)
            .replace(&format!(r#"hdg="0" length="{total}""#), r#"hdg="0" length="80""#)
            .replace("</planView>", &format!(
                r#"<geometry s="80" x="0" y="0" hdg="0" length="{arc}"><arc curvature="{}"/></geometry>
                <geometry s="{}" x="{radius}" y="{}" hdg="{}" length="60"><line/></geometry></planView>"#,
                direction / radius, 80.0 + arc, direction * radius, direction * FRAC_PI_2,
            ));
        let config = TrafficFlowConfig {
            target_vehicle_count: 2,
            heterogeneity: 1.0,
            ..TrafficFlowConfig::default()
        };
        let mut flow = OpenWorldTraffic::new(network(&[road]), config, 42).unwrap();
        let mut on = [None; 2];
        let mut off = [false; 2];
        for _ in 0..1600 {
            flow.step(0.02).unwrap();
            for car in flow.vehicles().iter().filter(|car| car.id <= 2) {
                let index = (car.id - 1) as usize;
                let (correct, wrong) = if direction > 0.0 {
                    (car.left_blinker, car.right_blinker)
                } else {
                    (car.right_blinker, car.left_blinker)
                };
                if correct {
                    on[index].get_or_insert(80.0 - car.s_along_lane);
                }
                assert!(!wrong);
                if car.s_along_lane > 80.0 + arc + 3.0 {
                    off[index] |= !correct;
                }
            }
            if off == [true; 2] {
                break;
            }
        }
        assert!(
            on.iter()
                .all(|distance| distance.is_some_and(|d| d >= 15.0)),
            "{on:?}"
        );
        assert_eq!(off, [true; 2]);
    }
}

#[test]
fn manual_ego_can_park_beside_a_junction_then_rejoin_traffic() {
    let net = network(&[
        road(1, -80.0, 0.0, 0.0, 180.0, None),
        road(2, 0.0, -80.0, std::f64::consts::FRAC_PI_2, 180.0, None),
    ]);
    let config = TrafficFlowConfig {
        target_vehicle_count: 8,
        heterogeneity: 0.0,
        ..TrafficFlowConfig::default()
    };
    let mut flow = OpenWorldTraffic::new(net, config, 42).unwrap();
    flow.set_ego_external_physics(true).unwrap();
    let mut x = 11.0;
    let mut passed_parked_ego = false;
    for step in 0..900 {
        let speed: f64 = match step {
            0..=99 => 4.0 * (1.0 - f64::from(step) / 100.0),
            100..=549 => 0.0,
            _ => 11.0,
        };
        x += speed * 0.02;
        flow.sync_ego_pose(Pose3::planar(x, 2.0, 0.0), Vec3::new(speed, 0.0, 0.0))
            .unwrap();
        flow.step(0.02).unwrap();
        assert_no_overlap(&flow, config);
        assert!(!flow.ego_contact_active());
        assert_eq!(flow.vehicles()[0].pose.position.x, x);
        if (100..550).contains(&step) {
            passed_parked_ego |= flow.vehicles().iter().skip(1).any(|car| {
                car.lane_index == 0 && (x + 5.0..x + 9.0).contains(&car.pose.position.x)
            });
        }
    }
    assert!(passed_parked_ego, "parked ego blocked the adjacent lane");
    flow.set_ego_external_physics(false).unwrap();
    let ego = &flow.vehicles()[0];
    assert_eq!(ego.lane_index, 0);
    assert!((ego.pose.position.x - x).abs() < 1e-6);
    assert_no_overlap(&flow, config);
    let completed = flow.total_despawned();
    for _ in 0..500 {
        flow.step(0.02).unwrap();
        assert_no_overlap(&flow, config);
    }
    assert!(flow.total_despawned() > completed);
}

#[test]
fn stopped_cross_traffic_reservation_allows_a_safe_creep() {
    let perpendicular = road(2, 0.0, -15.0, std::f64::consts::FRAC_PI_2, 70.0, None).replace(
        "</lane>",
        r#"<speed sOffset="0" max="0" unit="m/s"/></lane>"#,
    );
    let net = network(&[
        road(1, -80.0, -40.0, 0.0, 120.0, None),
        perpendicular,
        road(3, -55.0, 0.0, 0.0, 120.0, None),
    ]);
    let config = TrafficFlowConfig {
        target_vehicle_count: 3,
        heterogeneity: 0.0,
        ..TrafficFlowConfig::default()
    };
    let mut flow = (0..32)
        .find_map(|seed| {
            let world = OpenWorldTraffic::new(net.clone(), config, seed).unwrap();
            world
                .vehicles()
                .iter()
                .map(|car| car.lane_index)
                .eq([0, 1, 2])
                .then_some(world)
        })
        .expect("parked crossing vehicle has priority over the approaching vehicle");
    flow.set_ego_external_physics(true).unwrap();
    let mut saw_yield = false;
    let mut saw_creep = false;
    let mut cleared = false;
    for _ in 0..1250 {
        flow.step(0.02).unwrap();
        assert_no_overlap(&flow, config);
        let Some(car) = flow.vehicles().iter().find(|car| car.id == 3) else {
            break;
        };
        saw_yield |= car.speed < 0.1 && car.brake_light && car.pose.position.x < -4.0;
        saw_creep |= saw_yield && (0.2..=0.8).contains(&car.speed);
        if car.pose.position.x > 6.0 {
            cleared = true;
            break;
        }
    }
    assert!(saw_yield && saw_creep && cleared);
}

#[test]
fn tm_queue_against_town10_arrival_orders() {
    use movara_core::carla_tm::Speed;
    use movara_core::road_network::carla::Settings;

    // Reproduce the conflict and travel distances, not Town10's curved mesh.
    // Vehicles start 7 m along each approach.
    let rows: Vec<_> = include_str!("carla/queue_1_0.csv")
        .lines()
        .skip(1)
        .collect();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let town = RoadNetwork::from_opendrive(&parse_xodr_file(&source).unwrap(), 2.5).unwrap();
    assert_eq!(rows.len(), 8);
    for (run, pair) in rows.as_chunks::<2>().0.iter().enumerate() {
        let mut roads = Vec::new();
        let mut links = String::new();
        let mut expected = [[0_i32; 3]; 2];
        for (i, row) in pair.iter().enumerate() {
            let fields: Vec<_> = row.split(',').collect();
            assert_eq!(fields[0].parse::<usize>().unwrap(), run);
            let entry = i + 1;
            let connector = i + 3;
            let length = fields[2].parse::<f64>().unwrap() + 7.;
            let span = fields[3].parse::<f64>().unwrap();
            expected[i] = std::array::from_fn(|k| fields[k + 4].parse().unwrap());
            let heading = i as f64 * std::f64::consts::FRAC_PI_2;
            let (dy, dx) = heading.sin_cos();
            let x = -0.5 * span * dx;
            let y = -0.5 * span * dy;
            let approach = road(
                entry,
                x - length * dx,
                y - length * dy,
                heading,
                length,
                None,
            )
            .replace(
                "<planView>",
                r#"<link><successor elementType="junction" elementId="134"/></link><planView>"#,
            );
            let crossing = road(connector, x, y, heading, span, None)
                .replace(r#"junction="-1""#, r#"junction="134""#);
            // The posted sign and the nearest STOP stencil are distinct.
            let reference = town
                .signals
                .iter()
                .filter(|s| s.sign == Some(movara_core::TrafficSign::Stop))
                .flat_map(|s| &s.references)
                .find(|r| r.road_id == fields[1])
                .unwrap();
            let lane = &town.driving_lanes[reference.lane_indices[0]];
            let sign_s = (reference.road_s - lane.road_s_start) * lane.road_s_direction;
            let crossing=crossing.replace("</road>", &format!(
                r#"<signals><signal id="stop{entry}" type="206" s="{sign_s}" t="0" zOffset="0" dynamic="no" orientation="+"/></signals></road>"#
            ));
            let offset = fields[7].parse::<f64>().unwrap();
            let stencil = |xml: String, s: f64| {
                xml.replace("</road>", &format!(
                r#"<objects><object id="paint{entry}" name="Stencil_STOP" s="{s}" t="0" zOffset="0"/></objects></road>"#
            ))
            };
            if offset < 0. {
                roads.push(stencil(approach, length + offset));
                roads.push(crossing);
            } else {
                roads.push(approach);
                roads.push(stencil(crossing, offset));
            }
            links.push_str(&format!(r#"<connection id="{entry}" incomingRoad="{entry}"
                connectingRoad="{connector}" contactPoint="start"><laneLink from="-1" to="-1"/></connection>"#));
        }
        roads.push(format!(r#"<junction id="134">{links}</junction>"#));
        let cfg = TrafficFlowConfig {
            traffic_model: TrafficModelPreset::CarlaTm,
            target_vehicle_count: 2,
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            cruise_speed_mps: f64::EPSILON,
            min_spawn_clearance_m: 14.,
            ..Default::default()
        };
        let mut world = OpenWorldTraffic::new_at_cruise(network(&roads), cfg, 42).unwrap();
        let mut ids = [0; 2];
        for car in world.vehicles() {
            let lane = &world.network().driving_lanes[car.lane_index];
            ids[lane.key.road_id.parse::<usize>().unwrap() - 1] = car.id;
        }
        for id in ids {
            world
                .set_tm_settings(
                    id,
                    Settings {
                        speed: Some(Speed::KilometersPerHour(18.)),
                        auto_lane_change: Some(false),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        let mut observed = [[-1_i32; 3]; 2];
        for tick in 0..550 {
            world.step(0.05).unwrap();
            for (i, id) in ids.iter().enumerate() {
                let row = &mut observed[i];
                if let Some(car) = world.vehicles().iter().find(|v| v.id == *id) {
                    if row[0] >= 0 && car.tm_junction() == Some((134, false)) {
                        assert!(car.speed < 0.001, "crept before FIFO release");
                    }
                    if car.tm_junction() == Some((134, false)) && car.speed < 0.001 && row[0] < 0 {
                        row[0] = tick;
                    }
                    if car.tm_junction() == Some((134, true))
                        && car.tm_control().unwrap().throttle > 0.
                        && row[1] < 0
                    {
                        row[1] = tick;
                    }
                } else if row[2] < 0 {
                    row[2] = tick;
                }
            }
            if observed.iter().all(|row| row[2] >= 0) {
                break;
            }
        }
        println!("Town10 queue {run} expected {expected:?}, observed {observed:?}");
        let first = usize::from(expected[0][1] > expected[1][1]);
        let second = 1 - first;
        // The TM uses a waypoint buffer. Its release may precede the
        // geometric exit of the actor centre by a few frames. Movara keeps
        // its reservation through the actual end of the connector.
        assert!(observed[second][1] >= observed[first][2]);
        for times in [expected, observed] {
            for [stop, release, exit] in times {
                assert!(stop >= 0 && release - stop >= 40 && exit > release);
            }
            assert!(times[first][0] < times[second][0]);
            assert!((40..=45).contains(&(times[first][1] - times[first][0])));
            assert!((times[second][1] - times[first][2]).abs() <= 5);
        }
        let interval = |ts: [[i32; 3]; 2]| ts[second][1] - ts[first][1];
        let difference = (interval(observed) - interval(expected)).abs();
        assert!(difference <= 20 && 20 * difference <= interval(expected));
        for (actual, reference) in observed.iter().zip(expected) {
            assert!(10 * (actual[1] - reference[1]).abs() <= reference[1]);
        }
    }
}

#[test]
fn tm_crossing_reserves_in_arrival_order_and_consumes_routes() {
    // Car 2 arrives first. Car 1 must not preempt it via iteration order.
    for (base, x, y, heading, junction) in [
        (0, 0.0, 0.0, 0.0, "42"),
        (900, 2300.0, -680.0, 0.79, "north-west"),
    ] {
        let net = tm_intersection(base, x, y, heading, junction, false, false);
        verify_tm_crossing(net);
    }
}

#[test]
fn tm_queue_looks_through_short_approach_sections() {
    let mut roads = tm_roads(0, 0.0, 0.0, 0.0, "42", false, false);
    let baseline = verify_tm_crossing(network(&roads));
    // The first arrival has two extra lane sections in the last three metres.
    for offset in [21, 23] {
        roads[1] = roads[1].replace(
            "</lanes>",
            &format!(
                r#"<laneSection s="{offset}"><right><lane id="-1" type="driving">
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
            </lane></right></laneSection></lanes>"#
            ),
        );
    }
    let split = verify_tm_crossing(network(&roads));
    for (a, b) in baseline.into_iter().zip(split) {
        assert!(
            a.abs_diff(b) <= 5,
            "release shifted by more than 0.25 s: {a} vs {b}"
        );
    }
}

fn tm_intersection(
    base: usize,
    x: f64,
    y: f64,
    heading: f64,
    junction: &str,
    bridge: bool,
    bypass: bool,
) -> RoadNetwork {
    network(&tm_roads(base, x, y, heading, junction, bridge, bypass))
}

fn tm_roads(
    base: usize,
    x: f64,
    y: f64,
    heading: f64,
    junction: &str,
    bridge: bool,
    bypass: bool,
) -> Vec<String> {
    let (sin, cos) = heading.sin_cos();
    let mut roads = Vec::new();
    let mut links = String::new();
    for (id, u, v, angle, length) in [
        (1, -39.0, 0.0, 0.0, 29.0),
        (2, 0.0, -34.0, std::f64::consts::FRAC_PI_2, 24.0),
        (3, -10.0, 0.0, 0.0, 30.0),
        (4, 0.0, -10.0, std::f64::consts::FRAC_PI_2, 30.0),
        (5, -39.0, 35.0, 0.0, 29.0),
        (6, -10.0, 35.0, 0.0, 30.0),
    ] {
        if id > 4 && !bypass {
            break;
        }
        let entry = matches!(id, 1 | 2 | 5);
        let mut spec = road(
            base + id,
            x + cos * u - sin * v,
            y + sin * u + cos * v,
            heading + angle,
            length,
            None,
        );
        if entry {
            let source = base + id;
            let target = source + if id == 5 { 1 } else { 2 };
            links.push_str(&format!(
                r#"<connection id="{id}" incomingRoad="{source}" connectingRoad="{target}"
                 contactPoint="start"><laneLink from="-1" to="-1"/></connection>"#
            ));
            spec = spec.replace("<planView>", &format!(
                r#"<link><successor elementType="junction" elementId="{junction}"/></link><planView>"#
            ));
        } else {
            spec = spec.replace(r#"junction="-1""#, &format!(r#"junction="{junction}""#));
            if id == 3 && !bypass {
                // Split the through movement before its first conflict. Queue
                // eligibility must propagate to the entrance, across sections.
                spec = spec.replace(
                    "</lanes>",
                    r#"<laneSection s="4"><right>
                    <lane id="-1" type="driving">
                    <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
                    </lane></right></laneSection></lanes>"#,
                );
            }
        }
        if bridge && matches!(id, 2 | 4) {
            spec = spec.replace(
                "<lanes>",
                r#"<elevationProfile>
               <elevation s="0" a="6" b="0" c="0" d="0"/></elevationProfile><lanes>"#,
            );
        }
        roads.push(spec);
    }
    roads.push(format!(r#"<junction id="{junction}">{links}</junction>"#));
    roads
}

fn verify_tm_crossing(net: RoadNetwork) -> [u32; 2] {
    let junction = net
        .driving_lanes
        .iter()
        .find_map(|lane| lane.junction_id)
        .unwrap();
    let mut world = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::CarlaTm,
            target_vehicle_count: 2,
            target_cyclist_count: Some(0),
            heterogeneity: 0.0,
            ..Default::default()
        },
        42,
    )
    .unwrap();
    for id in [1, 2] {
        let lane = world.tm_vehicle(id).unwrap().lane_index;
        let next = world.network().driving_lanes[lane].successors[0];
        world.set_tm_route(id, &[next]).unwrap();
        assert!(world.set_tm_route(id, &[next, 999]).is_err());
        assert_eq!(
            world.tm_vehicle(id).unwrap().tm_route().collect::<Vec<_>>(),
            [next]
        );
    }
    let mut order = Vec::new();
    let mut stopped_since = [None; 2];
    let mut approaches = BTreeMap::new();
    let mut releases = [0; 2];
    for tick in 0..400 {
        world.step(0.05).unwrap();
        let mut released = None;
        for car in world.vehicles().iter().filter(|c| c.id <= 2) {
            if car.tm_junction() == Some((junction, false)) {
                let road = &world.network().driving_lanes[car.lane_index];
                let remaining = road.length - car.s_along_lane
                    + car
                        .tm_route()
                        .map(|i| &world.network().driving_lanes[i])
                        .take_while(|lane| !lane.is_junction_lane)
                        .map(|lane| lane.length)
                        .sum::<f64>();
                let arrival = *approaches.entry(car.id).or_insert(remaining);
                assert!((3.5..=5.).contains(&arrival), "queued at {arrival} m");
                if car.speed < 0.001 {
                    assert!((1.4..=2.5).contains(&remaining), "stopped at {remaining} m");
                }
            }
            let start = &mut stopped_since[car.id as usize - 1];
            if car.speed < 0.001 && car.tm_junction() == Some((junction, false)) {
                assert_eq!(
                    car.longitudinal_step.unwrap().stop_reason,
                    Some(movara_core::road_network::StopReason::JunctionQueue)
                );
                start.get_or_insert(tick);
            }
            if car.tm_junction() == Some((junction, true)) {
                assert!(released.replace(car.id).is_none());
                assert!(tick - start.unwrap() >= 40);
                if !order.contains(&car.id) {
                    releases[car.id as usize - 1] = tick;
                    order.push(car.id);
                }
            }
            let lane = &world.network().driving_lanes[car.lane_index];
            if lane.is_junction_lane {
                assert_eq!(car.tm_route().next(), lane.successors.first().copied());
                assert_eq!(car.tm_junction(), Some((junction, true)));
            }
        }
        if world.vehicles().iter().all(|car| car.id > 2) {
            break;
        }
    }
    assert_eq!(order, [2, 1]);
    assert!(world.vehicles().iter().all(|car| car.id > 2));
    println!("TM queue: first distance {approaches:?}, release ticks {releases:?}");
    releases
}

#[test]
fn tm_bypass_and_bridge_do_not_wait_for_unrelated_movements() {
    for bridge in [false, true] {
        let net = tm_intersection(20, 120.0, -37.0, 0.45, "mixed", bridge, true);
        let mut world = OpenWorldTraffic::new(
            net,
            TrafficFlowConfig {
                traffic_model: TrafficModelPreset::CarlaTm,
                target_vehicle_count: 3,
                target_cyclist_count: Some(0),
                heterogeneity: 0.0,
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let bypass_id = world
            .vehicles()
            .iter()
            .find(|car| car.lane_index == 4)
            .unwrap()
            .id;
        let mut queued = false;
        let mut traversed = false;
        for _ in 0..140 {
            world.step(0.05).unwrap();
            for car in world.vehicles() {
                if car.id == bypass_id {
                    assert_eq!(car.tm_junction(), None);
                    assert!(car.speed > 1.0);
                    traversed |= car.lane_index == 5;
                }
                queued |= car.tm_junction().is_some();
            }
        }
        assert!(traversed);
        assert_eq!(queued, !bridge);
    }
}

#[test]
fn native_policy_selects_a_successor_and_rejects_external_ego() {
    let mut net = tm_intersection(0, 0.0, 0.0, 0.0, "42", false, false);
    let entry = net.entry_lanes[0];
    net.entry_lanes = vec![entry];
    let next = net.driving_lanes[entry].successors[0];
    let mut world = OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            traffic_model: TrafficModelPreset::MovaraNative,
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let car = world.vehicles()[0].id;
    let action = movara_core::AgentAction {
        vehicle_id: car,
        acceleration_mps2: -2.0,
        next_lane_index: Some(next),
    };
    world.step_with_actions(0.02, &[action]).unwrap();
    assert_eq!(
        world.vehicles()[0].longitudinal_step.unwrap().agent_action,
        Some(action)
    );
    for _ in 0..600 {
        world.step(0.02).unwrap();
        let v = &world.vehicles()[0];
        assert_eq!(v.id, car);
        assert!(v.longitudinal_step.unwrap().agent_action.is_none());
        if v.lane_index != entry {
            break;
        }
    }
    assert_eq!(world.vehicles()[0].lane_index, next);
    world.set_ego_external_physics(true).unwrap();
    let before = world.entity_snapshots();
    assert!(
        world
            .step_with_actions(
                0.02,
                &[movara_core::AgentAction {
                    next_lane_index: None,
                    ..action
                }]
            )
            .is_err()
    );
    assert_eq!(world.entity_snapshots(), before);
}
