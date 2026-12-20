use std::{collections::BTreeMap, path::Path};

use movara_core::contact::footprints_overlap;
use movara_core::{
    EntityKind, Footprint, JunctionSignalOverride, JunctionTiming, OpenWorldTraffic,
    PedestrianBehaviorState, PedestrianModel, Pose3, RoadNetwork, SignalColor, SignalGroup,
    TrafficFlowConfig, TrafficModelPreset, Vec3, are_vertically_separated, parse_xodr,
    parse_xodr_file,
};

const DT: f64 = 0.02;

fn build(roads: &str) -> RoadNetwork {
    let xml = format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{roads}</OpenDRIVE>"#);
    RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.0).unwrap()
}

#[test]
fn dedicated_bicycle_lane_precedes_edge_riding_and_exports_a_cyclist() {
    for dedicated in [true, false] {
        let bike_lane = if dedicated {
            r#"<lane id="-2" type="biking"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane>"#
        } else {
            ""
        };
        let net = build(&format!(
            r#"<road id="1" length="210" junction="-1">
            <planView><geometry s="0" x="0" y="0" hdg="0" length="210"><line/></geometry></planView>
            <lanes><laneSection s="0"><right>
                <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
                {bike_lane}
            </right></laneSection></lanes></road>"#
        ));
        let config = TrafficFlowConfig {
            target_vehicle_count: 1,
            target_cyclist_count: if dedicated { None } else { Some(1) },
            ..Default::default()
        };
        let mut world = OpenWorldTraffic::new(net, config, 4).unwrap();
        assert_eq!(world.vehicles().len(), 1);
        assert_eq!(world.cyclists().len(), if dedicated { 3 } else { 1 });
        for bike in world.cyclists() {
            let lane = &world.network().driving_lanes[bike.lane_index];
            assert_eq!(lane.bicycle_only, dedicated);
            let center = world
                .network()
                .sample_lane_pose(bike.lane_index, bike.s_along_lane)
                .unwrap();
            assert!(
                (center.position.y - bike.pose.position.y - if dedicated { 0.0 } else { 0.75 })
                    .abs()
                    < 1e-8
            );
            assert_eq!(bike.speed, 0.0);
        }
        let mut peak: f64 = 0.0;
        for _ in 0..500 {
            world.step(DT).unwrap();
            assert_separated(&world);
            for bike in world.cyclists() {
                peak = peak.max(bike.speed);
                assert!((0.0..=7.5).contains(&bike.speed));
            }
        }
        assert!(peak >= 4.2);
        let snapshots = world.entity_snapshots();
        let cyclist = snapshots
            .iter()
            .find(|entity| entity.kind == EntityKind::Cyclist)
            .unwrap();
        assert_eq!(
            cyclist.footprint,
            Footprint::Rectangle {
                length: 1.85,
                width: 0.72
            }
        );
        assert_eq!(cyclist.height, 1.55);
    }
}

fn crossing_network(signal: bool) -> RoadNetwork {
    let marker = if signal {
        r#"<signals><signal id="1" dynamic="yes" s="78" t="0" zOffset="0" orientation="+"
            type="1000001"/></signals>"#
    } else {
        ""
    };
    build(&format!(
        r#"<road id="1" length="80" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
        <lanes><laneSection s="0">
        <left><lane id="1" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane></left>
        <right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane></right>
        </laneSection></lanes>
        <objects><object id="1" type="crosswalk" s="60" t="-1.75" zOffset="0"
        hdg="1.5707963267948966" length="5.5" width="3" height="0"/></objects>
        {marker}</road>"#
    ))
}

fn assert_separated(world: &OpenWorldTraffic) {
    let snapshots = world.entity_snapshots();
    for (index, a) in snapshots.iter().enumerate() {
        for b in &snapshots[index + 1..] {
            assert!(
                are_vertically_separated(a.pose.position.z, a.height, b.pose.position.z, b.height)
                    || !footprints_overlap(a.footprint, a.pose, b.footprint, b.pose),
                "overlap: {a:?} / {b:?}"
            );
        }
    }
}

fn observe_run_and_exit(world: &mut OpenWorldTraffic, id: u64) {
    let mut ran = false;
    let mut finished = false;
    for _ in 0..450 {
        world.step(DT).unwrap();
        assert_separated(world);
        let ped = world.pedestrians().iter().find(|ped| ped.id == id).unwrap();
        if ped.running && ped.speed >= 2.4 {
            assert!(matches!(
                ped.behavior,
                PedestrianBehaviorState::Crossing { .. }
            ));
            let snapshot = world
                .entity_snapshots()
                .into_iter()
                .find(|entity| entity.id.0 == id)
                .unwrap();
            assert_eq!(snapshot.speed, ped.speed);
            ran = true;
        }
        if ran && matches!(ped.behavior, PedestrianBehaviorState::SidewalkWalk { .. }) {
            finished = true;
            if ped.speed <= 1.45 + 1e-9 {
                assert!(!ped.running);
                return;
            }
        }
    }
    panic!(
        "pedestrian did not run, finish crossing and recover walking pace: ran={ran}, finished={finished}"
    );
}

#[test]
fn pedestrian_runs_when_crosswalk_lamp_changes() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 0,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(crossing_network(false), config, 42).unwrap();
    for _ in 0..300 {
        world.step(DT).unwrap();
        if let Some(ped) = world
            .pedestrians()
            .iter()
            .find(|ped| matches!(ped.behavior, PedestrianBehaviorState::Crossing { .. }))
        {
            let id = ped.id;
            world.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Yellow));
            observe_run_and_exit(&mut world, id);
            return;
        }
    }
    panic!("no pedestrian entered the crossing");
}

#[test]
fn pedestrian_runs_before_the_green_expires() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 0,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(crossing_network(true), config, 42).unwrap();
    let id = world.junction_signals()[0].junction_id;
    world
        .set_junction_signal(
            id,
            JunctionTiming {
                ns_green_s: 4.0,
                ..Default::default()
            },
            JunctionSignalOverride::Auto,
        )
        .unwrap();
    for _ in 0..200 {
        world.step(DT).unwrap();
        if let Some(ped) = world
            .pedestrians()
            .iter()
            .find(|ped| ped.running && ped.speed >= 2.4)
        {
            let signal = &world.junction_signals()[0];
            assert_eq!(signal.north_south, SignalColor::Green);
            assert!(signal.remaining_s.unwrap() < 3.0);
            let id = ped.id;
            observe_run_and_exit(&mut world, id);
            return;
        }
    }
    panic!("no pedestrian ran during the expiring green");
}

#[test]
fn pedestrian_avoids_an_approaching_vehicle_then_clears_the_crossing() {
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(crossing_network(false), config, 42).unwrap();
    world.set_ego_external_physics(true).unwrap();
    world
        .sync_ego_pose(Pose3::planar(0.0, 40.0, 0.0), Vec3::ZERO)
        .unwrap();
    for _ in 0..300 {
        world.step(DT).unwrap();
        if let Some(ped) = world.pedestrians().iter().find(|ped| {
            matches!(ped.behavior, PedestrianBehaviorState::Crossing { .. })
                && ped.s_along_path >= 0.6
        }) {
            let id = ped.id;
            let x = ped.pose.position.x;
            let y = ped.pose.position.y + ped.pose.yaw.sin() * 2.1;
            for step in 0..26 {
                let position = Pose3::planar(x - 6.4 + f64::from(step) * DT * 4.0, y, 0.0);
                world
                    .sync_ego_pose(position, Vec3::new(4.0, 0.0, 0.0))
                    .unwrap();
                world.step(DT).unwrap();
                assert_separated(&world);
            }
            // The car would reach the crossing before the walker could
            // clear its far side. Keep out of its swept path while moving.
            let observed = world.pedestrians().iter().find(|p| p.id == id).unwrap();
            assert!((observed.pose.position.y - y).abs() > 1.25);
            assert!(observed.running);
            world
                .sync_ego_pose(Pose3::planar(x - 4.0, y, 0.0), Vec3::ZERO)
                .unwrap();
            observe_run_and_exit(&mut world, id);
            return;
        }
    }
    panic!("no pedestrian entered the crossing");
}

#[test]
fn real_maps_run_mixed_traffic_deterministically_without_overlap_or_deadlock() {
    for (name, steps) in [
        ("ScenarioBasic", 3_000),
        ("TunnelAndBridge", 12_000),
        ("USCityBlockBidirectional", 3_600),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../.local/maps/{name}/{name}.xodr"));
        if !path.is_file() {
            eprintln!("Optional fixture missing: {}", path.display());
            continue;
        }
        let net = RoadNetwork::from_opendrive(&parse_xodr_file(&path).unwrap(), 2.5).unwrap();
        let mut world = OpenWorldTraffic::new(net, TrafficFlowConfig::default(), 2026).unwrap();
        let mut replay = world.clone();
        assert!(
            (3..=6).contains(&world.cyclists().len()),
            "{name}: {}",
            world.cyclists().len()
        );
        let mut anchors = BTreeMap::new();
        let mut peak: f64 = 0.0;
        for tick in 0..steps {
            world.step(DT).unwrap();
            replay.step(DT).unwrap();
            assert_eq!(world.vehicles(), replay.vehicles());
            assert_eq!(world.cyclists(), replay.cyclists());
            assert_eq!(world.pedestrians(), replay.pedestrians());
            assert_separated(&world);
            let signals: BTreeMap<_, _> = world
                .junction_signals()
                .into_iter()
                .map(|signal| (signal.junction_id, signal))
                .collect();
            for cyclist in world.cyclists() {
                assert!((0.0..=7.5).contains(&cyclist.speed));
                peak = peak.max(cyclist.speed);
                let lane = &world.network().driving_lanes[cyclist.lane_index];
                let red =
                    lane.signal_junction_id
                        .zip(lane.signal_group)
                        .is_some_and(|(id, group)| {
                            let signal = &signals[&id];
                            match group {
                                SignalGroup::NorthSouth => signal.north_south != SignalColor::Green,
                                SignalGroup::EastWest => signal.east_west != SignalColor::Green,
                            }
                        });
                let (point, idle) = anchors
                    .entry(cyclist.id)
                    .or_insert((cyclist.pose.position, 0));
                if (point.x - cyclist.pose.position.x).hypot(point.y - cyclist.pose.position.y)
                    > 0.1
                {
                    (*point, *idle) = (cyclist.pose.position, 0);
                } else if !red {
                    *idle += 1;
                }
                assert!(
                    *idle < 900,
                    "{name} tick {tick}: {cyclist:?} stalled in {:?}",
                    lane.key
                );
            }
        }
        assert!(peak >= 4.2, "{name}: {peak}");
    }
}

#[test]
fn crossing_width_controls_two_way_flow_without_overlaps_or_deadlock() {
    let mut times = Vec::new();
    for model in [
        PedestrianModel::CollisionFreeSpeed,
        PedestrianModel::SocialForce,
        PedestrianModel::MovaraNative,
    ] {
        for width in [1.1, 3.0] {
            let mut network = crossing_network(false);
            network.crosswalks[0].width = width;
            let mut world = OpenWorldTraffic::new(
                network,
                TrafficFlowConfig {
                    target_vehicle_count: 0,
                    target_cyclist_count: Some(0),
                    target_pedestrian_count: Some(2),
                    pedestrian_model: model,
                    ..Default::default()
                },
                42,
            )
            .unwrap();
            world.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Red));
            for _ in 0..300 {
                world.step(DT).unwrap();
            }
            let start = world.pedestrians().to_vec();
            assert!(start.iter().all(|p| matches!(
                p.behavior,
                PedestrianBehaviorState::WaitingAtCrosswalk { .. }
            )));
            world.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Green));
            let mut parallel = false;
            let mut finish = None;
            for tick in 0..800 {
                let before = world.pedestrians().to_vec();
                world.step(DT).unwrap();
                assert_separated(&world);
                for (a, b) in before.iter().zip(world.pedestrians()) {
                    let (a, b) = (a.pose.position, b.pose.position);
                    assert!((a.x - b.x).hypot(a.y - b.y) <= 1.45 * DT + 1e-8);
                }
                parallel |= world
                    .pedestrians()
                    .iter()
                    .all(|p| matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }));
                if start
                    .iter()
                    .zip(world.pedestrians())
                    .all(|(a, b)| a.sidewalk_index != b.sidewalk_index)
                {
                    finish = Some(tick);
                    break;
                }
            }
            assert_eq!(parallel, width > 2.0);
            let end = finish
                .unwrap_or_else(|| panic!("{model:?} width={width}: {:?}", world.pedestrians()));
            if width > 2.0 {
                times.push(end);
            }
        }
    }
    times.sort_unstable();
    times.dedup();
    assert_eq!(
        times.len(),
        3,
        "each walking law has a different acceleration profile"
    );
}

#[test]
fn walking_population_is_explicit_seeded_and_collision_free() {
    let mut net = crossing_network(false);
    net.crosswalks.clear();
    let create = |count| {
        OpenWorldTraffic::new(
            net.clone(),
            TrafficFlowConfig {
                target_vehicle_count: 0,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(count),
                ..Default::default()
            },
            105,
        )
    };
    assert!(create(0).unwrap().pedestrians().is_empty());
    assert!(create(500).is_err());
    let mut a = create(14).unwrap();
    let mut b = create(14).unwrap();
    for _ in 0..600 {
        a.step(DT).unwrap();
        b.step(DT).unwrap();
        assert_eq!(a.pedestrians().len(), 14);
        assert_eq!(a.pedestrians(), b.pedestrians());
        assert_separated(&a);
    }
}

#[test]
fn walker_continues_across_same_level_sections_only() {
    for dz in [0.0, 6.0] {
        let mut net = crossing_network(false);
        net.crosswalks.clear();
        let pt = |x, z| Vec3::new(x, 1.0, z);
        net.sidewalks = vec![vec![pt(0., 0.), pt(7., 0.)], vec![pt(14., dz), pt(7., dz)]];
        let mut world = OpenWorldTraffic::new(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 0,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(1),
                ..Default::default()
            },
            12,
        )
        .unwrap();
        let initial = world.pedestrians()[0].sidewalk_index;
        let mut changed = false;
        for _ in 0..800 {
            world.step(DT).unwrap();
            changed |= world.pedestrians()[0].sidewalk_index != initial;
        }
        assert_eq!(changed, dz == 0.);
    }
}

#[test]
fn native_pedestrians_wait_for_a_fast_approach_then_cross_after_clearance() {
    let mut world = OpenWorldTraffic::new(
        crossing_network(false),
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    world.set_ego_external_physics(true).unwrap();
    // Keep presenting the same short time gap at an uncontrolled crossing.
    for _ in 0..300 {
        world
            .sync_ego_pose(Pose3::planar(43., -1.75, 0.), Vec3::new(9., 0., 0.))
            .unwrap();
        world.step(DT).unwrap();
        assert!(
            !world
                .pedestrians()
                .iter()
                .any(|p| matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }))
        );
    }
    world
        .sync_ego_pose(Pose3::planar(75., -1.75, 0.), Vec3::new(9., 0., 0.))
        .unwrap();
    for _ in 0..50 {
        world.step(DT).unwrap();
    }
    assert!(
        world
            .pedestrians()
            .iter()
            .all(|p| matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }))
    );
}

#[test]
fn native_vehicle_negotiates_an_unsignalized_crossing_and_resumes() {
    let mut world = OpenWorldTraffic::new(
        crossing_network(false),
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(2),
            heterogeneity: 0.0,
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let mut early = false;
    let mut crossed = false;
    for _ in 0..1000 {
        world.step(DT).unwrap();
        assert_separated(&world);
        let car = &world.vehicles()[0];
        let waiting = world.pedestrians().iter().any(|p| {
            matches!(
                p.behavior,
                PedestrianBehaviorState::WaitingAtCrosswalk { .. }
            )
        });
        let crossing = world
            .pedestrians()
            .iter()
            .any(|p| matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }));
        let step = car.longitudinal_step.unwrap();
        if step.stop_reason == Some(movara_core::road_network::StopReason::Pedestrian) {
            assert!(
                world
                    .pedestrians()
                    .iter()
                    .any(|p| Some(p.id) == step.stop_id)
            );
        }
        early |= waiting
            && !crossing
            && car.longitudinal_step.unwrap().stop_reason
                == Some(movara_core::road_network::StopReason::Pedestrian);
        crossed |= crossing && car.pose.position.x < 60.;
        if car.pose.position.x > 63. {
            assert!(early && crossed, "early={early}, crossed={crossed}");
            return;
        }
    }
    panic!("traffic did not resume");
}

#[test]
fn destination_controls_crossing_and_holds_after_arrival() {
    use movara_core::{SidewalkPosition, WalkExit};
    let mut world = OpenWorldTraffic::new(
        crossing_network(false),
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(1),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let p = &world.pedestrians()[0];
    let id = p.id;
    let start = SidewalkPosition {
        sidewalk: p.sidewalk_index,
        s: p.s_along_path,
    };
    let target = SidewalkPosition {
        sidewalk: 1 - start.sidewalk,
        s: 40.,
    };
    let route = world.pedestrian_route(start, target).unwrap();
    assert_eq!(route.legs.len(), 2);
    assert_eq!(route.legs[0].exit, WalkExit::Crosswalk(0));
    assert_eq!(route.legs[1].exit, WalkExit::Destination);
    assert!((route.distance_m - ((route.legs[0].to_s - start.s).abs() + 5.5 + 20.)).abs() < 1e-7);
    world.set_pedestrian_destination(id, Some(target)).unwrap();
    for s in [f64::NAN, -1., 81.] {
        assert!(
            world
                .set_pedestrian_destination(id, Some(SidewalkPosition { s, ..target }))
                .is_err()
        );
        assert_eq!(world.pedestrians()[0].destination(), Some(target));
    }
    world.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Red));
    for _ in 0..350 {
        world.step(DT).unwrap();
    }
    assert!(matches!(
        world.pedestrians()[0].behavior,
        PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id: 0 }
    ));
    world.set_signal_override(SignalGroup::NorthSouth, Some(SignalColor::Green));
    let mut crossed = false;
    for _ in 0..1500 {
        let prior = world.pedestrians()[0].pose.position;
        world.step(DT).unwrap();
        let p = &world.pedestrians()[0];
        assert!((prior.x - p.pose.position.x).hypot(prior.y - p.pose.position.y) < 0.07);
        if matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }) && !crossed {
            crossed = true;
            assert!(world.set_pedestrian_destination(id, Some(start)).is_err());
        }
        if world.pedestrians()[0].has_arrived() {
            break;
        }
    }
    let p = &world.pedestrians()[0];
    assert!(crossed && p.has_arrived());
    assert_eq!(p.sidewalk_index, target.sidewalk);
    assert_eq!(p.s_along_path, target.s);
    assert_eq!(p.speed, 0.);
    let pose = p.pose;
    for _ in 0..100 {
        world.step(DT).unwrap();
    }
    assert_eq!(world.pedestrians()[0].pose, pose);

    // Passing a crossing on the same sidewalk must not force an unwanted turn.
    let onward = SidewalkPosition {
        sidewalk: target.sidewalk,
        s: if route.legs[1].from.s > 40. { 75. } else { 5. },
    };
    world.set_pedestrian_destination(id, Some(onward)).unwrap();
    for _ in 0..1700 {
        world.step(DT).unwrap();
        let p = &world.pedestrians()[0];
        assert!(matches!(
            p.behavior,
            PedestrianBehaviorState::SidewalkWalk { .. }
        ));
        if p.has_arrived() {
            break;
        }
    }
    assert_eq!(world.pedestrians()[0].s_along_path, onward.s);
    assert!(world.pedestrians()[0].has_arrived());
    world.set_pedestrian_destination(id, None).unwrap();
    world.step(DT).unwrap();
    assert_ne!(world.pedestrians()[0].s_along_path, onward.s);
}

#[test]
fn routing_uses_nearest_viable_crossing_or_reports_disconnected_paths() {
    use movara_core::{SidewalkPosition, WalkExit};
    let mut network = crossing_network(false);
    let mut other = network.crosswalks[0].clone();
    other.center.x = 15.;
    network.crosswalks.push(other);
    let world_for = |net| {
        OpenWorldTraffic::new(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 0,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(0),
                ..Default::default()
            },
            7,
        )
        .unwrap()
    };
    let world = world_for(network.clone());
    let a = SidewalkPosition {
        sidewalk: 0,
        s: 67.,
    };
    let b = SidewalkPosition {
        sidewalk: 1,
        s: 20.,
    };
    let route = world.pedestrian_route(a, b).unwrap();
    assert_eq!(route.legs[0].exit, WalkExit::Crosswalk(1));
    assert!((route.distance_m - 12.5).abs() < 1e-8);
    assert_eq!(
        world.pedestrian_route(b, a).unwrap().distance_m,
        route.distance_m
    );
    network.crosswalks.clear();
    assert!(world_for(network).pedestrian_route(a, b).is_err());
}

#[test]
fn town10_walker_follows_a_multiblock_route_to_the_selected_position() {
    use movara_core::{SidewalkPosition, WalkExit};
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let map = parse_xodr_file(&source).unwrap();
    let network = RoadNetwork::from_layout(&map.layout, 2.5).unwrap();
    let mut world = OpenWorldTraffic::new(
        network,
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(1),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let p = &world.pedestrians()[0];
    let id = p.id;
    let start = SidewalkPosition {
        sidewalk: p.sidewalk_index,
        s: p.s_along_path,
    };
    // Select a reachable destination by route complexity, without freezing a spawn pose.
    let (goal, route) = (0..world.network().sidewalks.len())
        .map(|sidewalk| {
            let goal = SidewalkPosition {
                sidewalk,
                s: 0.5 * world.sidewalk_length(sidewalk).unwrap(),
            };
            (goal, world.pedestrian_route(start, goal).unwrap())
        })
        .filter(|(_, route)| {
            route
                .legs
                .iter()
                .any(|l| matches!(l.exit, WalkExit::Crosswalk(_)))
        })
        .max_by_key(|(_, route)| route.legs.len())
        .unwrap();
    assert!(route.legs.iter().any(|l| l.exit == WalkExit::Join));
    // Check the independent XY destination API across real sidewalk seams.
    let mut xy = world.clone();
    let points = &xy.network().sidewalks[goal.sidewalk];
    let point = points[points.len() / 2].xy();
    let (itinerary, line) = xy.set_pedestrian_point(id, goal.sidewalk, point).unwrap();
    assert_eq!(line.last().unwrap().xy(), point);
    assert!(itinerary.legs.iter().any(|l| l.exit == WalkExit::Join));
    for _ in 0..20000 {
        let before = xy.pedestrians()[0].pose.position;
        xy.step(0.05).unwrap();
        let walker = &xy.pedestrians()[0];
        let after = walker.pose.position;
        assert!(
            (after.x - before.x)
                .hypot(after.y - before.y)
                .hypot(after.z - before.z)
                < 0.16
        );
        if walker.has_arrived() {
            break;
        }
    }
    assert!(xy.pedestrians()[0].has_arrived());
    assert_eq!(xy.pedestrians()[0].pose.position.xy(), point);
    let mut visited = vec![start.sidewalk];
    let mut crossed = Vec::new();
    world.set_pedestrian_destination(id, Some(goal)).unwrap();
    for _ in 0..20000 {
        let old = &world.pedestrians()[0];
        let previous = old.pose.position;
        let waiting = matches!(
            old.behavior,
            PedestrianBehaviorState::WaitingAtCrosswalk { .. }
        );
        world.step(0.05).unwrap();
        let p = &world.pedestrians()[0];
        let now = p.pose.position;
        assert!(
            (now.x - previous.x)
                .hypot(now.y - previous.y)
                .hypot(now.z - previous.z)
                < 0.16
        );
        if visited.last() != Some(&p.sidewalk_index) {
            visited.push(p.sidewalk_index);
        }
        if waiting && let PedestrianBehaviorState::Crossing { crosswalk_id, .. } = p.behavior {
            crossed.push(crosswalk_id as usize);
        }
        if p.has_arrived() {
            break;
        }
    }
    let p = &world.pedestrians()[0];
    assert!(p.has_arrived());
    assert_eq!(p.s_along_path, goal.s);
    assert_eq!(
        visited,
        route
            .legs
            .iter()
            .map(|leg| leg.from.sidewalk)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        crossed,
        route
            .legs
            .iter()
            .filter_map(|leg| match leg.exit {
                WalkExit::Crosswalk(id) => Some(id),
                _ => None,
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn walking_preview_and_motion_use_the_same_directed_landing() {
    let mut world = OpenWorldTraffic::new(
        crossing_network(false),
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(1),
            pedestrian_model: PedestrianModel::MovaraNative,
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let p = &world.pedestrians()[0];
    let id = p.id;
    let dest = 1 - p.sidewalk_index;
    let start = p.pose.position;
    let target = world.network().sidewalks[dest][0].y;
    let (_, points) = world
        .set_pedestrian_point(id, dest, movara_core::Vec2::new(39., target))
        .unwrap();
    let dir = (target - start.y).signum();
    let strip_x = 60. + dir * 0.46;
    let crossing = points
        .windows(2)
        .find(|w| (w[1].y - w[0].y) * dir > 4.)
        .unwrap();
    assert!((crossing[0].x - strip_x).abs() < 1e-6);
    assert!((crossing[1].x - strip_x).abs() < 1e-6);
    // A detour to the sidewalk's graph node makes a spurious triangle.
    assert!(!points.iter().any(|p| (p.x - 60.).abs() < 1e-6));
    let mut entered = false;
    for _ in 0..1800 {
        let before = world.pedestrians()[0].pose.position;
        world.step(DT).unwrap();
        let p = &world.pedestrians()[0];
        let pos = p.pose.position;
        assert!((pos.x - before.x).hypot(pos.y - before.y) < 0.07);
        if matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }) {
            entered = true;
            assert!((pos.x - strip_x).abs() < 1e-6);
            assert!((pos.y - before.y) * dir >= -1e-6);
        }
        if p.has_arrived() {
            break;
        }
    }
    assert!(entered && world.pedestrians()[0].has_arrived());
}
