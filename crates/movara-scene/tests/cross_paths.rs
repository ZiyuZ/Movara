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

#[test]
fn curb_reference_must_reach_an_adjacent_walking_strip_to_be_rebound() -> Result<(), CoreError> {
    let curb = WALK.replace(
        r#"<lane id="-2" type="walking">"#,
        r#"<lane id="-2" type="curb"><width sOffset="0" a="0.15" b="0" c="0" d="0"/></lane>
           <lane id="-3" type="walking">"#,
    );
    let project = RoadProject::from_xodr("Curb", curb.clone())?;
    let start = &project.layout().junctions[0].context.paths[0].start.links[0];
    assert_eq!((start.from, start.station), (-3, 60.));
    assert!(
        project
            .import_warnings()
            .iter()
            .any(|w| w.contains("curb lane -2"))
    );
    let back = RoadProject::from_xodr("Reopened", project.export_xodr()?.xml)?;
    assert!(back.import_warnings().is_empty());
    assert_eq!(
        back.layout().junctions[0].context.paths[0].start.links[0].from,
        -3
    );
    assert_eq!(back.compile()?.unwrap().crosswalks.len(), 1);
    for bad in [
        curb.replace("x=\"58.5\"", "x=\"70\""),
        curb.replace("y=\"-4.5\"", "y=\"-2\""),
        curb.replace("y=\"-4.5\"", "y=\"-40\""),
    ] {
        let err = RoadProject::from_xodr("Missed curb", bad).unwrap_err();
        assert!(err.to_string().contains("no unique walking landing"));
    }
    Ok(())
}

// A quarter-circle whose -1 walking strip has endpoints (60, ±4.5).
// The reference curve is 1.5 metres inside that strip.
fn quarter_circle() -> String {
    let radius = 4.5_f64 * 2f64.sqrt() - 1.5;
    let length = radius * std::f64::consts::FRAC_PI_2;
    let start = radius / 2f64.sqrt();
    WALK.replace(
        r#"id="walk" length="9""#,
        &format!(r#"id="walk" length="{length}""#),
    )
    .replace(
        r#"x="58.5" y="-4.5" hdg="1.5707963267948966" length="9"><line/>"#,
        &format!(
            r#"x="{}" y="{}" hdg="{}" length="{length}"><arc curvature="{}"/>"#,
            55.5 + start,
            -start,
            std::f64::consts::FRAC_PI_4,
            1. / radius
        ),
    )
}

#[test]
fn curved_crossing_routes_and_moves_on_the_strip_in_both_directions() -> Result<(), CoreError> {
    use movara_core::PedestrianBehaviorState;
    let radius = 4.5 * 2f64.sqrt();
    let project = RoadProject::from_xodr("Quarter circle", quarter_circle())?;
    let original = project.compile()?.unwrap();
    let restored = RoadProject::from_xodr("Reopened", project.export_xodr()?.xml)?
        .compile()?
        .unwrap();
    assert_eq!(
        restored.crosswalks[0].centerline,
        original.crosswalks[0].centerline
    );
    let walk = &restored.crosswalks[0];
    assert!(walk.centerline.len() > 20);
    assert!((walk.length - radius * std::f64::consts::FRAC_PI_2).abs() < 0.01);
    assert!((walk.center.x - 55.5 - radius).abs() < 0.01);
    assert!((walk.center.y).abs() < 0.01);
    assert!((walk.heading - std::f64::consts::FRAC_PI_2).abs() < 0.01);
    let [a, b] = walk.landings.unwrap();
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        restored,
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(1),
            target_cyclist_count: Some(0),
            ..Default::default()
        },
        42,
    )?;
    let pos = |sidewalk| SidewalkPosition { sidewalk, s: 60. };
    for (from, to, d) in [(a, b, 1.), (b, a, -1.)] {
        let (route, preview) = world.pedestrian_route_preview(pos(from), pos(to))?;
        assert_eq!(route.legs[0].exit, WalkExit::Crosswalk(0));
        assert!(
            (route.distance_m - (radius + d * 0.46) * std::f64::consts::FRAC_PI_2).abs() < 0.03,
            "{}",
            route.distance_m
        );
        let peak = preview
            .iter()
            .map(|p| p.x)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((peak - 55.5 - radius - d * 0.46).abs() < 0.01);
    }
    let id = world.pedestrians()[0].id;
    for _ in 0..2 {
        let forward = world.pedestrians()[0].sidewalk_index == a;
        let dest = SidewalkPosition {
            sidewalk: if forward { b } else { a },
            s: 50.,
        };
        world.set_pedestrian_destination(id, Some(dest))?;
        let mut seen = 0;
        for _ in 0..3500 {
            world.step(0.02)?;
            let p = &world.pedestrians()[0];
            let q = p.pose.position;
            if matches!(p.behavior, PedestrianBehaviorState::Crossing { .. }) && q.y.abs() < 2. {
                let expected = radius + if forward { 0.46 } else { -0.46 };
                assert!(((q.x - 55.5).hypot(q.y) - expected).abs() < 0.02, "{q:?}");
                seen += 1;
            }
            if p.has_arrived() {
                break;
            }
        }
        assert!(seen > 20 && world.pedestrians()[0].has_arrived());
    }
    Ok(())
}

#[test]
fn reversed_reference_order_keeps_the_named_first_landing() -> Result<(), CoreError> {
    let source = quarter_circle()
        .replace(r#"from="-2""#, "from=\"swap\"")
        .replace(r#"from="2""#, r#"from="-2""#)
        .replace("from=\"swap\"", r#"from="2""#);
    let net = RoadProject::from_xodr("Reversed", source)?
        .compile()?
        .unwrap();
    let walk = &net.crosswalks[0];
    assert!((walk.centerline[0].y - 4.5).abs() < 1e-7);
    assert!((walk.centerline.last().unwrap().y + 4.5).abs() < 1e-7);
    assert!(walk.heading < 0.);
    Ok(())
}

#[test]
fn in_range_but_displaced_landing_requires_a_unique_same_level_projection() -> Result<(), CoreError>
{
    let shifted = WALK.replace(r#"startLaneLink s="60""#, r#"startLaneLink s="75""#);
    let p = RoadProject::from_xodr("Displaced", shifted.clone())?;
    assert!(
        p.import_warnings()
            .iter()
            .any(|w| w.contains("displaced station 75"))
    );
    assert!((p.layout().junctions[0].context.paths[0].start.links[0].station - 60.).abs() < 1e-5);
    let recovered = RoadProject::from_xodr("Reopened", p.export_xodr()?.xml)?;
    assert!(recovered.import_warnings().is_empty());
    let overpass = shifted.replace(
        r#"<line/></geometry></planView>
    <lanes>
      <laneSection s="0">
        <center>"#,
        r#"<line/></geometry></planView>
    <elevationProfile><elevation s="0" a="4" b="0" c="0" d="0"/></elevationProfile>
    <lanes>
      <laneSection s="0">
        <center>"#,
    );
    let err = RoadProject::from_xodr("Overpass", overpass).unwrap_err();
    assert!(err.to_string().contains("no unique walking landing"));
    Ok(())
}

#[test]
fn crossing_obeys_reciprocal_walking_links_between_sections() -> Result<(), CoreError> {
    // A new 0.5 m curb and a narrower walking lane keep the same centre.
    let two_sections = quarter_circle().replace(
        r#"<lane id="-1" type="walking"><width sOffset="0" a="3""#,
        r#"<lane id="-1" type="walking"><link><successor id="-2"/></link>
           <width sOffset="0" a="3" b="0" c="0" d="0"/></lane></right></laneSection>
           <laneSection s="4"><center><lane id="0" type="none"/></center>
           <right><lane id="-1" type="curb"><width sOffset="0" a="0.5" b="0" c="0" d="0"/></lane>
           <lane id="-2" type="walking"><link><predecessor id="-1"/></link><width sOffset="0" a="2""#,
    ).replace(r#"<endLaneLink s="60" from="2" to="-1""#, r#"<endLaneLink s="60" from="2" to="-2""#);
    let project = RoadProject::from_xodr("Two sections", two_sections.clone())?;
    let restored = RoadProject::from_xodr("Reopened", project.export_xodr()?.xml)?;
    for p in [project, restored] {
        let net = p.compile()?.unwrap();
        assert_eq!(net.sidewalks.len(), 2);
        assert_eq!(net.crosswalks[0].width, 2.);
        let path = &net.crosswalks[0].centerline;
        let seam = p
            .layout()
            .roads
            .iter()
            .find(|r| r.id == p.layout().junctions[0].context.paths[0].crossing_road)
            .unwrap()
            .eval_lane_center(1, -2, 4.)?
            .position;
        assert_eq!(
            path.iter()
                .filter(|q| (q.x - seam.x).hypot(q.y - seam.y) < 1e-6)
                .count(),
            1
        );
    }
    for bad in [
        two_sections.replace(r#"<predecessor id="-1"/>"#, ""),
        two_sections.replace(r#"<successor id="-2"/>"#, ""),
        two_sections.replace(r#"a="0.5""#, r#"a="1""#),
    ] {
        assert!(
            RoadProject::from_xodr("Unlinked", bad)
                .and_then(|p| p.compile())
                .is_err()
        );
    }
    Ok(())
}
