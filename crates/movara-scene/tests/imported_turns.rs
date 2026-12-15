use movara_core::{CoreError, OpenWorldTraffic, TrafficFlowConfig};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

#[test]
fn town10_entry_permission_applies_to_both_link_sources_and_live_traffic() -> Result<(), CoreError>
{
    let mut p = RoadProject::import_xodr(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr"),
    )?;
    let net = p.compile()?.unwrap();
    let source = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "7" && l.key.lane_id == 1 && l.successors.len() == 2)
        .unwrap();
    let find = |id: &str| {
        *source
            .successors
            .iter()
            .find(|&&i| net.driving_lanes[i].key.road_id == id)
            .unwrap()
    };
    let (closed, open) = (find("24"), find("90"));
    let permission = |i: usize, allowed| LayoutEdit::ImportedTurn {
        id: "23".into(),
        from: source.key.clone(),
        via: net.driving_lanes[i].key.clone(),
        allowed,
    };
    let mut changed = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![permission(closed, false)]),
        )?
        .unwrap();
    assert_eq!(changed.driving_lanes[source.index].successors, [open]);
    assert!(
        !changed.driving_lanes[closed]
            .predecessors
            .contains(&source.index)
    );
    assert!(!changed.entry_lanes.contains(&closed));
    assert_eq!(changed.road_surfaces, net.road_surfaces);
    assert_eq!(changed.sidewalk_links, net.sidewalk_links);
    let base = p.base();
    for invalid in [open, source.index] {
        assert!(
            p.transact(base, ProjectAction::Apply(vec![permission(invalid, false)]))
                .is_err()
        );
        assert_eq!(base, p.base());
    }
    let mut saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(
        saved.compile()?.unwrap().driving_lanes[source.index].successors,
        [open]
    );
    saved.transact(saved.base(), ProjectAction::Undo)?;
    assert_eq!(saved.layout().junctions[0].blocked_entries.len(), 0);
    saved.transact(saved.base(), ProjectAction::Redo)?;
    let restored = saved
        .transact(
            saved.base(),
            ProjectAction::Apply(vec![permission(closed, true)]),
        )?
        .unwrap();
    assert_eq!(
        restored.driving_lanes[source.index].successors,
        source.successors
    );

    changed.entry_lanes = vec![source.index];
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        changed,
        TrafficFlowConfig {
            target_vehicle_count: 1,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    for _ in 0..5000 {
        world.step(0.02)?;
        for car in world.vehicles() {
            assert_ne!(car.lane_index, closed);
            if car.lane_index == open {
                return Ok(());
            }
        }
    }
    panic!("Vehicle did not enter the permitted connector");
}
