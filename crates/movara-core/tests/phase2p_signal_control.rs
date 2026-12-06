use std::collections::BTreeMap;
use std::path::Path;

use movara_core::contact::footprints_overlap;
use movara_core::road_network::are_vertically_separated;
use movara_core::signal_control::JunctionPhase::*;
use movara_core::{
    Footprint, JunctionDemand, JunctionSignalController, JunctionSignalOverride, JunctionTiming,
    OpenWorldTraffic, ProgressionAxis, RoadNetwork, SignalColor, SignalControlStrategy,
    SignalControllerConfig, SignalGroup, Simulation, SimulationConfig, TrafficFlowConfig,
    parse_xodr_file,
};

#[test]
fn fixed_time_applies_independent_cycles_and_offsets() {
    let mut controller = JunctionSignalController::new([(1, 0.0, 0.0), (2, 80.0, 0.0)]);
    let timing = JunctionTiming {
        ns_green_s: 8.0,
        ew_green_s: 16.0,
        offset_s: -4.0,
        ..Default::default()
    };
    controller
        .set_junction_signal(2, timing, JunctionSignalOverride::Auto)
        .unwrap();
    let initial = controller.snapshots();
    assert_eq!(initial[0].remaining_s, Some(14.0));
    assert_eq!(initial[1].remaining_s, Some(4.0));
    controller.advance(4.0, &BTreeMap::new()).unwrap();
    let next = controller.snapshots();
    assert_eq!(next[0].phase, NorthSouthGreen);
    assert_eq!(next[1].phase, NorthSouthYellow);
    assert_eq!(next[1].timing, timing);
    controller.advance(4.0, &BTreeMap::new()).unwrap();
    assert_eq!(controller.snapshots()[1].remaining_s, Some(16.0));

    let mut sim = Simulation::new_empty(SimulationConfig::default()).unwrap();
    let before = sim.snapshot();
    assert_eq!(before.junction_signals[0].junction_id, 0);
    assert_eq!(
        (before.junction_signals[0].x, before.junction_signals[0].y),
        (0.0, 0.0)
    );
    assert!(
        sim.set_junction_signal(
            0,
            JunctionTiming {
                offset_s: f64::INFINITY,
                ..timing
            },
            JunctionSignalOverride::Auto
        )
        .is_err()
    );
    assert!(
        sim.set_signal_controller(SignalControllerConfig {
            max_green_s: 2.0,
            ..Default::default()
        })
        .is_err()
    );
    assert!(sim.advance_junction_signal_phase(99).is_err());
    assert_eq!(sim.snapshot(), before);
}

#[test]
fn actuated_times_the_gap_and_maximum_green() {
    let mut controller = JunctionSignalController::new([(1, 0.0, 0.0)]);
    controller
        .set_signal_controller(SignalControllerConfig {
            strategy: SignalControlStrategy::Actuated,
            min_green_s: 4.0,
            max_green_s: 12.0,
            gap_out_s: 3.0,
            ..Default::default()
        })
        .unwrap();
    let mut demand = BTreeMap::from([(
        1,
        JunctionDemand {
            queued: [0, 3],
            approaching: [true, true],
            ..Default::default()
        },
    )]);
    controller.advance(5.0, &demand).unwrap();
    assert_eq!(controller.snapshots()[0].phase, NorthSouthGreen);
    demand.get_mut(&1).unwrap().approaching[0] = false;
    controller.advance(2.0, &demand).unwrap();
    assert_eq!(controller.snapshots()[0].phase, NorthSouthGreen);
    controller.advance(1.0, &demand).unwrap();
    assert_eq!(controller.snapshots()[0].phase, NorthSouthYellow);
    controller.advance(15.0, &demand).unwrap();
    let snapshot = &controller.snapshots()[0];
    assert_eq!(snapshot.phase, EastWestGreen);
    assert_eq!(snapshot.remaining_s, Some(1.0));
    assert_eq!(snapshot.ew_wait_s, 69.0);
    controller.advance(1.0, &demand).unwrap();
    assert_eq!(controller.snapshots()[0].phase, EastWestYellow);
}

#[test]
fn max_pressure_accounts_for_downstream_queues() {
    let mut controller = JunctionSignalController::new([(1, 0.0, 0.0), (2, 10.0, 0.0)]);
    controller
        .set_signal_controller(SignalControllerConfig {
            strategy: SignalControlStrategy::MaxPressure,
            max_green_s: 12.0,
            ..Default::default()
        })
        .unwrap();
    let demand = BTreeMap::from([
        (
            1,
            JunctionDemand {
                queued: [8, 6],
                downstream: [5.0, 1.0],
                ..Default::default()
            },
        ),
        (
            2,
            JunctionDemand {
                queued: [8, 6],
                downstream: [0.0, 1.0],
                ..Default::default()
            },
        ),
    ]);
    controller.advance(8.0, &demand).unwrap();
    let snapshot = controller.snapshots();
    assert_eq!(snapshot[0].phase, EastWestGreen);
    assert_eq!(snapshot[1].phase, NorthSouthGreen);
    controller.advance(4.0, &demand).unwrap();
    assert_eq!(controller.snapshots()[1].phase, NorthSouthYellow);
}

#[test]
fn manual_advance_and_holds_keep_clearance_intervals() {
    use JunctionSignalOverride::*;
    let mut controller = JunctionSignalController::new([(1, 0.0, 0.0), (2, 0.0, 10.0)]);
    let timing = JunctionTiming::default();
    let demand = BTreeMap::new();
    controller.advance_junction_signal_phase(1).unwrap();
    controller.advance_junction_signal_phase(1).unwrap();
    assert_eq!(controller.snapshots()[0].phase, NorthSouthYellow);
    assert_eq!(controller.snapshots()[1].phase, NorthSouthGreen);
    controller.advance(3.0, &demand).unwrap();
    controller.advance_junction_signal_phase(1).unwrap();
    assert_eq!(controller.snapshots()[0].phase, AllRedToEastWest);
    controller.advance(1.0, &demand).unwrap();
    assert_eq!(controller.snapshots()[0].phase, EastWestGreen);

    for (mode, clearance, held) in [
        (HoldNorthSouthGreen, EastWestYellow, NorthSouthGreen),
        (HoldEastWestGreen, NorthSouthYellow, EastWestGreen),
        (HoldAllRed, EastWestYellow, AllRedToNorthSouth),
    ] {
        controller.set_junction_signal(1, timing, mode).unwrap();
        assert_eq!(controller.snapshots()[0].phase, clearance);
        controller.advance(100.0, &demand).unwrap();
        assert_eq!(controller.snapshots()[0].phase, held);
        assert_eq!(controller.snapshots()[0].remaining_s, None);
    }
    controller.set_junction_signal(1, timing, Auto).unwrap();
    controller.advance(0.25, &demand).unwrap();
    assert_eq!(controller.snapshots()[0].phase, NorthSouthGreen);
    assert_eq!(controller.snapshots()[0].remaining_s, Some(13.75));
}

#[test]
fn all_strategies_replay_and_green_wave_uses_the_selected_axis() {
    let observations = BTreeMap::from([(
        2,
        JunctionDemand {
            queued: [0, 5],
            approaching: [false, true],
            ..Default::default()
        },
    )]);
    for strategy in [
        SignalControlStrategy::FixedTime,
        SignalControlStrategy::Actuated,
        SignalControlStrategy::GreenWave,
        SignalControlStrategy::MaxPressure,
    ] {
        let mut first = JunctionSignalController::new([(1, 200.0, 50.0), (2, 10.0, 90.0)]);
        first
            .set_signal_controller(SignalControllerConfig {
                strategy,
                progression_axis: ProgressionAxis::Y,
                progression_speed_mps: 10.0,
                ..Default::default()
            })
            .unwrap();
        if strategy == SignalControlStrategy::GreenWave {
            let snapshot = first.snapshots();
            assert_eq!(snapshot[0].timing.offset_s, 0.0);
            assert_eq!(snapshot[1].timing.offset_s, 4.0);
            assert_ne!(snapshot[0].phase, snapshot[1].phase);
        }
        let mut replay = first.clone();
        for dt in [0.25, 1.0, 12.0, 40.0, 21.5, 500.0] {
            first.advance(dt, &observations).unwrap();
            replay.advance(dt, &observations).unwrap();
            assert_eq!(first.snapshots(), replay.snapshots());
        }
    }
}

#[test]
fn city_green_wave_runs_independent_signals_without_stalls_or_overlap() {
    let name = "USCityBlockBidirectional";
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../.local/maps/{name}/{name}.xodr"));
    if !path.is_file() {
        eprintln!("Optional city fixture unavailable at {}", path.display());
        return;
    }
    let map = parse_xodr_file(&path).unwrap();
    let network = RoadNetwork::from_opendrive(&map, 2.5).unwrap();
    let signalized_roads: std::collections::BTreeSet<_> = map
        .roads
        .iter()
        .filter(|road| road.signals.iter().any(|signal| signal.dynamic))
        .filter_map(|road| road.junction_id.as_deref()?.parse::<u64>().ok())
        .collect();
    assert!(signalized_roads.len() > 2);
    for id in signalized_roads {
        assert!(
            network
                .signalized_junctions
                .iter()
                .any(|junction| junction.junction_id == id)
        );
    }
    for junction in &network.signalized_junctions {
        for (group, lanes) in [
            (SignalGroup::NorthSouth, &junction.ns_entrances),
            (SignalGroup::EastWest, &junction.ew_entrances),
        ] {
            for &lane in lanes {
                assert_eq!(network.driving_lanes[lane].signal_group, Some(group));
                assert_eq!(
                    network.driving_lanes[lane].signal_junction_id,
                    Some(junction.junction_id)
                );
            }
        }
    }
    let config = TrafficFlowConfig {
        heterogeneity: 1.0,
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network, config, 2026).unwrap();
    world
        .set_signal_controller(SignalControllerConfig {
            strategy: SignalControlStrategy::GreenWave,
            ..Default::default()
        })
        .unwrap();
    let initial = world.junction_signals();
    assert!(
        initial
            .iter()
            .any(|signal| signal.phase != initial[0].phase)
    );
    assert!(
        initial
            .iter()
            .any(|signal| signal.timing.offset_s != initial[0].timing.offset_s)
    );
    let footprint = Footprint::Rectangle {
        length: config.vehicle_length,
        width: config.vehicle_width,
    };
    let mut anchors = BTreeMap::new();
    let mut saw_queue = false;
    let (mut speed_sum, mut samples) = (0.0, 0);
    for tick in 1..=3_600 {
        world.step(0.02).unwrap();
        let signals: BTreeMap<_, _> = world
            .junction_signals()
            .into_iter()
            .map(|signal| (signal.junction_id, signal))
            .collect();
        saw_queue |= signals
            .values()
            .any(|signal| signal.ns_queue > 0 || signal.ew_queue > 0);
        let cars = world.vehicles();
        for (index, car) in cars.iter().enumerate() {
            for other in &cars[index + 1..] {
                assert!(
                    are_vertically_separated(
                        car.pose.position.z,
                        config.vehicle_height,
                        other.pose.position.z,
                        config.vehicle_height
                    ) || !footprints_overlap(footprint, car.pose, footprint, other.pose)
                );
            }
            if tick > 3_100 {
                speed_sum += car.speed;
                samples += 1;
            }
            let lane = &world.network().driving_lanes[car.lane_index];
            let waiting_at_signal = lane.signal_junction_id.zip(lane.signal_group).is_some_and(
                |(id, group)| match group {
                    SignalGroup::NorthSouth => signals[&id].north_south != SignalColor::Green,
                    SignalGroup::EastWest => signals[&id].east_west != SignalColor::Green,
                },
            );
            let (point, green_ticks) = anchors.entry(car.id).or_insert((car.pose.position, 0));
            if (point.x - car.pose.position.x).hypot(point.y - car.pose.position.y) > 0.1 {
                (*point, *green_ticks) = (car.pose.position, 0);
            } else if !waiting_at_signal {
                *green_ticks += 1;
            }
            assert!(
                *green_ticks < 500,
                "step {tick}: stalled {:?} {car:?}",
                lane.key
            );
        }
    }
    assert!(saw_queue);
    assert!(speed_sum / f64::from(samples) > 3.0);
}
