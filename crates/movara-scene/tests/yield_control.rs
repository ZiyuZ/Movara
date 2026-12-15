use movara_core::{
    OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficSign, road_layout::PavementKind,
};
use movara_scene::{JunctionControl, LayoutEdit, ProjectAction, RoadProject, straight_street};
use serde_json::{Value, json};

fn apply(p: &mut RoadProject, edits: Value) -> RoadNetwork {
    p.transact(
        p.base(),
        ProjectAction::Apply(serde_json::from_value(edits).unwrap()),
    )
    .unwrap()
    .unwrap()
}
fn crossing(tee: bool) -> RoadProject {
    let mut p = RoadProject::blank("Yield".into());
    let roads = [
        straight_street(1, [-80., 0.], [80., 0.], true).unwrap(),
        straight_street(2, [0., -80.], [0., if tee { 0. } else { 80. }], true).unwrap(),
    ];
    p.transact(
        p.base(),
        ProjectAction::Apply(
            roads
                .into_iter()
                .map(|road| LayoutEdit::AddRoad {
                    road: Box::new(road),
                    index: None,
                })
                .collect(),
        ),
    )
    .unwrap();
    p
}
fn give_way(road: &str) -> Value {
    json!({"kind":"junction_control","id":"auto:1+2","control":{"yield":{"road":road}}})
}
#[test]
fn signs_follow_the_selected_road_through_split_undo_and_reload() {
    for tee in [false, true] {
        let mut p = crossing(tee);
        let net = apply(&mut p, json!([give_way("2")]));
        let count = if tee { 1 } else { 2 };
        assert_eq!(net.signals.len(), count);
        assert_eq!(
            net.pavement_marks
                .iter()
                .filter(|m| m.kind == PavementKind::YieldLine)
                .count(),
            count
        );
        assert!(
            net.pavement_marks
                .iter()
                .all(|m| m.kind != PavementKind::StopLine)
        );
        assert!(net.signals.iter().all(|s| {
            s.sign == Some(TrafficSign::Yield)
                && s.lane_indices
                    .iter()
                    .all(|&i| net.driving_lanes[i].key.road_id.split('@').next() == Some("2"))
        }));
        assert!(net.signalized_junctions.is_empty());
        let previous = p.clone();
        assert!(
            p.transact(
                p.base(),
                ProjectAction::Apply(serde_json::from_value(json!([give_way("3")])).unwrap())
            )
            .is_err()
        );
        assert_eq!(previous, p);
        apply(
            &mut p,
            json!([{"kind":"split_street","id":"2","station":30,"new_id":"3"}]),
        );
        let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(
            p.junction_control("auto:1+3"),
            Some(JunctionControl::Yield { road: "3".into() })
        );
        p.transact(p.base(), ProjectAction::Undo).unwrap();
        assert_eq!(
            p.junction_control("auto:1+2"),
            previous.junction_control("auto:1+2")
        );
    }
}
#[test]
fn swapping_priority_changes_the_order_of_simultaneous_arrivals() {
    for signed in ["1", "2"] {
        let mut p = crossing(false);
        let net = apply(
            &mut p,
            json!([
                {"kind":"street_lanes","id":"1","forward":1,"reverse":0},
                {"kind":"street_lanes","id":"2","forward":1,"reverse":0},
                {"kind":"junction_turns","id":"auto:1+2","prohibited":["1:0:-1:Left","2:0:-1:Right"]},
                give_way(signed)
            ]),
        );
        let mut sim = OpenWorldTraffic::new(
            net.clone(),
            TrafficFlowConfig {
                target_vehicle_count: 2,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                heterogeneity: 0.,
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let order = sim
            .vehicles()
            .iter()
            .map(|v| (v.id, net.driving_lanes[v.lane_index].key.road_id.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut passed = vec![];
        for _ in 0..800 {
            sim.step(0.02).unwrap();
            for v in sim.vehicles() {
                if !order.contains_key(&v.id) {
                    continue;
                }
                let source = &order[&v.id];
                let at = if source == "1" {
                    v.pose.position.x
                } else {
                    v.pose.position.y
                };
                if at > 3. && !passed.contains(source) {
                    passed.push(source.clone());
                }
            }
            if passed.len() == 2 {
                break;
            }
        }
        assert_eq!(passed.len(), 2, "{signed} {order:?} {passed:?}");
        assert!(
            passed[1].starts_with(signed),
            "{signed} yields: {order:?} {passed:?}"
        );
    }
}
