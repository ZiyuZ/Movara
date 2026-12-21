use movara_core::TrafficSign;
use movara_core::{RoadNetwork, World, WorldConfig, road_layout::PavementKind};
use movara_scene::{JunctionControl, LayoutEdit, ProjectAction, RoadProject};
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
        ([-80., 0.], [80., 0.]),
        ([0., -80.], [0., if tee { 0. } else { 80. }]),
    ];
    p.transact(
        p.base(),
        ProjectAction::Apply(
            roads
                .into_iter()
                .map(|(start, end)| LayoutEdit::DrawRoad {
                    start,
                    through: None,
                    end,
                    crossing: true,
                    counts: [1, 1],
                    target: None,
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
fn yielding_driver_waits_behind_paint_until_the_crossing_is_clear() {
    for signed in ["1", "2"] {
        let mut p = crossing(false);
        let net = apply(
            &mut p,
            json!([
                {"kind":"road_lanes","id":"1","forward":1,"reverse":0},
                {"kind":"road_lanes","id":"2","forward":1,"reverse":0},
                {"kind":"junction_turns","id":"auto:1+2","prohibited":["1:0:-1:Left","2:0:-1:Right"]},
                give_way(signed)
            ]),
        );
        let mut sim = World::new(
            net.clone(),
            WorldConfig {
                traffic_model: movara_core::TrafficModelPreset::MovaraNative,
                target_vehicle_count: 2,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                heterogeneity: 0.,
                ..Default::default()
            },
            42,
        )
        .unwrap();

        // Block the actual crossing with a braking priority car, then release it.
        let lane_id =
            |c: &movara_core::Vehicle| net.driving_lanes[c.lane_index].key.road_id.as_str();
        let yielding = sim
            .vehicles()
            .iter()
            .find(|c| lane_id(c) == signed)
            .unwrap()
            .id;
        let priority = sim.vehicles().iter().find(|c| c.id != yielding).unwrap().id;
        let along = |p: movara_core::Vec3| if signed == "1" { p.x } else { p.y };
        let across = |p: movara_core::Vec3| if signed == "1" { p.y } else { p.x };
        let stripe = net
            .view
            .pavement_marks
            .iter()
            .find(|m| m.kind == PavementKind::YieldLine)
            .unwrap();
        let edge = along(stripe.center) - stripe.width / 2.;
        let config = WorldConfig::default();
        let half = config.vehicle_length / 2.;
        let get = |sim: &World, id| {
            sim.vehicles()
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .pose
                .position
        };
        let conflict_center = across(get(&sim, yielding));
        let far_edge = conflict_center + config.vehicle_width / 2.;
        let (mut stopped, mut cleared, mut passed) = (false, false, false);
        let initial_speed = sim
            .vehicles()
            .iter()
            .find(|c| c.id == yielding)
            .unwrap()
            .speed;
        assert!(initial_speed > 0.1);
        let mut decelerated = false;
        let mut braking = false;
        for tick in 0..1300 {
            // Stop the priority car on the crossing, regardless of approach direction.
            braking |= conflict_center - across(get(&sim, priority)) <= 16.;

            let brake = movara_core::AgentAction {
                vehicle_id: priority,
                acceleration_mps2: -4.,
                next_lane_index: None,
            };
            sim.step_with_actions(
                0.02,
                if braking && tick < 620 {
                    std::slice::from_ref(&brake)
                } else {
                    &[]
                },
            )
            .unwrap();
            assert!(sim.impacts().is_empty());
            let car = sim.vehicles().iter().find(|c| c.id == yielding).unwrap();
            if !cleared {
                let other = across(get(&sim, priority));
                cleared = other - half > far_edge;
                let gap = edge - (along(car.pose.position) + half);
                assert!(gap >= 0., "yield line overrun at tick {tick}, gap {gap}");
                if stopped && !cleared {
                    assert!(car.speed < 0.1);
                }
                if !stopped && car.speed > 0.05 && car.speed < initial_speed {
                    decelerated = true;
                }
                stopped |= decelerated
                    && (other - conflict_center).abs() < half
                    && car.speed < 0.05
                    && gap < 2.;
            }
            if along(car.pose.position) > 10. {
                assert!(cleared && stopped && car.speed > 0.);
                passed = true;
                break;
            }
        }
        assert!(passed, "road {signed} never resumed");
    }
}

mod levels {
    use movara_core::{CoreError, RoadNetwork, World, WorldConfig};
    use movara_scene::{LayoutEdit, ProjectAction, RoadProject};
    fn apply(p: &mut RoadProject, edits: Vec<LayoutEdit>) -> Result<RoadNetwork, CoreError> {
        Ok(p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap())
    }
    fn ring(arms: usize, radius: f64) -> LayoutEdit {
        LayoutEdit::CreateRoundabout {
            center: [7., 4.],
            radius,
            width: 4.5,
            arms,
            lanes: 1,
            rotation: 13.,
            length: 90.,
            crossing: true,
        }
    }

    fn cross() -> Result<RoadProject, CoreError> {
        let mut p = RoadProject::blank("Overpass".into());
        for (a, b) in [([-140., 0.], [140., 0.]), ([0., -140.], [0., 140.])] {
            let add = LayoutEdit::DrawRoad {
                start: a,
                through: None,
                end: b,
                crossing: true,
                counts: [1, 1],
                target: None,
            };
            apply(&mut p, vec![add])?;
        }
        Ok(p)
    }
    fn profile(points: Vec<[f64; 3]>) -> LayoutEdit {
        LayoutEdit::RoadProfile {
            id: "2".into(),
            points,
        }
    }

    fn empty(net: RoadNetwork) -> Result<World, CoreError> {
        World::new_with_clear_junctions(
            net,
            WorldConfig {
                target_vehicle_count: 0,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(0),
                traffic_model: movara_core::TrafficModelPreset::MovaraNative,
                ..Default::default()
            },
            42,
        )
    }

    #[test]
    fn vehicles_on_two_levels_can_pass_simultaneously() -> Result<(), CoreError> {
        let mut p = cross()?;
        let net = apply(&mut p, vec![profile(vec![[0., 6., 0.], [280., 6., 0.]])])?;
        let lanes = net
            .driving_lanes
            .iter()
            .filter(|l| l.key.lane_id == -1)
            .map(|l| l.index)
            .collect::<Vec<_>>();
        let mut world = empty(net)?;
        for i in lanes {
            assert!(world.try_enter_vehicle(i)?.is_some());
        }
        let mut closest = f64::INFINITY;
        for _ in 0..3000 {
            let actions = world
                .vehicles()
                .iter()
                .map(|v| movara_core::AgentAction {
                    vehicle_id: v.id,
                    acceleration_mps2: ((10. - v.speed) / 0.02).clamp(-4., 2.),
                    next_lane_index: None,
                })
                .collect::<Vec<_>>();
            world.step_with_actions(0.02, &actions)?;
            if let [a, b] = world.vehicles() {
                let (p, q) = (a.pose.position, b.pose.position);
                assert!(a.accident_contact_id().is_none() && b.accident_contact_id().is_none());
                closest = closest.min((p.x - q.x).hypot(p.y - q.y));
            } else {
                break;
            }
        }
        assert!(closest < 4.5, "closest projected distance {closest}");
        Ok(())
    }

    #[test]
    fn ring_traffic_has_priority_at_the_merge() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Priority".into());
        let mut edit = ring(4, 40.);
        if let LayoutEdit::CreateRoundabout { length, .. } = &mut edit {
            *length = 54.;
        }
        let mut net = apply(&mut p, vec![edit])?;
        let branch = net
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == "3" && l.key.lane_id == -1)
            .unwrap()
            .index;
        let entry = net.driving_lanes[branch].successors[0];
        let target = net.driving_lanes[entry].successors[0];
        let through = *net.driving_lanes[target]
            .predecessors
            .iter()
            .find(|&&i| i != entry)
            .unwrap();
        let circulating = net.driving_lanes[through].predecessors[0];
        net.entry_lanes.push(circulating);
        let mut world = empty(net)?;
        assert!(
            world
                .compiled_map()
                .conflict_graph()
                .lane_conflicts(entry)
                .iter()
                .any(|z| z.other_lane == through)
        );
        let entering = world.try_enter_vehicle(branch)?.unwrap();
        let passing = world.try_enter_vehicle(circulating)?.unwrap();
        let mut order = vec![];
        for _ in 0..1500 {
            let actions = world
                .vehicles()
                .iter()
                .filter_map(|v| {
                    let next = if v.lane_index == branch {
                        entry
                    } else if v.lane_index == circulating {
                        through
                    } else {
                        return None;
                    };
                    Some(movara_core::AgentAction {
                        vehicle_id: v.id,
                        acceleration_mps2: ((8. - v.speed) / 0.02).clamp(-4., 2.),
                        next_lane_index: Some(next),
                    })
                })
                .collect::<Vec<_>>();
            world.step_with_actions(0.02, &actions)?;
            for v in world.vehicles() {
                assert!(v.accident_contact_id().is_none());
                if v.lane_index == target && !order.contains(&v.id) {
                    order.push(v.id);
                }
            }
            if order.len() == 2 {
                break;
            }
        }
        assert_eq!(order, [passing, entering]);
        Ok(())
    }
}
#[test]
fn signs_follow_the_selected_road_through_split_undo_and_reload() {
    for tee in [false, true] {
        let mut p = crossing(tee);
        let net = apply(&mut p, json!([give_way("2")]));
        let count = if tee { 1 } else { 2 };
        assert_eq!(net.view.signals.len(), count);
        assert_eq!(
            net.view
                .pavement_marks
                .iter()
                .filter(|m| m.kind == PavementKind::YieldLine)
                .count(),
            count
        );
        assert!(
            net.view
                .pavement_marks
                .iter()
                .all(|m| m.kind != PavementKind::StopLine)
        );
        assert!(net.view.signals.iter().all(|s| {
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
            json!([{"kind":"split_road","id":"2","station":30,"new_id":"3"}]),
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
fn compiled_network_preserves_traffic_decisions() {
    use movara_core::Session;
    use movara_scene::{compile_network, load_network};
    use std::{fs, path::Path};
    let dir = std::env::temp_dir().join(format!("movara-{}", uuid::Uuid::new_v4()));
    let manifest = dir.join("test.movara.scene");
    for name in ["HarborAvenue", "RoadLab", "XinjiekouSquare"] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../assets/maps/{name}.movara.json"));
        let key = compile_network(&source, &dir).unwrap();
        fs::write(
            &manifest,
            json!({"format":"movara.scene","version":1,"network":key}).to_string(),
        )
        .unwrap();
        let start = |path: &Path| {
            let config = WorldConfig {
                target_vehicle_count: 8,
                target_pedestrian_count: Some(12),
                ..Default::default()
            };
            Session::new(World::new(load_network(path).unwrap(), config, 73).unwrap())
        };
        let mut direct = start(&source);
        let mut packaged = start(&manifest);
        let initial = direct.snapshot();
        assert_eq!(initial, packaged.snapshot());
        for tick in 1..=100 {
            direct.step(0.02).unwrap();
            packaged.step(0.02).unwrap();
            assert_eq!(direct.snapshot(), packaged.snapshot(), "{name} tick {tick}");
        }
        let end = direct.snapshot();
        assert!(
            initial.entities.iter().any(|a| end
                .entities
                .iter()
                .any(|b| a.id == b.id && a.pose != b.pose)),
            "{name}: no motion"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}
