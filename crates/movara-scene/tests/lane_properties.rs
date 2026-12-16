use movara_core::{CoreError, RoadNetwork, parse_xodr};
use movara_scene::RoadProject;

const RULES: &str = r#"
<material sOffset="0" surface="cement &amp; sand" friction="0.75" roughness="0.02"/>
<access sOffset="20" rule="allow" restriction="bus"/>
<access sOffset="20" rule="allow" restriction="bicycle"/>
<access sOffset="60" rule="deny"><restriction type="none"/></access>
<height sOffset="0" inner="0" outer="0.1"/>
<height sOffset="110" inner="0.11" outer="0.21"/>
<rule sOffset="10" value="custom &amp; local"/>"#;

fn source(rules: &str) -> String {
    include_str!("fixtures/signals.xodr").replace(r#"id="-1" type="driving""#, r#"id="-1" type="driving" direction="both""#)
        .replace("</lane>", &format!(r#"{rules}</lane><lane id="-2" type="driving"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane>"#))
}

#[test]
fn access_applies_at_the_same_road_stations_in_both_directions() -> Result<(), CoreError> {
    let p = RoadProject::from_xodr("Access", source(RULES))?;
    let net = p.compile()?.unwrap();
    let mut count = 0;
    for lane in net.driving_lanes.iter().filter(|l| l.key.lane_id == -1) {
        count += 1;
        assert!(!net.is_motor_entry(lane.index));
        assert!(!lane.permits("passengerCar", 0., lane.length)?);
        assert!(lane.permits("bus", 0., lane.length)?);
        assert!(lane.permits("bicycle", 0., lane.length)?);
        for (s, allowed) in [
            (0., true),
            (19.9, true),
            (20., false),
            (59.9, false),
            (60., true),
            (100., true),
        ] {
            let at = lane.lane_station(s)?;
            assert_eq!(
                lane.permits("passengerCar", at, at)?,
                allowed,
                "{s} on {:?}",
                lane.key
            );
        }
    }
    assert_eq!(count, 2);
    let out = p.export_xodr()?.xml;
    assert!(out.contains(r#"<restriction type="bus""#));
    let saved = parse_xodr(&out)?.layout;
    let props = &saved.roads[0].lane_sections[0].right[0].properties;
    assert_eq!(props.access.len(), 2);
    assert_eq!(
        props.material_at(13.).unwrap().surface.as_deref(),
        Some("cement & sand")
    );
    assert_eq!(props.rules[0].value, "custom & local");
    Ok(())
}

#[test]
fn lane_ramp_and_properties_survive_a_cut_without_raising_the_adjacent_lane()
-> Result<(), CoreError> {
    let layout = parse_xodr(&source(RULES))?.layout;
    let net = RoadNetwork::from_layout(&layout, 5.)?;
    let r = &layout.roads[0];
    let sample = r.eval_lane_center(0, -1, 55.)?;
    assert!((sample.position.z - 0.105).abs() < 1e-9);
    assert!((sample.pitch.tan() + 0.001).abs() < 1e-9);
    let surface = &net.road_surfaces[0];
    let i = surface.stations.iter().position(|s| *s == 55.).unwrap();
    assert!((surface.inner_boundary[i].z - 0.055).abs() < 1e-9);
    assert!((surface.outer_boundary[i].z - 0.155).abs() < 1e-9);
    assert_eq!(net.road_surfaces[1].inner_boundary[i].z, 0.);
    let mut p = r.lane_sections[0].right[0].properties.clone();
    p.clip(40., 80.);
    assert_eq!(p.access[1].s_offset, 20.);
    assert!(!p.permits("passengerCar", 0., 12.));
    assert!(p.permits("passengerCar", 20., 40.));
    assert_eq!(p.material_at(0.).unwrap().friction, 0.75);
    assert_eq!(p.rules[0].s_offset, 0.);
    assert!((p.height_at(15.).unwrap().inner - 0.055).abs() < 1e-9);
    assert!((p.height_at(40.).unwrap().outer - 0.18).abs() < 1e-9);
    Ok(())
}

#[test]
fn contradictory_or_invalid_properties_fail_before_exchange() {
    for bad in [
        RULES.replace(
            "rule=\"allow\" restriction=\"bus\"",
            "rule=\"deny\" restriction=\"bus\"",
        ),
        RULES.replace("0.75", "-1"),
        RULES.replace("110", "111"),
        RULES.replace("bicycle", "unknown"),
    ] {
        assert!(
            RoadProject::from_xodr("Invalid", source(&bad))
                .and_then(|p| p.compile())
                .is_err()
        );
    }
}

#[test]
fn modifying_an_access_interval_is_atomic_and_survives_reopening() -> Result<(), CoreError> {
    use movara_scene::{LayoutEdit, ProjectAction};
    let mut p = RoadProject::from_xodr("Access", source(RULES))?;
    let before = p.compile()?.unwrap();
    let set = |lane, s| -> LayoutEdit {
        serde_json::from_value(serde_json::json!({
            "kind":"lane_access","road":"1","section":0,"lane":lane,
            "access":[{"s_offset":s,"allow":false,"participants":["bicycle"]}]
        }))
        .unwrap()
    };
    let base = p.base();
    assert!(
        p.transact(base, ProjectAction::Apply(vec![set(-1, 0), set(-2, 115)]))
            .is_err()
    );
    assert_eq!(base, p.base());
    assert_eq!(p.compile()?.unwrap(), before);
    let after = p
        .transact(base, ProjectAction::Apply(vec![set(-1, 0)]))?
        .unwrap();
    let lane = &after.driving_lanes[0];
    assert!(lane.permits("passengerCar", 0., lane.length)?);
    assert!(!lane.permits("bicycle", 0., lane.length)?);
    let mut saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(saved.compile()?.unwrap(), after);
    assert_eq!(
        saved.transact(saved.base(), ProjectAction::Undo)?.unwrap(),
        before
    );
    assert_eq!(
        saved.transact(saved.base(), ProjectAction::Redo)?.unwrap(),
        after
    );
    Ok(())
}

#[test]
fn restricted_exit_remains_a_physical_link_but_leaves_the_motor_route() -> Result<(), CoreError> {
    use movara_scene::{LayoutEdit, ProjectAction};
    let mut project =
        RoadProject::from_xodr("Fork", include_str!("fixtures/direct_fork.xodr").into())?;
    let edit: LayoutEdit = serde_json::from_value(serde_json::json!({
        "kind":"lane_access","road":"2","section":0,"lane":-1,
        "access":[{"s_offset":45,"allow":true,"participants":["bus"]}]
    }))
    .unwrap();
    let net = project
        .transact(project.base(), ProjectAction::Apply(vec![edit]))?
        .unwrap();
    let check = |net: &RoadNetwork| {
        let lane = net
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == "1")
            .unwrap();
        assert_eq!(lane.successors.len(), 2);
        net.motor_successors(lane)
            .map(|i| net.driving_lanes[i].key.road_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(check(&net), ["3"]);
    let back = RoadProject::from_xodr("Reimport", project.export_xodr()?.xml)?
        .compile()?
        .unwrap();
    assert_eq!(check(&back), ["3"]);
    let restored = project
        .transact(project.base(), ProjectAction::Undo)?
        .unwrap();
    assert_eq!(check(&restored).len(), 2);
    Ok(())
}
