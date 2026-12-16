use super::*;
use serde_json::json;

#[test]
fn invalid_or_outdated_batch_cannot_mutate_draft_or_history() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let mut project = RoadProject::import_xodr(&path).unwrap();
    let key = project.compile().unwrap().unwrap().driving_lanes[0]
        .key
        .clone();
    let batch = |mps: f64| {
        ProjectAction::Apply(
            serde_json::from_value(json!([
                {"kind":"roads","id":key.road_id,"set":{"name":"renamed"}},
                {"kind":"lane_speeds","road":key.road_id,"section":key.section_index,
                 "lane":key.lane_id,"speeds":[{"s_offset":0.,"mps":mps}]}
            ]))
            .unwrap(),
        )
    };
    let start = project.base();
    project.transact(start, batch(5.)).unwrap();
    project
        .transact(project.base(), ProjectAction::Undo)
        .unwrap();
    let unchanged = project.clone();
    assert!(project.transact(start, batch(7.)).is_err());
    assert!(project.transact(project.base(), batch(-1.)).is_err());
    let copy = project.clone_project();
    assert!(project.transact(copy.base(), ProjectAction::Redo).is_err());
    assert_eq!(project, unchanged);
    assert!(project.can_redo());
    assert!(!copy.can_redo());
    assert!(Arc::ptr_eq(
        project.source.as_ref().unwrap(),
        copy.source.as_ref().unwrap()
    ));
    project
        .transact(project.base(), ProjectAction::Redo)
        .unwrap();
    assert_ne!(copy.layout(), project.layout());
    let removed = ProjectAction::Apply(vec![LayoutEdit::RemoveRoad { id: key.road_id }]);
    let prior = project.clone();
    assert!(project.transact(project.base(), removed).is_err());
    assert_eq!(project, prior);
}
#[test]
fn junction_controls_follow_street_geometry_and_history() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Cross".into());
    let apply = |p: &mut RoadProject, edit| p.transact(p.base(), ProjectAction::Apply(vec![edit]));
    for (i, a, b) in [(1, [-60., 0.], [60., 0.]), (2, [0., -60.], [0., 60.])] {
        apply(
            &mut p,
            LayoutEdit::AddRoad {
                road: Box::new(crate::straight_street(i, a, b, true)?),
                index: None,
            },
        )?;
    }
    let id = p.resolved_layout()?.junctions[0].id.clone();
    let stop = LayoutEdit::JunctionControl {
        id: id.clone(),
        control: Some(JunctionControl::AllStop),
    };
    let net = apply(&mut p, stop.clone())?.unwrap();
    assert!(net.signalized_junctions.is_empty());
    assert_eq!(
        net.signals
            .iter()
            .filter(|s| s.sign.is_some() && !s.dynamic)
            .count(),
        4
    );
    assert_eq!(net.crosswalks.len(), 4);
    // Exercise each arm independently. A sign must hold the vehicle behind
    // the stop line, then let it enter the same compiled connector.
    for sign in &net.signals {
        assert_eq!(sign.sign, Some(movara_core::TrafficSign::Stop));
        let approach = sign.lane_indices[0];
        let mut single = net.clone();
        single.entry_lanes = vec![approach];
        let config = movara_core::TrafficFlowConfig {
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        };
        let mut world =
            movara_core::OpenWorldTraffic::new_with_clear_junctions(single, config, 2026)?;
        let mut stopped = 0;
        for _ in 0..1000 {
            world.step(0.02)?;
            let car = &world.vehicles()[0];
            if car.lane_index != approach {
                break;
            }
            if car.speed == 0. {
                assert!(
                    car.s_along_lane + config.vehicle_length / 2.
                        < net.driving_lanes[approach].length - 4.5
                );
                stopped += 1;
            }
        }
        assert!(stopped >= 50);
        assert!(net.driving_lanes[world.vehicles()[0].lane_index].is_junction_lane);
    }
    assert_eq!(
        net.driving_lanes
            .iter()
            .filter(|l| l.is_junction_lane)
            .count(),
        12
    );
    let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert!(
        p.clone_project()
            .compile()?
            .unwrap()
            .signalized_junctions
            .is_empty()
    );
    assert_eq!(
        p.transact(p.base(), ProjectAction::Undo)?
            .unwrap()
            .signalized_junctions
            .len(),
        1
    );
    p.transact(p.base(), ProjectAction::Redo)?;
    let shifted = LayoutEdit::Street {
        extensions: vec![],
        through: None,
        id: "2".into(),
        start: [90., -60.],
        end: [90., 60.],
        crossing: false,
    };
    let net = apply(&mut p, shifted)?.unwrap();
    assert!(net.crosswalks.is_empty());
    assert!(p.controls.is_empty());
    assert!(apply(&mut p, stop).is_err());
    let net = p.transact(p.base(), ProjectAction::Undo)?.unwrap();
    assert_eq!(net.signals.len(), 4);
    assert_eq!(p.junction_control(&id), Some(JunctionControl::AllStop));
    p.transact(p.base(), ProjectAction::Redo)?;
    assert!(p.controls.is_empty());
    Ok(())
}
