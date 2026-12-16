use movara_core::{CoreError, OpenWorldTraffic, SidewalkPosition, TrafficFlowConfig, WalkExit};
use movara_scene::{ProjectAction, RoadProject};
const WALK: &str = include_str!("fixtures/walking.xodr");

#[test]
fn virtual_crossing_connects_two_walks_but_does_not_split_the_main_carriageway()
-> Result<(), CoreError> {
    let p = RoadProject::from_xodr("Crossing", WALK.into())?;
    let restored = RoadProject::from_xodr("Returned", p.export_xodr()?.xml)?;
    for project in [p, restored] {
        let net = project.compile()?.unwrap();
        assert_eq!(net.driving_lanes.len(), 2);
        assert_eq!(net.crosswalks.len(), 1);
        assert_eq!(net.sidewalks.len(), 2);
        let walk = &net.crosswalks[0];
        assert_eq!(walk.width, 3.);
        assert!((walk.length - 9.).abs() < 1e-8);
        let [a, b] = walk.landings.unwrap();
        let world = OpenWorldTraffic::new_with_clear_junctions(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(0),
                ..Default::default()
            },
            17,
        )?;
        for (from, to) in [(a, b), (b, a)] {
            let pos = |sidewalk| SidewalkPosition { sidewalk, s: 20. };
            let path = world.pedestrian_route(pos(from), pos(to))?;
            assert_eq!(
                path.legs
                    .iter()
                    .filter(|l| l.exit == WalkExit::Crosswalk(0))
                    .count(),
                1
            );
        }
    }
    Ok(())
}

#[test]
fn out_of_range_needs_a_unique_geometric_landing() -> Result<(), CoreError> {
    let input = WALK.replace("startLaneLink s=\"60\"", "startLaneLink s=\"160\"");
    let p = RoadProject::from_xodr("Projected", input.clone())?;
    assert!(p.import_warnings().iter().any(|s| s.contains("160")));
    assert!((p.layout().junctions[0].context.paths[0].start.links[0].station - 60.).abs() < 1e-5);
    assert!(RoadProject::from_xodr("Wrong", input.replace("y=\"-4.5\"", "y=\"-60\"")).is_err());
    assert!(
        RoadProject::from_xodr("Wrong", WALK.replace("from=\"2\"", "from=\"1\""))
            .and_then(|p| p.compile())
            .is_err()
    );
    Ok(())
}

#[test]
fn branch_before_crossing_relocates_the_named_landing_in_the_resolved_layout()
-> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr(
        "Branch",
        WALK.replace("type=\"walking\"", "type=\"sidewalk\""),
    )?;
    let edit = p.draw_street([24., -72.], None, [24., 0.], false, [1, 1])?;
    p.transact(p.base(), ProjectAction::Apply(vec![edit]))?;
    let map = p.resolved_layout()?;
    let c = &map.junctions[0].context;
    assert_eq!(c.span.as_ref().unwrap().main_road, "main@1");
    assert_eq!(c.paths[0].start.road, "main@1");
    assert!(c.paths[0].start.links[0].station < 40.);
    assert_eq!(c.priorities[0][0], "main@1");
    assert!((p.compile()?.unwrap().crosswalks[0].center.x - 60.).abs() < 1e-6);
    p.export_xodr()?;
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout().junctions[0].context.paths[0].start.road, "main");
    Ok(())
}
