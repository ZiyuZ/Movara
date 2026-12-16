use movara_core::CoreError;
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

fn restrict(road: &str) -> LayoutEdit {
    serde_json::from_value(serde_json::json!({"kind":"lane_access","road":road,"section":0,"lane":-1,
        "access":[{"s_offset":30.0,"allow":true,"participants":["bus"]},{"s_offset":40.0,"allow":false,"participants":["none"]}]
    })).unwrap()
}

#[test]
fn direct_fork_checks_the_chosen_branch_without_committing() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Fork", include_str!("fixtures/direct_fork.xodr").into())?;
    let original = p.clone();
    let b = p.build()?;
    let changes = vec![restrict("2")];
    for invalid in ["", "none", "pasengerCar"] {
        assert!(b.preview_lane_access(&p, changes.clone(), invalid).is_err());
    }
    let cars = b.preview_lane_access(&p, changes.clone(), "passengerCar")?;
    assert_eq!(cars.movements.len(), 1);
    assert_eq!(cars.movements[0].to.road_id, "2");
    assert!(cars.movements[0].before && !cars.movements[0].after);
    let buses = b.preview_lane_access(&p, changes.clone(), "bus")?;
    assert!(buses.movements[0].before && buses.movements[0].after);
    let all = b.preview_lane_access(&p, vec![restrict("1"), restrict("2")], "passengerCar")?;
    assert_eq!(all.movements.len(), 2);
    assert!(all.movements.iter().all(|m| m.before && !m.after));
    assert_eq!(p, original);
    let new = p.transact_build(p.base(), ProjectAction::Apply(changes.clone()))?;
    assert!(b.preview_lane_access(&p, changes, "passengerCar").is_err());
    assert!(cars.modified);
    let same = new.preview_lane_access(&p, vec![restrict("2")], "passengerCar")?;
    assert!(!same.modified);
    assert!(!same.movements[0].before && !same.movements[0].after);
    assert!(
        new.preview_lane_access(&p, vec![restrict("2"), restrict("2")], "bus")
            .is_err()
    );
    let net = new.network.unwrap();
    let lane = &net.driving_lanes[*cars.movements[0].path.last().unwrap()];
    assert!(!lane.permits("passengerCar", 0., lane.length)?);
    assert!(lane.permits("passengerCar", 41., lane.length)?);
    Ok(())
}
