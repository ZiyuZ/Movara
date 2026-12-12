//! Version 1 stores independent, straight reference lines in core XY metres.
use super::invalid;
use movara_core::contact::footprints_overlap;
use movara_core::opendrive::{
    CubicPoly, LaneSection, LaneSpec, OpenDriveMap, PlanGeometry, PlanGeometryKind, RoadMarkSpec,
    RoadSpec,
};
use movara_core::{CoreError, Footprint, Pose3, RoadNetwork};
use serde::Deserialize;

const WIDTH: f64 = 3.5;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    version: i64,
    roads: Vec<Road>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Road {
    id: i64,
    start: [f64; 2],
    end: [f64; 2],
    forward: i32,
    reverse: i32,
}

/// Compile a local editor draft through the same network builder as XODR.
pub fn compile_road_project(json: &str) -> Result<RoadNetwork, CoreError> {
    let project: Project = serde_json::from_str(json).map_err(invalid)?;
    if project.version != 1 {
        return Err(invalid(format!(
            "Unsupported road project version {}",
            project.version
        )));
    }
    if project.roads.is_empty() {
        return Err(invalid("Draw at least one road before starting a trial"));
    }
    let mut roads = Vec::new();
    let mut occupied = Vec::new();
    for road in project.roads {
        let id = road.id;
        if id <= 0 {
            return Err(invalid(format!("Road ID {id} must be positive")));
        }
        if !(1..=4).contains(&road.forward) || !(1..=4).contains(&road.reverse) {
            return Err(invalid(format!(
                "Road {id} needs 1 to 4 lanes per direction"
            )));
        }
        let [x, y] = road.start;
        let dx = road.end[0] - x;
        let dy = road.end[1] - y;
        let length = dx.hypot(dy);
        if !(10.0..=5000.0).contains(&length) {
            return Err(invalid(format!("Road {id} must be 10 to 5000 m long")));
        }
        let hdg = dy.atan2(dx);
        // Right-hand traffic places forward lanes to the right of the reference line.
        let offset = f64::from(road.reverse - road.forward) * WIDTH / 2.0;
        let pose = Pose3::planar(
            x + dx / 2.0 - offset * dy / length,
            y + dy / 2.0 + offset * dx / length,
            hdg,
        );
        let shape = Footprint::Rectangle {
            length,
            width: f64::from(road.forward + road.reverse) * WIDTH,
        };
        for &(other, other_shape, other_pose) in &occupied {
            if id == other {
                return Err(invalid(format!("Duplicate road ID {id}")));
            }
            if footprints_overlap(shape, pose, other_shape, other_pose) {
                return Err(invalid(format!(
                    "Roads {other} and {id} touch or overlap. Leave a gap between roads."
                )));
            }
        }
        occupied.push((id, shape, pose));
        roads.push(RoadSpec {
            id: id.to_string(),
            name: format!("Road {id}"),
            length,
            junction_id: None,
            right_hand_traffic: true,
            predecessor: None,
            successor: None,
            geometries: vec![PlanGeometry {
                s: 0.0,
                x,
                y,
                hdg,
                length,
                kind: PlanGeometryKind::Line,
            }],
            elevations: vec![],
            lane_offsets: vec![],
            lane_sections: vec![LaneSection {
                s: 0.0,
                center: Some(lane(0, true)),
                left: (1..=road.reverse)
                    .map(|i| lane(i, i == road.reverse))
                    .collect(),
                right: (1..=road.forward)
                    .map(|i| lane(-i, i == road.forward))
                    .collect(),
            }],
            signals: vec![],
            signal_references: vec![],
            objects: vec![],
        });
    }
    RoadNetwork::from_opendrive(
        &OpenDriveMap {
            rev_major: 1,
            rev_minor: 8,
            name: "Road project".into(),
            roads,
            junctions: vec![],
        },
        2.5,
    )
}

fn lane(id: i32, solid: bool) -> LaneSpec {
    LaneSpec {
        id,
        lane_type: if id == 0 { "none" } else { "driving" }.into(),
        widths: if id == 0 {
            vec![]
        } else {
            vec![CubicPoly {
                s0: 0.0,
                a: WIDTH,
                b: 0.0,
                c: 0.0,
                d: 0.0,
            }]
        },
        road_marks: vec![RoadMarkSpec {
            s_offset: 0.0,
            kind: if solid { "solid" } else { "broken" }.into(),
            color: if id == 0 { "yellow" } else { "white" }.into(),
            weight: "standard".into(),
            material: "standard".into(),
            width: 0.15,
            height: 0.0,
            lane_change: if solid { "none" } else { "both" }.into(),
            type_name: None,
            type_width: None,
            lines: vec![],
            sway: vec![],
        }],
        predecessor_id: None,
        successor_id: None,
        speed_limit: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use movara_core::{OpenDriveSession, OpenWorldTraffic, TrafficFlowConfig};
    use serde_json::{Value, json};

    fn road() -> Value {
        json!({"id":7,"start":[0,0],"end":[10,0],"forward":2,"reverse":1})
    }

    fn compile(roads: Vec<Value>) -> Result<RoadNetwork, CoreError> {
        compile_road_project(&json!({"version":1,"roads":roads}).to_string())
    }

    #[test]
    fn asymmetric_road_preserves_lane_keys_direction_and_markings() {
        let net = compile(vec![road()]).unwrap();
        assert_eq!(net.driving_lanes.len(), 3);
        assert_eq!(net.road_markings.len(), 4);
        assert_eq!(
            net.road_markings
                .iter()
                .filter(|mark| mark.spec.kind == "broken")
                .count(),
            1
        );
        for lane in &net.driving_lanes {
            assert_eq!(lane.key.road_id, "7");
            let start = lane.polyline[0];
            let (x, y) = match lane.key.lane_id {
                -1 => (0., -1.75),
                -2 => (0., -5.25),
                1 => (10., 1.75),
                _ => panic!("unexpected lane"),
            };
            assert_eq!((start.x, start.y), (x, y));
            assert_eq!(lane.polyline.last().unwrap().x, 10. - x);
            assert!(lane.widths.iter().all(|&width| width == WIDTH));
        }
    }

    #[test]
    fn shortest_trial_moves_and_replenishes_traffic() {
        let net = compile(vec![road()]).unwrap();
        let config = TrafficFlowConfig {
            target_vehicle_count: net.driving_lanes.len(),
            target_cyclist_count: Some(0),
            ..Default::default()
        };
        let mut session = OpenDriveSession::new(OpenWorldTraffic::new(net, config, 2026).unwrap());
        assert_eq!(session.traffic().vehicles().len(), 3);
        session.step(0.02).unwrap();
        assert!(
            session
                .traffic()
                .vehicles()
                .iter()
                .all(|v| v.s_along_lane > 5.0)
        );
        for _ in 0..100 {
            session.step(0.02).unwrap();
            assert!(!session.traffic().vehicles().is_empty());
        }
        assert!(session.traffic().total_despawned() >= 3);
    }

    #[test]
    fn checks_road_surfaces_including_wider_forward_side() {
        for (start, end) in [
            ([5, -20], [5, 20]),
            ([10, 0], [20, 0]),
            ([0, -10], [20, -10]),
            ([-10, 0], [5, 0]),
        ] {
            let other = json!({"id":9,"start":start,"end":end,"forward":1,"reverse":1});
            assert!(
                compile(vec![road(), other])
                    .unwrap_err()
                    .to_string()
                    .contains("7 and 9")
            );
        }
        let other = json!({"id":9,"start":[0,8],"end":[20,8],"forward":1,"reverse":1});
        let net = compile(vec![road(), other]).unwrap();
        assert_eq!(net.entry_lanes.len(), 5);
        assert_eq!(net.exit_lanes.len(), 5);
    }

    #[test]
    fn rejects_invalid_drafts_before_network_build() {
        assert!(compile_road_project("invalid").is_err());
        assert!(
            compile_road_project(r#"{"version":2,"roads":[]}"#)
                .unwrap_err()
                .to_string()
                .contains("version 2")
        );
        assert!(compile(vec![]).is_err());
        assert!(
            compile(vec![road(), road()])
                .unwrap_err()
                .to_string()
                .contains("Duplicate")
        );
        for (key, value) in [
            ("id", json!(0)),
            ("id", json!(-1)),
            ("forward", json!(5)),
            ("reverse", json!(0)),
            ("forward", json!(1.5)),
            ("end", json!([9.99, 0])),
            ("end", json!([5001, 0])),
        ] {
            let mut bad = road();
            bad[key] = value;
            assert!(compile(vec![bad]).is_err());
        }
    }
}
