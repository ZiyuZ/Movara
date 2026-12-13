use movara_core::{OpenWorldTraffic, RoadNetwork, TrafficFlowConfig};
use movara_scene::{compile_network, load_network};
use serde_json::{Value, json};
use std::fs;

fn district() -> (Value, Value) {
    let project = include_str!("../../../assets/examples/district.movara.json");
    let scene = include_str!("../../../assets/examples/district.scene.json");
    (
        serde_json::from_str(project).unwrap(),
        serde_json::from_str(scene).unwrap(),
    )
}

fn compile(stem: &str, project: &Value, scene: &Value) -> (String, RoadNetwork) {
    let dir = std::env::temp_dir().join(format!(
        "movara-authoring-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&dir).unwrap();
    let source = dir.join(format!("{stem}.movara.json"));
    fs::write(&source, project.to_string()).unwrap();
    fs::write(dir.join(format!("{stem}.scene.json")), scene.to_string()).unwrap();
    let key = compile_network(&source, &dir).unwrap();
    let network = load_network(&source).unwrap();
    fs::remove_dir_all(dir).unwrap();
    (key, network)
}

#[test]
fn district_rename_and_visual_edits_preserve_network_and_traffic() {
    let (mut project, mut scene) = district();
    let (original_key, original) = compile("district", &project, &scene);

    project["models"] = json!([{
        "id": 1, "asset": "a".repeat(64), "position": [12, 18, 0],
        "yaw": 90, "scale": 1.5, "tint": "ffdead"
    }]);
    let tree = &mut scene["trees"][0]["position"];
    tree[0] = json!(tree[0].as_f64().unwrap() + 1.0);
    for point in scene["buildings"][0]["footprint"].as_array_mut().unwrap() {
        point[1] = json!(point[1].as_f64().unwrap() - 1.0);
    }
    let (visual_key, visual) = compile("renamed", &project, &scene);
    assert_eq!(original_key, visual_key);
    let config = TrafficFlowConfig {
        target_vehicle_count: 16,
        ..Default::default()
    };
    let mut baseline = OpenWorldTraffic::new(original, config, 2026).unwrap();
    let mut edited = OpenWorldTraffic::new(visual, config, 2026).unwrap();
    assert!(!baseline.vehicles().is_empty());
    for tick in 1..=100 {
        baseline.step(0.02).unwrap();
        edited.step(0.02).unwrap();
        assert_eq!(baseline.vehicles(), edited.vehicles(), "tick {tick}");
        assert_eq!(baseline.pedestrians(), edited.pedestrians(), "tick {tick}");
    }
}

#[test]
fn district_ramp_edit_changes_the_bridge_and_preserves_both_underpasses() {
    let (mut project, scene) = district();
    let (original_key, original) = compile("district", &project, &scene);
    let bridge = project["roads"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|road| road["id"] == 5)
        .unwrap();
    bridge["ramp_length"] = json!(110);
    let (ramp_key, network) = compile("district", &project, &scene);
    assert_ne!(original_key, ramp_key);
    let lanes = &network.driving_lanes;
    let before = &original.driving_lanes;
    let deck: Vec<_> = lanes
        .iter()
        .filter(|lane| lane.key.road_id == "5")
        .collect();
    assert_eq!(deck.len(), 2);
    for lane in deck {
        assert_ne!(lane.polyline, before[lane.index].polyline);
        assert!(lane.predecessors.is_empty() && lane.successors.is_empty());
        assert!(network.lane_conflicts(lane.index).is_empty());
    }
    // Both east-west roads pass below the bridge after their second grid junction.
    for road in ["1:2", "2:2"] {
        let ground: Vec<_> = lanes
            .iter()
            .filter(|lane| lane.key.road_id == road)
            .collect();
        assert_eq!(ground.len(), 2);
        for lane in ground {
            assert_eq!(lane, &before[lane.index]);
            assert!(lane.polyline.iter().all(|p| p.z.abs() < 1e-9));
        }
    }
}
