use movara_core::{
    OpenWorldTraffic, SignalColor, SignalGroup, TrafficFlowConfig, TrafficModelPreset,
};
use movara_scene::compile_road_project;

const DISTRICT: &str = include_str!("../../../assets/examples/district.movara.json");

#[test]
fn marked_right_turn_can_depart_after_yielding_on_red() {
    use movara_core::{JunctionSignalOverride, JunctionTiming};
    let mut project: serde_json::Value = serde_json::from_str(DISTRICT).unwrap();
    project["roads"][0]["turns"] = serde_json::json!([{"cross":3,"lane":-1,"allowed":["right"]}]);
    let mut network = compile_road_project(&project.to_string()).unwrap();
    let lane = network
        .driving_lanes
        .iter()
        .find(|l| l.right_turn_only)
        .unwrap();
    let id = lane.signal_junction_id.unwrap();
    let approach = lane.index;
    let length = lane.length;
    network.entry_lanes = vec![approach];
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(0),
        target_pedestrian_count: Some(0),
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network, config, 2026).unwrap();
    for allow in [false, true] {
        world
            .set_junction_signal(
                id,
                JunctionTiming {
                    right_turn_on_red: allow,
                    ..Default::default()
                },
                JunctionSignalOverride::HoldNorthSouthGreen,
            )
            .unwrap();
        for _ in 0..500 {
            world.step(0.05).unwrap();
            let car = &world.vehicles()[0];
            if allow && car.lane_index != approach {
                return;
            }
            assert_eq!(car.lane_index, approach);
        }
        let car = &world.vehicles()[0];
        let gap = length - 1.2 - car.s_along_lane - config.vehicle_length * 0.5;
        assert!(!allow, "failed to turn, gap {gap}");
        assert!(car.speed < 0.1 && (0.49..4.0).contains(&gap));
    }
}

#[test]
fn district_stops_during_signal_cycles() {
    let network = compile_road_project(DISTRICT).unwrap();
    // Match movara-gdext build_trial and its 50 Hz simulation clock.
    let config = TrafficFlowConfig {
        target_vehicle_count: network.entry_lanes.len(),
        target_cyclist_count: Some(0),
        ..Default::default()
    };
    let mut world = OpenWorldTraffic::new(network, config, 2026).unwrap();
    let mut queued = std::collections::BTreeSet::new();
    for _ in 0..3000 {
        world.step(0.02).unwrap();
        let signals = world.junction_signals();
        for car in world.vehicles().iter().filter(|car| car.speed < 0.1) {
            let lane = &world.network().driving_lanes[car.lane_index];
            let Some(id) = lane.signal_junction_id else {
                continue;
            };
            let signal = signals.iter().find(|s| s.junction_id == id).unwrap();
            let color = match lane.signal_group.unwrap() {
                SignalGroup::NorthSouth => signal.north_south,
                SignalGroup::EastWest => signal.east_west,
            };
            let gap = lane.length - 1.2 - car.s_along_lane - config.vehicle_length * 0.5;
            if color == SignalColor::Red && gap < 4.0 {
                assert!(gap >= 0.0, "car {} crossed by {} m", car.id, -gap);
                queued.insert(car.id);
            }
        }
    }
    assert!(queued.len() >= 4, "{queued:?}");
}

#[test]
fn tee_stop_sign_uses_the_painted_edge_and_releases_after_dwell() {
    let mut network = compile_road_project(include_str!(
        "../../../assets/examples/junction.movara.json"
    ))
    .unwrap();
    let approach = network
        .signals
        .iter()
        .find(|s| s.sign == Some(movara_core::TrafficSign::Stop))
        .unwrap()
        .lane_indices[0];
    network.entry_lanes = vec![approach];
    let config = TrafficFlowConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(0),
        target_pedestrian_count: Some(0),
        ..Default::default()
    };
    for width in [0.4, 1.2, 0.0] {
        if width == 0.0 {
            network.pavement_marks.clear();
        } else {
            network.pavement_marks[0].width = width;
        }
        let mut world = OpenWorldTraffic::new(network.clone(), config, 2026).unwrap();
        let mut held_ticks = 0;
        for _ in 0..1000 {
            world.step(0.02).unwrap();
            let car = &world.vehicles()[0];
            if car.lane_index != approach {
                break;
            }
            if car.speed == 0.0 {
                let gap = network.driving_lanes[approach].length
                    - 1.0
                    - width * 0.5
                    - car.s_along_lane
                    - config.vehicle_length * 0.5;
                let minimum = if width == 0.0 { 0.0 } else { 0.5 };
                assert!(
                    (minimum - 1e-6..=minimum + 0.6).contains(&gap),
                    "stripe {width}, gap {gap}"
                );
                held_ticks += 1;
            }
        }
        assert!(held_ticks >= 50);
        assert_ne!(world.vehicles()[0].lane_index, approach);
    }
}

#[test]
fn district_red_lights_keep_front_bumpers_behind_paint() {
    let network = compile_road_project(DISTRICT).unwrap();
    for (model, length) in [
        (TrafficModelPreset::IdmStandard, 4.4),
        (TrafficModelPreset::Krauss, 5.4),
        (TrafficModelPreset::Gipps, 4.4),
        (TrafficModelPreset::CarlaTm, 4.4),
        (TrafficModelPreset::MovaraNative, 4.4),
    ] {
        let config = TrafficFlowConfig {
            traffic_model: model,
            vehicle_length: length,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        };
        let mut world = OpenWorldTraffic::new(network.clone(), config, 2026).unwrap();
        for group in [SignalGroup::NorthSouth, SignalGroup::EastWest] {
            world.set_signal_override(group, Some(SignalColor::Red));
        }
        for _ in 0..400 {
            world.step(0.05).unwrap();
        }
        let mut stopped = [false; 2];
        for car in world.vehicles() {
            let lane = &network.driving_lanes[car.lane_index];
            if lane.signal_group.is_none() {
                continue;
            }
            // District stripes are 0.4 m wide and centered 1 m before the exit.
            let gap = lane.length - 1.2 - car.s_along_lane - length * 0.5;
            assert!(gap >= 0.0, "{model:?} car {} crossed by {} m", car.id, -gap);
            if gap < 4.0 && car.speed < 0.1 {
                stopped[usize::from(lane.road_s_direction > 0.)] = true;
            }
        }
        assert_eq!(stopped, [true, true], "{model:?}");
    }
}
