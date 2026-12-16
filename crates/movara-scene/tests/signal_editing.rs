use movara_core::{CoreError, TrafficSign, Vec3, parse_xodr};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject, SignalSettings};

const SOURCE: &str = include_str!("fixtures/signals.xodr");

fn edit(id: &str, fields: serde_json::Value) -> LayoutEdit {
    serde_json::from_value(serde_json::json!({"kind":"signal","road":"1","id":id,"set":fields}))
        .unwrap()
}

#[test]
fn device_changes_are_atomic_and_references_keep_their_station() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Signals", SOURCE.into())?;
    let original = p.layout().clone();
    let action = ProjectAction::Apply(vec![
        edit(
            "42",
            serde_json::json!({"s":32.5,"t":-5.0,"z_offset":2.2,"h_offset":0.2,"value":50}),
        ),
        edit("43", serde_json::json!({"priority":"yield"})),
    ]);
    let net = p.transact(p.base(), action)?.unwrap();
    let sign = &net.signals[0];
    assert_eq!(sign.position, Vec3::new(32.5, -5., 2.2));
    assert!((sign.heading - 0.2).abs() < 1e-9);
    assert_eq!(sign.references[0].road_s, 90.);
    assert_eq!(
        sign.sign,
        Some(TrafficSign::SpeedLimit { mps: 50. * 0.44704 })
    );
    assert_eq!(net.signals[1].sign, Some(TrafficSign::Yield));
    let mut saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let out = saved.export_xodr()?;
    assert!(
        out.xml
            .contains("<geoReference><![CDATA[+proj=tmerc +lon_0=114]]>")
    );
    let restored = parse_xodr(&out.xml)?.layout;
    assert_eq!(restored.context, p.layout().context);
    let offset = restored.context.offset.unwrap();
    let local = Vec3::new(12., 4., 1.);
    assert_eq!(offset.world(local), Vec3::new(96., 212., 4.));
    let restored_point = offset.local(offset.world(local));
    assert!(
        (restored_point.x - local.x).hypot(restored_point.y - local.y) < 1e-10
            && restored_point.z == local.z
    );
    assert_eq!(restored.context.controllers[0].controls[1].signal_id, "45");
    assert_eq!(restored.roads[0].signals[2].dependencies[0].signal_id, "45");
    assert_eq!(restored.roads[0].signals, p.layout().roads[0].signals);
    saved.transact(saved.base(), ProjectAction::Undo)?;
    assert_eq!(saved.layout(), &original);
    assert_eq!(
        saved.transact(saved.base(), ProjectAction::Redo)?.unwrap(),
        net
    );
    Ok(())
}

#[test]
fn invalid_edits_do_not_commit_partial_placement_or_reclassify_a_light() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Signals", SOURCE.into())?;
    let original = p.layout().clone();
    let base = p.base();
    for bad in [
        edit("43", serde_json::json!({"s":111})),
        edit("44", serde_json::json!({"priority":"stop"})),
        edit("42", serde_json::json!({"value":0})),
        edit("43", serde_json::json!({"orientation":"? "})),
    ] {
        let moved = LayoutEdit::Signal {
            road: "1".into(),
            id: "44".into(),
            set: SignalSettings {
                s: Some(65.),
                ..Default::default()
            },
        };
        assert!(
            p.transact(base, ProjectAction::Apply(vec![moved, bad]))
                .is_err()
        );
        assert_eq!(p.layout(), &original);
        assert_eq!(p.base(), base);
    }
    Ok(())
}

#[test]
fn rectangular_markings_keep_identity_and_dimensions_after_reload() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Fixture", SOURCE.into())?;
    let before = p.compile()?.unwrap();
    let edits: Vec<LayoutEdit> = serde_json::from_value(serde_json::json!([
        {"kind":"road_object","road":"1","id":"walk7","set":{"s":75,"width":4.5}},
        {"kind":"road_object","road":"1","id":"line8","set":{"t":-2,"length":3.2,"width":0.3}}
    ]))
    .unwrap();
    let net = p.transact(p.base(), ProjectAction::Apply(edits))?.unwrap();
    assert_eq!(net.crosswalks[0].center.x, 75.);
    assert_eq!(net.crosswalks[0].width, 4.5);
    assert_eq!(net.pavement_marks[0].center.y, -2.);
    assert_eq!(net.pavement_marks[0].width, 0.3);
    let back = RoadProject::from_xodr("Restored", p.export_xodr()?.xml)?
        .compile()?
        .unwrap();
    assert_eq!(back.crosswalks, net.crosswalks);
    assert_eq!(back.pavement_marks, net.pavement_marks);
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), before);
    Ok(())
}

#[test]
fn controller_and_dependency_references_cannot_silently_disappear() {
    for input in [
        SOURCE.replace("signalId=\"44\"", "signalId=\"missing\""),
        SOURCE.replace("dependency id=\"45\"", "dependency id=\"missing\""),
    ] {
        let error = RoadProject::from_xodr("Missing", input)
            .and_then(|p| p.compile())
            .unwrap_err();
        assert!(error.to_string().contains("missing signal missing"));
    }
}

#[test]
fn only_a_unique_corroborated_stop_line_repairs_a_stale_reference() -> Result<(), CoreError> {
    let line = r#"<signal s="60.2" t="0" id="11" type="roadMark" name="StopLine" orientation="+" zOffset="0" dynamic="no"><dependency id="44" type="trafficLight"/></signal>"#;
    let input = SOURCE
        .replace(
            r#"elementType="object" elementId="line8""#,
            r#"elementType="signal" elementId="99""#,
        )
        .replace("</signals>", &format!("{line}</signals>"));
    let project = RoadProject::from_xodr("Repair", input.clone())?;
    assert_eq!(project.import_warnings().len(), 1);
    assert!(project.import_warnings()[0].contains("missing stopline 99 with 11"));
    let back = parse_xodr(&project.export_xodr()?.xml)?;
    assert!(back.warnings.is_empty());
    assert_eq!(
        back.layout.roads[0].signals[2].details.references[0].id,
        "11"
    );
    for bad in [
        input.replace(
            "</signals>",
            &format!("{}</signals>", line.replace("id=\"11\"", "id=\"12\"")),
        ),
        input.replace("60.2", "65.2"),
        input.replace("trafficLight", "other"),
        input.replace("name=\"StopLine\"", "name=\"Other\""),
        input.replace("elementType=\"signal\"", "elementType=\"object\""),
    ] {
        let err = RoadProject::from_xodr("Invalid", bad)
            .and_then(|p| p.compile())
            .unwrap_err();
        assert!(err.to_string().contains("references missing"), "{err}");
    }
    Ok(())
}
