use std::collections::BTreeMap;
use std::path::Path;

use movara_core::contact::footprints_overlap;
use movara_core::road_network::are_vertically_separated;
use movara_core::signal_control::JunctionPhase::*;
use movara_core::traffic_model::DriverStyle;
use movara_core::{
    ApproachDirection, Footprint, JunctionDemand, JunctionSignalController, JunctionSignalOverride,
    JunctionTiming, OpenWorldTraffic, PhasingScheme, ProgressionAxis, RoadNetwork, SignalColor,
    SignalControlStrategy, SignalControllerConfig, SignalGroup, Simulation, SimulationConfig,
    TrafficFlowConfig, parse_xodr, parse_xodr_file,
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
        .layout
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

#[test]
fn protected_left_turn_4_phase_cycle_overrides_and_serde_compat() {
    let default_timing = JunctionTiming::default();
    assert_eq!(default_timing.phasing_scheme, PhasingScheme::TwoPhase);
    assert_eq!(default_timing.ns_left_green_s, 8.0);
    assert_eq!(default_timing.ew_left_green_s, 8.0);
    assert!(default_timing.right_turn_on_red);

    // Validate left-turn green bounds (3.0..=60.0).
    let mut controller = JunctionSignalController::new([(1, 0.0, 0.0)]);
    for bad in [2.9, 60.1, f64::NAN] {
        assert!(
            controller
                .set_junction_signal(
                    1,
                    JunctionTiming {
                        ns_left_green_s: bad,
                        ..Default::default()
                    },
                    JunctionSignalOverride::Auto,
                )
                .is_err()
        );
        assert!(
            controller
                .set_junction_signal(
                    1,
                    JunctionTiming {
                        ew_left_green_s: bad,
                        ..Default::default()
                    },
                    JunctionSignalOverride::Auto,
                )
                .is_err()
        );
    }

    let timing = JunctionTiming {
        ns_green_s: 6.0,
        ns_left_green_s: 4.0,
        ew_green_s: 5.0,
        ew_left_green_s: 3.0,
        yellow_s: 2.0,
        all_red_s: 1.0,
        phasing_scheme: PhasingScheme::ProtectedLeft,
        offset_s: 0.0,
        ..Default::default()
    };
    controller
        .set_junction_signal(1, timing, JunctionSignalOverride::Auto)
        .unwrap();

    let expected = [
        (
            0.0,
            NorthSouthGreen,
            SignalColor::Green,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(6.0),
        ),
        (
            6.0,
            NorthSouthYellow,
            SignalColor::Yellow,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToNorthSouthLeft,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            NorthSouthLeftGreen,
            SignalColor::Red,
            SignalColor::Green,
            SignalColor::Red,
            SignalColor::Red,
            Some(4.0),
        ),
        (
            4.0,
            NorthSouthLeftYellow,
            SignalColor::Red,
            SignalColor::Yellow,
            SignalColor::Red,
            SignalColor::Red,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToEastWest,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            EastWestGreen,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Green,
            SignalColor::Red,
            Some(5.0),
        ),
        (
            5.0,
            EastWestYellow,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Yellow,
            SignalColor::Red,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToEastWestLeft,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            EastWestLeftGreen,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Green,
            Some(3.0),
        ),
        (
            3.0,
            EastWestLeftYellow,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Yellow,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToNorthSouth,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            NorthSouthGreen,
            SignalColor::Green,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(6.0),
        ),
    ];

    let demand = BTreeMap::new();
    for (dt, phase, ns, nsl, ew, ewl, rem) in expected {
        if dt > 0.0 {
            controller.advance(dt, &demand).unwrap();
        }
        let snap = &controller.snapshots()[0];
        assert_eq!(snap.phase, phase);
        assert_eq!(snap.north_south, ns);
        assert_eq!(snap.north_south_left, nsl);
        assert_eq!(snap.east_west, ew);
        assert_eq!(snap.east_west_left, ewl);
        assert_eq!(snap.remaining_s, rem);
    }

    // Manual phase advance enters left-turn phase after clearance.
    controller.advance_junction_signal_phase(1).unwrap();
    assert_eq!(controller.snapshots()[0].phase, NorthSouthYellow);
    controller.advance(3.0, &demand).unwrap();
    assert_eq!(controller.snapshots()[0].phase, NorthSouthLeftGreen);

    // Hold overrides for left-turn phases preserve yellow/all-red clearance.
    for (mode, clearance, held) in [
        (
            JunctionSignalOverride::HoldEastWestLeftGreen,
            NorthSouthLeftYellow,
            EastWestLeftGreen,
        ),
        (
            JunctionSignalOverride::HoldNorthSouthLeftGreen,
            EastWestLeftYellow,
            NorthSouthLeftGreen,
        ),
    ] {
        controller.set_junction_signal(1, timing, mode).unwrap();
        assert_eq!(controller.snapshots()[0].phase, clearance);
        controller.advance(50.0, &demand).unwrap();
        let snap = &controller.snapshots()[0];
        assert_eq!(snap.phase, held);
        assert_eq!(snap.remaining_s, None);
    }
}

#[test]
fn protected_left_turn_all_strategies_support_four_phases() {
    let observations = BTreeMap::from([(
        2,
        JunctionDemand {
            queued: [1, 2],
            approaching: [false, true],
            left_queued: [6, 3],
            left_approaching: [true, false],
            left_downstream: [0.0, 1.0],
            ..Default::default()
        },
    )]);
    let timing = JunctionTiming {
        phasing_scheme: PhasingScheme::ProtectedLeft,
        ns_green_s: 6.0,
        ns_left_green_s: 5.0,
        ew_green_s: 6.0,
        ew_left_green_s: 4.0,
        yellow_s: 2.0,
        all_red_s: 1.0,
        offset_s: 0.0,
        ..Default::default()
    };

    for strategy in [
        SignalControlStrategy::FixedTime,
        SignalControlStrategy::Actuated,
        SignalControlStrategy::GreenWave,
        SignalControlStrategy::MaxPressure,
    ] {
        let mut controller = JunctionSignalController::new([(1, 0.0, 0.0), (2, 0.0, 80.0)]);
        controller
            .set_junction_signal(1, timing, JunctionSignalOverride::Auto)
            .unwrap();
        controller
            .set_junction_signal(2, timing, JunctionSignalOverride::Auto)
            .unwrap();
        controller
            .set_signal_controller(SignalControllerConfig {
                strategy,
                min_green_s: 4.0,
                max_green_s: 10.0,
                yellow_s: 2.0,
                all_red_s: 1.0,
                gap_out_s: 2.0,
                progression_axis: ProgressionAxis::Y,
                progression_speed_mps: 10.0,
                ..Default::default()
            })
            .unwrap();

        let snap = &controller.snapshots()[1];
        assert_eq!(snap.ns_left_queue, 0);
        if strategy == SignalControlStrategy::GreenWave {
            assert_eq!(snap.timing.offset_s, 8.0);
        }

        let mut replay = controller.clone();
        let mut saw_ns = false;
        let mut saw_ns_left = false;
        let mut saw_ew = false;
        let mut saw_ew_left = false;
        for _ in 0..60 {
            controller.advance(1.0, &observations).unwrap();
            replay.advance(1.0, &observations).unwrap();
            assert_eq!(controller.snapshots(), replay.snapshots());
            let snap = &controller.snapshots()[1];
            assert_eq!(snap.ns_left_queue, 6);
            assert_eq!(snap.ew_left_queue, 3);
            saw_ns |= snap.phase == NorthSouthGreen;
            saw_ns_left |= snap.phase == NorthSouthLeftGreen;
            saw_ew |= snap.phase == EastWestGreen;
            saw_ew_left |= snap.phase == EastWestLeftGreen;
        }
        assert!(saw_ns && saw_ns_left && saw_ew && saw_ew_left);
        controller.advance(500.0, &observations).unwrap();
        replay.advance(500.0, &observations).unwrap();
        assert_eq!(controller.snapshots(), replay.snapshots());
    }

    // Explicitly verify Actuated gaps out NS through when left queue waits and no NS through flow.
    let mut actuated = JunctionSignalController::new([(1, 0.0, 0.0)]);
    actuated
        .set_junction_signal(1, timing, JunctionSignalOverride::Auto)
        .unwrap();
    actuated
        .set_signal_controller(SignalControllerConfig {
            strategy: SignalControlStrategy::Actuated,
            min_green_s: 4.0,
            max_green_s: 12.0,
            yellow_s: 2.0,
            all_red_s: 1.0,
            gap_out_s: 2.0,
            ..Default::default()
        })
        .unwrap();
    let demand = BTreeMap::from([(
        1,
        JunctionDemand {
            queued: [0, 0],
            approaching: [false, false],
            left_queued: [2, 0],
            left_approaching: [true, false],
            ..Default::default()
        },
    )]);
    actuated.advance(4.0, &demand).unwrap();
    assert_eq!(actuated.snapshots()[0].phase, NorthSouthYellow);
    actuated.advance(3.0, &demand).unwrap();
    let snap = &actuated.snapshots()[0];
    assert_eq!(snap.phase, NorthSouthLeftGreen);
    assert_eq!(snap.north_south_left, SignalColor::Green);
    assert_eq!(snap.ns_left_queue, 2);

    // Explicitly verify MaxPressure prioritizes higher-pressure left turn phase over NS through.
    let mut mp = JunctionSignalController::new([(1, 0.0, 0.0)]);
    mp.set_junction_signal(1, timing, JunctionSignalOverride::Auto)
        .unwrap();
    mp.set_signal_controller(SignalControllerConfig {
        strategy: SignalControlStrategy::MaxPressure,
        min_green_s: 4.0,
        max_green_s: 12.0,
        yellow_s: 2.0,
        all_red_s: 1.0,
        ..Default::default()
    })
    .unwrap();
    let mp_demand = BTreeMap::from([(
        1,
        JunctionDemand {
            queued: [2, 1],
            left_queued: [9, 1],
            ..Default::default()
        },
    )]);
    mp.advance(4.0, &mp_demand).unwrap();
    assert_eq!(mp.snapshots()[0].phase, NorthSouthYellow);
    mp.advance(3.0, &mp_demand).unwrap();
    assert_eq!(mp.snapshots()[0].phase, NorthSouthLeftGreen);
    mp.advance(8.0, &mp_demand).unwrap();
    assert_eq!(mp.snapshots()[0].phase, NorthSouthLeftGreen);
}

fn protected_left_turn_network() -> RoadNetwork {
    // 4-arm signalized junction around (0, 0):
    // - South approach (road 1, y: -70 -> -10, +Y): lane -1 is dedicated left turn, lane -2 is through.
    // - North exit (road 2, y: 10 -> 70, +Y): lane -1 receives through traffic from road 1 lane -2.
    // - West exit (road 3, x: -10 -> -70, -X): lane -1 receives left turn traffic from road 1 lane -1.
    // - East approach (road 4, x: 70 -> 10, -X): lane -1 goes straight to West exit road 3 lane -1.
    let xml = r#"<OpenDRIVE>
  <header revMajor="1" revMinor="8"/>
  <road id="1" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="0" y="-70" hdg="1.5707963267948966" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
      <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="101" name="sig_s" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="2" length="60" junction="-1">
    <link><predecessor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="3.5" y="10" hdg="1.5707963267948966" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="3" length="60" junction="-1">
    <link><predecessor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="-10" y="0" hdg="3.141592653589793" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="4" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="70" y="0" hdg="3.141592653589793" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="102" name="sig_e" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="101" length="20" junction="10">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
      <successor elementType="road" elementId="2" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="3.5" y="-10" hdg="1.5707963267948966" length="20"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving">
        <link><predecessor id="-2"/><successor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
      </lane>
    </right></laneSection></lanes>
  </road>
  <road id="102" length="15.707963267948966" junction="10">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="0" y="-10" hdg="1.5707963267948966" length="15.707963267948966"><arc curvature="0.1"/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving">
        <link><predecessor id="-1"/><successor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
      </lane>
    </right></laneSection></lanes>
  </road>
  <road id="103" length="20" junction="10">
    <link>
      <predecessor elementType="road" elementId="4" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="10" y="0" hdg="3.141592653589793" length="20"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving">
        <link><predecessor id="-1"/><successor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
      </lane>
    </right></laneSection></lanes>
  </road>
  <junction id="10" name="J10">
    <connection id="1" incomingRoad="1" connectingRoad="101" contactPoint="start">
      <laneLink from="-2" to="-1"/>
    </connection>
    <connection id="2" incomingRoad="1" connectingRoad="102" contactPoint="start">
      <laneLink from="-1" to="-1"/>
    </connection>
    <connection id="3" incomingRoad="4" connectingRoad="103" contactPoint="start">
      <laneLink from="-1" to="-1"/>
    </connection>
  </junction>
</OpenDRIVE>"#;
    RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.0).unwrap()
}

#[test]
fn road_network_protected_left_turn_links_dedicated_left_lanes() {
    let network = protected_left_turn_network();
    assert_eq!(network.signalized_junctions.len(), 1);
    let junction = &network.signalized_junctions[0];
    assert!(junction.has_dedicated_left_turn_lanes());

    let left_lane = network
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "1" && lane.key.lane_id == -1)
        .unwrap();
    let through_lane = network
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "1" && lane.key.lane_id == -2)
        .unwrap();
    let ew_lane = network
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "4" && lane.key.lane_id == -1)
        .unwrap();
    assert!(left_lane.left_turn_only);
    assert!(!through_lane.left_turn_only);
    assert!(!ew_lane.left_turn_only);
    assert_eq!(junction.ns_left_entrances, vec![left_lane.index]);
    assert!(junction.ew_left_entrances.is_empty());

    // Default (protected_left_turn == false): backward compatible 2-phase behavior,
    // left-turn lane moves on NorthSouthGreen.
    let config = TrafficFlowConfig {
        target_vehicle_count: 3,
        target_cyclist_count: Some(0),
        ..Default::default()
    };
    let mut two_phase = OpenWorldTraffic::new(network.clone(), config, 7).unwrap();
    assert_eq!(
        two_phase.junction_signals()[0].phasing_scheme,
        PhasingScheme::TwoPhase
    );
    let mut left_moved_in_two_phase = false;
    for _ in 0..300 {
        two_phase.step(0.02).unwrap();
        let snap = &two_phase.junction_signals()[0];
        assert_eq!(snap.phase, NorthSouthGreen);
        if two_phase
            .vehicles()
            .iter()
            .any(|v| network.driving_lanes[v.lane_index].key.road_id == "102")
        {
            left_moved_in_two_phase = true;
            break;
        }
    }
    assert!(left_moved_in_two_phase);

    // Enable ProtectedLeft: left-turn lane must hold during NorthSouthGreen
    // and release only during NorthSouthLeftGreen.
    let mut four_phase = OpenWorldTraffic::new(network.clone(), config, 7).unwrap();
    let jid = four_phase.junction_signals()[0].junction_id;
    four_phase
        .set_junction_signal(
            jid,
            JunctionTiming {
                phasing_scheme: PhasingScheme::ProtectedLeft,
                ns_green_s: 10.0,
                ns_left_green_s: 6.0,
                ew_green_s: 6.0,
                ew_left_green_s: 4.0,
                yellow_s: 2.0,
                all_red_s: 1.0,
                offset_s: 0.0,
                ..Default::default()
            },
            JunctionSignalOverride::Auto,
        )
        .unwrap();

    let mut saw_through_released_on_ns_green = false;
    let mut saw_left_stopped_on_ns_green = false;
    let mut saw_left_released_on_ns_left_green = false;
    for _ in 0..950 {
        four_phase.step(0.02).unwrap();
        let snap = &four_phase.junction_signals()[0];
        if snap.phase == NorthSouthGreen {
            assert_eq!(snap.north_south, SignalColor::Green);
            assert_eq!(snap.north_south_left, SignalColor::Red);
            assert!(
                !four_phase
                    .vehicles()
                    .iter()
                    .any(|v| network.driving_lanes[v.lane_index].key.road_id == "102"),
                "left-turn vehicle entered junction during NorthSouthGreen"
            );
            if four_phase
                .vehicles()
                .iter()
                .any(|v| network.driving_lanes[v.lane_index].key.road_id == "101")
            {
                saw_through_released_on_ns_green = true;
            }
            if snap.ns_left_queue > 0 {
                saw_left_stopped_on_ns_green = true;
            }
        }
        if snap.phase == NorthSouthLeftGreen {
            assert_eq!(snap.north_south, SignalColor::Red);
            assert_eq!(snap.north_south_left, SignalColor::Green);
            if four_phase
                .vehicles()
                .iter()
                .any(|v| network.driving_lanes[v.lane_index].key.road_id == "102")
            {
                saw_left_released_on_ns_left_green = true;
            }
        }
    }
    assert!(saw_through_released_on_ns_green);
    assert!(saw_left_stopped_on_ns_green);
    assert!(saw_left_released_on_ns_left_green);

    // Run all 4 scheduling strategies with protected_left_turn enabled on OpenWorldTraffic.
    for strategy in [
        SignalControlStrategy::FixedTime,
        SignalControlStrategy::Actuated,
        SignalControlStrategy::GreenWave,
        SignalControlStrategy::MaxPressure,
    ] {
        let mut world = OpenWorldTraffic::new(network.clone(), config, 11).unwrap();
        world
            .set_signal_controller(SignalControllerConfig {
                strategy,
                min_green_s: 4.0,
                max_green_s: 8.0,
                yellow_s: 2.0,
                all_red_s: 1.0,
                gap_out_s: 2.0,
                ..Default::default()
            })
            .unwrap();
        let jid = world.junction_signals()[0].junction_id;
        world
            .set_junction_signal(
                jid,
                JunctionTiming {
                    phasing_scheme: PhasingScheme::ProtectedLeft,
                    ns_green_s: 5.0,
                    ns_left_green_s: 4.0,
                    ew_green_s: 5.0,
                    ew_left_green_s: 4.0,
                    yellow_s: 2.0,
                    all_red_s: 1.0,
                    offset_s: 0.0,
                    ..Default::default()
                },
                JunctionSignalOverride::Auto,
            )
            .unwrap();
        let mut saw_left_phase = false;
        for _ in 0..800 {
            world.step(0.02).unwrap();
            let snap = &world.junction_signals()[0];
            if matches!(snap.phase, NorthSouthLeftGreen | EastWestLeftGreen) {
                saw_left_phase = true;
            }
        }
        assert!(
            saw_left_phase,
            "strategy {strategy:?} never entered left-turn green"
        );
    }

    // Shared through+left lane must NOT be marked left_turn_only.
    let shared_xml = r#"<OpenDRIVE>
  <header revMajor="1" revMinor="8"/>
  <road id="1" length="50" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="0" y="-60" hdg="1.5707963267948966" length="50"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="101" name="sig_s" s="48" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="2" length="50" junction="-1">
    <link><predecessor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="0" y="10" hdg="1.5707963267948966" length="50"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="3" length="50" junction="-1">
    <link><predecessor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="-10" y="0" hdg="3.141592653589793" length="50"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="101" length="20" junction="10">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
      <successor elementType="road" elementId="2" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="0" y="-10" hdg="1.5707963267948966" length="20"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="102" length="15.707963267948966" junction="10">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="0" y="-10" hdg="1.5707963267948966" length="15.707963267948966"><arc curvature="0.1"/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <junction id="10" name="J10">
    <connection id="1" incomingRoad="1" connectingRoad="101" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
    <connection id="2" incomingRoad="1" connectingRoad="102" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
  </junction>
</OpenDRIVE>"#;
    let shared_net = RoadNetwork::from_opendrive(&parse_xodr(shared_xml).unwrap(), 2.0).unwrap();
    let shared_entrance = shared_net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "1" && lane.key.lane_id == -1)
        .unwrap();
    assert!(!shared_entrance.left_turn_only);
    assert!(!shared_net.signalized_junctions[0].has_dedicated_left_turn_lanes());
}

#[test]
fn split_approach_cycles_four_arms_and_holds_opposing_traffic() {
    let mut controller = JunctionSignalController::new([(1, 0.0, 0.0)]);
    let timing = JunctionTiming {
        phasing_scheme: PhasingScheme::SplitApproach,
        ns_green_s: 6.0,
        ew_green_s: 5.0,
        yellow_s: 2.0,
        all_red_s: 1.0,
        ..Default::default()
    };
    controller
        .set_junction_signal(1, timing, JunctionSignalOverride::Auto)
        .unwrap();

    let expected = [
        (
            0.0,
            NorthApproachGreen,
            SignalColor::Green,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(6.0),
        ),
        (
            6.0,
            NorthApproachYellow,
            SignalColor::Yellow,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToSouthApproach,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            SouthApproachGreen,
            SignalColor::Red,
            SignalColor::Green,
            SignalColor::Red,
            SignalColor::Red,
            Some(6.0),
        ),
        (
            6.0,
            SouthApproachYellow,
            SignalColor::Red,
            SignalColor::Yellow,
            SignalColor::Red,
            SignalColor::Red,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToEastApproach,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            EastApproachGreen,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Green,
            SignalColor::Red,
            Some(5.0),
        ),
        (
            5.0,
            EastApproachYellow,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Yellow,
            SignalColor::Red,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToWestApproach,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            WestApproachGreen,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Green,
            Some(5.0),
        ),
        (
            5.0,
            WestApproachYellow,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Yellow,
            Some(2.0),
        ),
        (
            2.0,
            AllRedToNorthApproach,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(1.0),
        ),
        (
            1.0,
            NorthApproachGreen,
            SignalColor::Green,
            SignalColor::Red,
            SignalColor::Red,
            SignalColor::Red,
            Some(6.0),
        ),
    ];

    let demand = BTreeMap::new();
    for (dt, phase, n, s, e, w, rem) in expected {
        if dt > 0.0 {
            controller.advance(dt, &demand).unwrap();
        }
        let snap = &controller.snapshots()[0];
        assert_eq!(snap.phasing_scheme, PhasingScheme::SplitApproach);
        assert_eq!(snap.phase, phase);
        assert_eq!(snap.north_approach, n);
        assert_eq!(snap.south_approach, s);
        assert_eq!(snap.east_approach, e);
        assert_eq!(snap.west_approach, w);
        assert_eq!(snap.north_south, SignalColor::Red);
        assert_eq!(snap.east_west, SignalColor::Red);
        assert_eq!(snap.remaining_s, rem);
    }

    // Hold overrides for single-approach phases.
    for (mode, held) in [
        (
            JunctionSignalOverride::HoldWestApproachGreen,
            WestApproachGreen,
        ),
        (
            JunctionSignalOverride::HoldSouthApproachGreen,
            SouthApproachGreen,
        ),
        (
            JunctionSignalOverride::HoldEastApproachGreen,
            EastApproachGreen,
        ),
        (
            JunctionSignalOverride::HoldNorthApproachGreen,
            NorthApproachGreen,
        ),
    ] {
        controller.set_junction_signal(1, timing, mode).unwrap();
        controller.advance(50.0, &demand).unwrap();
        let snap = &controller.snapshots()[0];
        assert_eq!(snap.phase, held);
        assert_eq!(snap.remaining_s, None);
    }

    // OpenWorldTraffic: in SplitApproach, South approach (road 1) holds during NorthApproachGreen
    // and releases both through and left-turn lanes together during SouthApproachGreen.
    let network = protected_left_turn_network();
    let south_left = network
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "1" && lane.key.lane_id == -1)
        .unwrap();
    let south_through = network
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "1" && lane.key.lane_id == -2)
        .unwrap();
    let east_approach = network
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "4" && lane.key.lane_id == -1)
        .unwrap();
    assert_eq!(
        south_left.approach_direction,
        Some(ApproachDirection::South)
    );
    assert_eq!(
        south_through.approach_direction,
        Some(ApproachDirection::South)
    );
    assert_eq!(
        east_approach.approach_direction,
        Some(ApproachDirection::East)
    );

    let config = TrafficFlowConfig {
        target_vehicle_count: 3,
        target_cyclist_count: Some(0),
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network.clone(), config, 7).unwrap();
    let jid = world.junction_signals()[0].junction_id;
    world
        .set_junction_signal(
            jid,
            JunctionTiming {
                phasing_scheme: PhasingScheme::SplitApproach,
                ns_green_s: 6.0,
                ew_green_s: 6.0,
                yellow_s: 2.0,
                all_red_s: 1.0,
                ..Default::default()
            },
            JunctionSignalOverride::Auto,
        )
        .unwrap();

    let mut saw_south_held_on_north = false;
    let mut saw_both_south_lanes_released = false;
    for _ in 0..900 {
        world.step(0.02).unwrap();
        let snap = &world.junction_signals()[0];
        if snap.phase == NorthApproachGreen {
            assert_eq!(snap.north_approach, SignalColor::Green);
            assert_eq!(snap.south_approach, SignalColor::Red);
            if world.vehicles().iter().all(|v| {
                !matches!(
                    network.driving_lanes[v.lane_index].key.road_id.as_str(),
                    "101" | "102"
                )
            }) {
                saw_south_held_on_north = true;
            }
        }
        if snap.phase == SouthApproachGreen {
            assert_eq!(snap.north_approach, SignalColor::Red);
            assert_eq!(snap.south_approach, SignalColor::Green);
            let has_through = world
                .vehicles()
                .iter()
                .any(|v| network.driving_lanes[v.lane_index].key.road_id == "101");
            let has_left = world
                .vehicles()
                .iter()
                .any(|v| network.driving_lanes[v.lane_index].key.road_id == "102");
            if has_through && has_left {
                saw_both_south_lanes_released = true;
            }
        }
    }
    assert!(saw_south_held_on_north);
    assert!(saw_both_south_lanes_released);
}

#[test]
fn right_turn_on_red_yields_then_turns_when_enabled_and_stops_when_disabled() {
    // South approach (road 1, y: -70 -> -10, +Y) has dedicated right-turn lane (-1) -> East exit (road 3, x: 10 -> 70, +X).
    // West approach (road 4, x: -70 -> -10, +X) connects straight to East exit (road 3).
    let xml = r#"<OpenDRIVE>
  <header revMajor="1" revMinor="8"/>
  <road id="1" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="0" y="-70" hdg="1.5707963267948966" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="101" name="sig_s" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="3" length="60" junction="-1">
    <link><predecessor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="10" y="0" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="4" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="-70" y="0" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="102" name="sig_w" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="102" length="15.707963267948966" junction="10">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="0" y="-10" hdg="1.5707963267948966" length="15.707963267948966"><arc curvature="-0.1"/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="103" length="20" junction="10">
    <link>
      <predecessor elementType="road" elementId="4" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="-10" y="0" hdg="0" length="20"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <junction id="10" name="J10">
    <connection id="1" incomingRoad="1" connectingRoad="102" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
    <connection id="2" incomingRoad="4" connectingRoad="103" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
  </junction>
</OpenDRIVE>"#;
    let mut net = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.0).unwrap();
    let right_lane = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "1" && lane.key.lane_id == -1)
        .unwrap()
        .index;
    assert!(net.driving_lanes[right_lane].right_turn_only);
    assert!(!net.driving_lanes[right_lane].left_turn_only);

    // Restrict spawning strictly to road 1 (right-turn lane) so cross-road is clear.
    net.entry_lanes = vec![right_lane];
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(0),
        ..Default::default()
    };

    // Case 1: right_turn_on_red == true -> slows near stop line, then enters right turn on Red.
    let mut allowed = OpenWorldTraffic::new(net.clone(), config, 5).unwrap();
    let jid = allowed.junction_signals()[0].junction_id;
    allowed
        .set_junction_signal(
            jid,
            JunctionTiming {
                right_turn_on_red: true,
                ..Default::default()
            },
            JunctionSignalOverride::HoldEastWestGreen,
        )
        .unwrap();
    let mut entered_turn_on_red = false;
    let mut saw_slowdown = false;
    for _ in 0..900 {
        allowed.step(0.02).unwrap();
        let snap = &allowed.junction_signals()[0];
        if snap.phase == EastWestGreen {
            let car = &allowed.vehicles()[0];
            if car.lane_index == right_lane && car.s_along_lane > 45.0 && car.speed <= 2.5 {
                saw_slowdown = true;
            }
            if net.driving_lanes[car.lane_index].key.road_id == "102" {
                entered_turn_on_red = true;
                break;
            }
        }
    }
    assert!(saw_slowdown);
    assert!(entered_turn_on_red);

    // Case 2: right_turn_on_red == false -> strictly stopped at Red.
    let mut forbidden = OpenWorldTraffic::new(net.clone(), config, 5).unwrap();
    forbidden
        .set_junction_signal(
            jid,
            JunctionTiming {
                right_turn_on_red: false,
                ..Default::default()
            },
            JunctionSignalOverride::HoldEastWestGreen,
        )
        .unwrap();
    for _ in 0..900 {
        forbidden.step(0.02).unwrap();
        let snap = &forbidden.junction_signals()[0];
        if snap.phase == EastWestGreen {
            let car = &forbidden.vehicles()[0];
            assert_eq!(car.lane_index, right_lane);
        }
    }
    assert!(forbidden.vehicles()[0].speed < 0.1);

    // Case 3: right_turn_on_red == true with active cross-road traffic -> yields safely without overlap.
    let west_lane = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "4" && lane.key.lane_id == -1)
        .unwrap()
        .index;
    net.entry_lanes = vec![right_lane, west_lane];
    let mixed_config = TrafficFlowConfig {
        target_vehicle_count: 6,
        target_cyclist_count: Some(0),
        ..Default::default()
    };
    let mut yielding = OpenWorldTraffic::new(net.clone(), mixed_config, 9).unwrap();
    yielding
        .set_junction_signal(
            jid,
            JunctionTiming {
                right_turn_on_red: true,
                ns_green_s: 5.0,
                ew_green_s: 8.0,
                yellow_s: 2.0,
                all_red_s: 1.0,
                ..Default::default()
            },
            JunctionSignalOverride::Auto,
        )
        .unwrap();
    let footprint = Footprint::Rectangle {
        length: mixed_config.vehicle_length,
        width: mixed_config.vehicle_width,
    };
    for _ in 0..1_200 {
        yielding.step(0.02).unwrap();
        let cars = yielding.vehicles();
        for (idx, a) in cars.iter().enumerate() {
            for b in &cars[idx + 1..] {
                assert!(!footprints_overlap(footprint, a.pose, footprint, b.pose));
            }
        }
    }
}

#[test]
fn split_approach_supports_all_four_scheduling_strategies() {
    let observations = BTreeMap::from([(
        2,
        JunctionDemand {
            approach_queued: [1, 5, 2, 0],
            approach_approaching: [false, true, true, false],
            approach_downstream: [0.0, 0.0, 1.0, 0.0],
            ..Default::default()
        },
    )]);
    let timing = JunctionTiming {
        phasing_scheme: PhasingScheme::SplitApproach,
        ns_green_s: 6.0,
        ew_green_s: 5.0,
        yellow_s: 2.0,
        all_red_s: 1.0,
        ..Default::default()
    };
    for strategy in [
        SignalControlStrategy::FixedTime,
        SignalControlStrategy::Actuated,
        SignalControlStrategy::GreenWave,
        SignalControlStrategy::MaxPressure,
    ] {
        let mut controller = JunctionSignalController::new([(1, 0.0, 0.0), (2, 40.0, 0.0)]);
        for id in [1, 2] {
            controller
                .set_junction_signal(id, timing, JunctionSignalOverride::Auto)
                .unwrap();
        }
        controller
            .set_signal_controller(SignalControllerConfig {
                strategy,
                min_green_s: 4.0,
                max_green_s: 10.0,
                yellow_s: 2.0,
                all_red_s: 1.0,
                gap_out_s: 2.0,
                progression_axis: ProgressionAxis::X,
                progression_speed_mps: 10.0,
                ..Default::default()
            })
            .unwrap();
        let mut replay = controller.clone();
        let mut seen = [false; 4];
        for _ in 0..60 {
            controller.advance(1.0, &observations).unwrap();
            replay.advance(1.0, &observations).unwrap();
            assert_eq!(controller.snapshots(), replay.snapshots());
            match controller.snapshots()[1].phase {
                NorthApproachGreen => seen[0] = true,
                SouthApproachGreen => seen[1] = true,
                EastApproachGreen => seen[2] = true,
                WestApproachGreen => seen[3] = true,
                _ => {}
            }
        }
        assert!(
            seen.iter().all(|&s| s),
            "strategy {strategy:?} missed an approach: {seen:?}"
        );
        controller.advance(500.0, &observations).unwrap();
        replay.advance(500.0, &observations).unwrap();
        assert_eq!(controller.snapshots(), replay.snapshots());
    }
}

fn rtor_gentle_curve_xodr(junction_count: usize) -> String {
    let mut roads = String::new();
    let mut junctions = String::new();
    for idx in 0..junction_count {
        let base = (idx + 1) * 100;
        let y0 = idx as f64 * 200.0;
        let jid = idx + 10;
        roads.push_str(&format!(
            r#"
  <road id="{r_south}" length="60" junction="-1">
    <link><successor elementType="junction" elementId="{jid}"/></link>
    <planView><geometry s="0" x="0" y="{y_south}" hdg="1.5707963267948966" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="{sig_s}" name="sig_s_{jid}" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="{r_east}" length="60" junction="-1">
    <link><predecessor elementType="junction" elementId="{jid}"/></link>
    <planView><geometry s="0" x="25" y="{y0}" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="{r_west}" length="60" junction="-1">
    <link><successor elementType="junction" elementId="{jid}"/></link>
    <planView><geometry s="0" x="-85" y="{y0}" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="{sig_w}" name="sig_w_{jid}" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="{r_turn}" length="39.269908169872416" junction="{jid}">
    <link>
      <predecessor elementType="road" elementId="{r_south}" contactPoint="end"/>
      <successor elementType="road" elementId="{r_east}" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="0" y="{y_turn}" hdg="1.5707963267948966" length="39.269908169872416"><arc curvature="-0.04"/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="{r_straight}" length="50" junction="{jid}">
    <link>
      <predecessor elementType="road" elementId="{r_west}" contactPoint="end"/>
      <successor elementType="road" elementId="{r_east}" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="-25" y="{y0}" hdg="0" length="50"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>"#,
            r_south = base + 1,
            r_turn = base + 2,
            r_east = base + 3,
            r_west = base + 4,
            r_straight = base + 5,
            sig_s = base + 11,
            sig_w = base + 12,
            y_south = y0 - 85.0,
            y_turn = y0 - 25.0,
        ));
        junctions.push_str(&format!(
            r#"
  <junction id="{jid}" name="J{jid}">
    <connection id="1" incomingRoad="{r_south}" connectingRoad="{r_turn}" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
    <connection id="2" incomingRoad="{r_west}" connectingRoad="{r_straight}" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
  </junction>"#,
            r_south = base + 1,
            r_turn = base + 2,
            r_west = base + 4,
            r_straight = base + 5,
        ));
    }
    format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{roads}{junctions}</OpenDRIVE>"#)
}

#[test]
fn rtor_config_validation_and_defaults() {
    let defaults = SignalControllerConfig::default();
    assert_eq!(defaults.rtor_speed_mps, 4.5);
    assert_eq!(defaults.rtor_stop_speed_mps, 2.0);
    assert_eq!(defaults.rtor_min_ped_gap_m, 12.0);
    assert!(defaults.validate().is_ok());

    for valid in [
        SignalControllerConfig {
            rtor_speed_mps: 1.5,
            rtor_stop_speed_mps: 0.3,
            rtor_min_ped_gap_m: 4.0,
            ..defaults
        },
        SignalControllerConfig {
            rtor_speed_mps: 10.0,
            rtor_stop_speed_mps: 5.0,
            rtor_min_ped_gap_m: 25.0,
            ..defaults
        },
    ] {
        assert!(valid.validate().is_ok());
    }

    for invalid in [
        SignalControllerConfig {
            rtor_speed_mps: 1.49,
            ..defaults
        },
        SignalControllerConfig {
            rtor_speed_mps: 10.01,
            ..defaults
        },
        SignalControllerConfig {
            rtor_speed_mps: f64::NAN,
            ..defaults
        },
        SignalControllerConfig {
            rtor_stop_speed_mps: 0.29,
            ..defaults
        },
        SignalControllerConfig {
            rtor_stop_speed_mps: 5.01,
            ..defaults
        },
        SignalControllerConfig {
            rtor_stop_speed_mps: f64::INFINITY,
            ..defaults
        },
        SignalControllerConfig {
            rtor_min_ped_gap_m: 3.99,
            ..defaults
        },
        SignalControllerConfig {
            rtor_min_ped_gap_m: 25.01,
            ..defaults
        },
        SignalControllerConfig {
            rtor_min_ped_gap_m: f64::NAN,
            ..defaults
        },
    ] {
        assert!(invalid.validate().is_err(), "expected invalid: {invalid:?}");
    }
}

#[test]
fn rtor_speed_and_stop_parameters_govern_right_turn_on_red() {
    let xml = rtor_gentle_curve_xodr(1);
    let mut net = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.0).unwrap();
    let right_lane = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "101" && lane.key.lane_id == -1)
        .unwrap()
        .index;
    net.entry_lanes = vec![right_lane];

    let flow_cfg = TrafficFlowConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(0),
        heterogeneity: 0.0,
        ..Default::default()
    };

    let run_case = |rtor_speed_mps: f64, rtor_stop_speed_mps: f64| {
        let mut world = OpenWorldTraffic::new(net.clone(), flow_cfg, 5).unwrap();
        world
            .set_signal_controller(SignalControllerConfig {
                rtor_speed_mps,
                rtor_stop_speed_mps,
                ..Default::default()
            })
            .unwrap();
        let jid = world.junction_signals()[0].junction_id;
        world
            .set_junction_signal(
                jid,
                JunctionTiming {
                    right_turn_on_red: true,
                    ..Default::default()
                },
                JunctionSignalOverride::HoldEastWestGreen,
            )
            .unwrap();
        let mut min_stop_zone_speed = f64::INFINITY;
        let mut max_turn_speed = 0.0_f64;
        let mut exited_turn_tick = None;
        for tick in 1..=1800 {
            world.step(0.02).unwrap();
            let car = &world.vehicles()[0];
            let road_id = net.driving_lanes[car.lane_index].key.road_id.as_str();
            if road_id == "101" && car.s_along_lane >= 57.0 {
                min_stop_zone_speed = min_stop_zone_speed.min(car.speed);
            } else if road_id == "102" {
                max_turn_speed = max_turn_speed.max(car.speed);
            } else if road_id == "103" && exited_turn_tick.is_none() {
                exited_turn_tick = Some(tick);
                break;
            }
        }
        (
            min_stop_zone_speed,
            max_turn_speed,
            exited_turn_tick.expect("vehicle should complete RTOR"),
        )
    };

    let (_, slow_turn_speed, slow_exit_tick) = run_case(2.0, 2.0);
    let (_, fast_turn_speed, fast_exit_tick) = run_case(6.5, 2.0);
    assert!(
        slow_turn_speed <= 2.05,
        "expected slow RTOR speed capped near 2.0 m/s, got {slow_turn_speed}"
    );
    assert!(
        fast_turn_speed > 5.5 && fast_turn_speed <= 6.55,
        "expected fast RTOR speed in (5.5, 6.55], got {fast_turn_speed}"
    );
    assert!(
        fast_exit_tick < slow_exit_tick,
        "expected higher rtor_speed_mps to clear turn earlier ({fast_exit_tick} vs {slow_exit_tick})"
    );

    let (strict_stop_min, _, strict_exit_tick) = run_case(4.5, 0.4);
    let (loose_stop_min, _, loose_exit_tick) = run_case(4.5, 4.0);
    assert!(
        strict_stop_min <= 0.45,
        "expected strict stop threshold <= 0.4 m/s near stop line, got {strict_stop_min}"
    );
    assert!(
        loose_stop_min > 1.0,
        "expected loose stop threshold to avoid deep stop, got {loose_stop_min}"
    );
    assert!(loose_exit_tick < strict_exit_tick);
}

#[test]
fn rtor_behavior_scales_with_driver_profile() {
    use DriverStyle::{Aggressive, Cautious, SlowReaction, Standard};

    let xml = rtor_gentle_curve_xodr(16);
    let mut net = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.0).unwrap();
    let entry_lanes: Vec<usize> = (0..16)
        .map(|idx| {
            let road_id = ((idx + 1) * 100 + 1).to_string();
            net.driving_lanes
                .iter()
                .find(|lane| lane.key.road_id == road_id && lane.key.lane_id == -1)
                .unwrap()
                .index
        })
        .collect();
    net.entry_lanes = entry_lanes;

    let mut world = OpenWorldTraffic::new(
        net.clone(),
        TrafficFlowConfig {
            target_vehicle_count: 16,
            target_cyclist_count: Some(0),
            heterogeneity: 1.0,
            ..Default::default()
        },
        7,
    )
    .unwrap();
    assert_eq!(world.vehicles().len(), 16);

    let jids: Vec<u64> = world
        .junction_signals()
        .iter()
        .map(|s| s.junction_id)
        .collect();
    for jid in jids {
        world
            .set_junction_signal(
                jid,
                JunctionTiming {
                    right_turn_on_red: true,
                    ..Default::default()
                },
                JunctionSignalOverride::HoldEastWestGreen,
            )
            .unwrap();
    }

    let mut min_stop_speeds = BTreeMap::new();
    let mut max_turn_speeds = BTreeMap::new();
    let mut entered_ticks = BTreeMap::new();
    let initial_drivers: BTreeMap<u64, DriverStyle> = world
        .vehicles()
        .iter()
        .map(|car| (car.id, car.driver_profile.style))
        .collect();

    for tick in 1..=900 {
        world.step(0.02).unwrap();
        for car in world.vehicles() {
            let Some(&style) = initial_drivers.get(&car.id) else {
                continue;
            };
            let _ = style;
            let road_num: usize = net.driving_lanes[car.lane_index]
                .key
                .road_id
                .parse()
                .unwrap();
            let suffix = road_num % 100;
            if suffix == 1 && car.s_along_lane >= 57.0 && !entered_ticks.contains_key(&car.id) {
                let entry = min_stop_speeds.entry(car.id).or_insert(f64::INFINITY);
                *entry = (*entry).min(car.speed);
            } else if suffix == 2 {
                entered_ticks.entry(car.id).or_insert(tick);
                let entry = max_turn_speeds.entry(car.id).or_insert(0.0_f64);
                *entry = (*entry).max(car.speed);
            }
        }
    }

    let metrics_for = |target: DriverStyle| {
        let mut count = 0usize;
        let mut min_stop_sum = 0.0;
        let mut max_turn_sum = 0.0;
        let mut tick_sum = 0.0;
        for (&id, &style) in &initial_drivers {
            if style == target {
                let entered = *entered_ticks
                    .get(&id)
                    .unwrap_or_else(|| panic!("vehicle {id} ({target:?}) never entered RTOR"));
                count += 1;
                min_stop_sum += *min_stop_speeds.get(&id).unwrap_or(&0.0);
                max_turn_sum += *max_turn_speeds.get(&id).unwrap_or(&0.0);
                tick_sum += entered as f64;
            }
        }
        assert!(count > 0, "expected at least one {target:?} driver");
        (
            min_stop_sum / count as f64,
            max_turn_sum / count as f64,
            tick_sum / count as f64,
        )
    };

    let (cautious_stop, cautious_turn, cautious_tick) = metrics_for(Cautious);
    let (slow_stop, slow_turn, _) = metrics_for(SlowReaction);
    let (standard_stop, standard_turn, _) = metrics_for(Standard);
    let (aggressive_stop, aggressive_turn, aggressive_tick) = metrics_for(Aggressive);

    assert!(
        cautious_turn <= 3.92,
        "cautious RTOR speed should stay below ~3.87 m/s, got {cautious_turn}"
    );
    assert!(
        aggressive_turn > 4.7,
        "aggressive RTOR speed should exceed 4.5 m/s default, got {aggressive_turn}"
    );
    assert!(
        cautious_turn < slow_turn && slow_turn < standard_turn && standard_turn < aggressive_turn,
        "expected turn speed ordering Cautious < SlowReaction < Standard < Aggressive, got {cautious_turn}, {slow_turn}, {standard_turn}, {aggressive_turn}"
    );
    assert!(
        aggressive_tick < cautious_tick,
        "expected Aggressive to enter RTOR earlier than Cautious ({aggressive_tick} vs {cautious_tick})"
    );
    let _ = (cautious_stop, slow_stop, standard_stop, aggressive_stop);

    // With rtor_stop_speed_mps = 3.2, Aggressive clears the stop line without a full stop
    // (3.2 * 1.14 / sqrt(0.72) ~= 4.30 m/s), while Cautious must slow below ~2.37 m/s.
    let mut stop_world = OpenWorldTraffic::new(
        net.clone(),
        TrafficFlowConfig {
            target_vehicle_count: 16,
            target_cyclist_count: Some(0),
            heterogeneity: 1.0,
            ..Default::default()
        },
        7,
    )
    .unwrap();
    stop_world
        .set_signal_controller(SignalControllerConfig {
            rtor_stop_speed_mps: 3.2,
            ..Default::default()
        })
        .unwrap();
    for snap in stop_world.junction_signals() {
        stop_world
            .set_junction_signal(
                snap.junction_id,
                JunctionTiming {
                    right_turn_on_red: true,
                    ..Default::default()
                },
                JunctionSignalOverride::HoldEastWestGreen,
            )
            .unwrap();
    }
    let mut stop_mins = BTreeMap::new();
    let mut stop_entered = BTreeMap::new();
    for tick in 1..=900 {
        stop_world.step(0.02).unwrap();
        for car in stop_world.vehicles() {
            if !initial_drivers.contains_key(&car.id) {
                continue;
            }
            let suffix = net.driving_lanes[car.lane_index]
                .key
                .road_id
                .parse::<usize>()
                .unwrap()
                % 100;
            if suffix == 1 && car.s_along_lane >= 57.0 && !stop_entered.contains_key(&car.id) {
                let entry = stop_mins.entry(car.id).or_insert(f64::INFINITY);
                *entry = (*entry).min(car.speed);
            } else if suffix == 2 {
                stop_entered.entry(car.id).or_insert(tick);
            }
        }
    }
    let avg_stop_min = |target: DriverStyle| {
        let vals: Vec<f64> = initial_drivers
            .iter()
            .filter(|&(_, &style)| style == target)
            .map(|(id, _)| *stop_mins.get(id).unwrap())
            .collect();
        vals.iter().sum::<f64>() / vals.len() as f64
    };
    let cautious_stop_min = avg_stop_min(Cautious);
    let aggressive_stop_min = avg_stop_min(Aggressive);
    assert!(
        cautious_stop_min < aggressive_stop_min,
        "expected Cautious to decelerate more thoroughly at stop line ({cautious_stop_min} vs {aggressive_stop_min})"
    );
    assert!(
        aggressive_stop_min > 1.0,
        "expected Aggressive not to come to a near-halt with loose stop threshold, got {aggressive_stop_min}"
    );
}

#[test]
fn rtor_pedestrian_gap_config_governs_yielding() {
    // South approach (road 1, y: -70 -> -10) stops at y = -11.5.
    // Unsignalized North leg (road 2, y: 6 -> 36) has a crosswalk at s = 2 (y = 8),
    // giving ~15.1 m clearance from the stop line (> 10.0 m, <= 20.0 m).
    // A single-file crossing keeps a second walker on the crossing during the turn.
    let xml = r#"<OpenDRIVE>
  <header revMajor="1" revMinor="8"/>
  <road id="1" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="0" y="-70" hdg="1.5707963267948966" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="101" name="sig_s" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="2" length="30" junction="-1">
    <planView><geometry s="0" x="0" y="6" hdg="1.5707963267948966" length="30"><line/></geometry></planView>
    <lanes><laneSection s="0">
      <left><lane id="1" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane></left>
      <right>
        <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane>
      </right>
    </laneSection></lanes>
    <objects><object id="1" type="crosswalk" s="2" t="-1.75" zOffset="0" hdg="1.5707963267948966" length="5.0" width="1.3" height="0"/></objects>
  </road>
  <road id="3" length="60" junction="-1">
    <link><predecessor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="10" y="0" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="4" length="60" junction="-1">
    <link><successor elementType="junction" elementId="10"/></link>
    <planView><geometry s="0" x="-70" y="0" hdg="0" length="60"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <signals>
      <signal id="102" name="sig_w" s="58" t="0" zOffset="0" dynamic="yes" orientation="+" type="1000001" hOffset="0"/>
    </signals>
  </road>
  <road id="102" length="15.707963267948966" junction="10">
    <link>
      <predecessor elementType="road" elementId="1" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="0" y="-10" hdg="1.5707963267948966" length="15.707963267948966"><arc curvature="-0.1"/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <road id="103" length="20" junction="10">
    <link>
      <predecessor elementType="road" elementId="4" contactPoint="end"/>
      <successor elementType="road" elementId="3" contactPoint="start"/>
    </link>
    <planView><geometry s="0" x="-10" y="0" hdg="0" length="20"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
  </road>
  <junction id="10" name="J10">
    <connection id="1" incomingRoad="1" connectingRoad="102" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
    <connection id="2" incomingRoad="4" connectingRoad="103" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
  </junction>
</OpenDRIVE>"#;

    let mut net = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.0).unwrap();
    let right_lane = net
        .driving_lanes
        .iter()
        .find(|lane| lane.key.road_id == "1" && lane.key.lane_id == -1)
        .unwrap()
        .index;
    net.entry_lanes = vec![right_lane];

    let run_with_ped_gap = |rtor_min_ped_gap_m: f64| {
        let mut world = OpenWorldTraffic::new(
            net.clone(),
            TrafficFlowConfig {
                target_vehicle_count: 1,
                target_cyclist_count: Some(0),
                heterogeneity: 0.0,
                ..Default::default()
            },
            5,
        )
        .unwrap();
        assert!(!world.pedestrians().is_empty());
        world
            .set_signal_controller(SignalControllerConfig {
                rtor_min_ped_gap_m,
                ..Default::default()
            })
            .unwrap();
        let jid = world.junction_signals()[0].junction_id;
        world
            .set_junction_signal(
                jid,
                JunctionTiming {
                    right_turn_on_red: true,
                    ..Default::default()
                },
                JunctionSignalOverride::HoldEastWestGreen,
            )
            .unwrap();
        let mut entered_while_crossing = false;
        let mut entered_tick = None;
        for tick in 1..=900 {
            world.step(0.02).unwrap();
            let car = &world.vehicles()[0];
            if net.driving_lanes[car.lane_index].key.road_id == "102" {
                entered_tick = Some(tick);
                entered_while_crossing = world.pedestrians().iter().any(|ped| {
                    matches!(
                        ped.behavior,
                        movara_core::PedestrianBehaviorState::Crossing { .. }
                    )
                });
                break;
            }
        }
        (
            entered_tick.expect("should enter RTOR"),
            entered_while_crossing,
        )
    };

    let (loose_tick, loose_during_crossing) = run_with_ped_gap(10.0);
    let (strict_tick, strict_during_crossing) = run_with_ped_gap(20.0);
    assert!(
        loose_during_crossing,
        "10m gap should allow RTOR while far pedestrian crosses"
    );
    assert!(
        !strict_during_crossing,
        "20m gap should yield until pedestrian finishes crossing"
    );
    assert!(loose_tick < strict_tick);
}
