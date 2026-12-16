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

#[test]
fn physical_mount_and_logical_coverage_have_independent_anchors() -> Result<(), CoreError> {
    let source = SOURCE
        .replace(
            r#"<reference elementType="object" elementId="line8" type="stopLine"/>"#,
            r#"<reference elementType="object" elementId="line8" type="stopLine"/>
        <positionInertial x="8" y="7" z="6" hdg="1.2" pitch="0.06"/>
        <userData code="cabinet" value="A &amp; B"/>"#,
        )
        .replace("</road>", r#"<userData code="city" value="test"/></road>"#)
        .replace(
            "<planView>",
            r#"<type s="0" type="town" country="DE"/><planView>"#,
        );
    let mut p = RoadProject::from_xodr("Physical", source)?;
    let net = p.compile()?.unwrap();
    let light = &net.signals[2];
    assert_eq!(light.position, Vec3::new(8., 7., 6.));
    assert_eq!(light.road_s, 60.);
    assert!((light.heading - 1.2).abs() < 1e-12);
    let original = p.layout().clone();
    let out = p.export_xodr()?;
    let back = parse_xodr(&out.xml)?;
    assert!(back.source_only.is_empty());
    assert_eq!(back.layout.roads[0].signals, original.roads[0].signals);
    assert_eq!(back.layout.roads[0].types[0].country.as_deref(), Some("DE"));
    assert_eq!(
        back.layout.roads[0].user_data[0].value.as_deref(),
        Some("test")
    );
    let set = |position: serde_json::Value| -> LayoutEdit {
        serde_json::from_value(serde_json::json!({
            "kind":"signal_position","road":"1","id":"44","position":position
        }))
        .unwrap()
    };
    let mount = |road: &str, s: f64| {
        set(serde_json::json!({"kind":"road","road":road,"s":s,"t":2,"z_offset":5,"h_offset":0.3}))
    };
    for bad in [mount("missing", 50.), mount("1", 112.)] {
        assert!(
            p.transact(p.base(), ProjectAction::Apply(vec![bad]))
                .is_err()
        );
        assert_eq!(p.layout(), &original);
    }
    let updated = p
        .transact(p.base(), ProjectAction::Apply(vec![mount("1", 80.)]))?
        .unwrap();
    assert_eq!(updated.signals[2].position, Vec3::new(80., 2., 5.));
    assert_eq!(updated.signals[2].lane_indices, light.lane_indices);
    assert_eq!(updated.signals[2].signal_group, light.signal_group);
    let back = RoadProject::from_xodr("Edited", p.export_xodr()?.xml)?
        .compile()?
        .unwrap();
    assert_eq!(back.signals, updated.signals);
    let reset = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![set(serde_json::Value::Null)]),
        )?
        .unwrap();
    assert_eq!(reset.signals[2].position, Vec3::new(60., -4., 4.));
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), net);
    Ok(())
}

#[test]
fn junction_groups_follow_numeric_ids_and_dangling_controller_bindings_stay_in_project()
-> Result<(), CoreError> {
    let xml = include_str!("fixtures/walking.xodr").replace(
        "</junction>",
        r#"<controller id="missing"/></junction>
    <junctionGroup id="7" type="complexJunction" name="Pair &amp; path">
        <junctionReference junction="site"/>
    </junctionGroup>"#,
    );
    let project = RoadProject::from_xodr("Group", xml.clone())?;
    let out = project.export_xodr()?;
    assert!(
        out.warnings
            .iter()
            .any(|w| w.contains("omitted unresolved controller binding missing"))
    );
    assert_eq!(project.layout().junctions[0].context.controllers.len(), 1);
    let back = parse_xodr(&out.xml)?;
    assert!(back.layout.junctions[0].context.controllers.is_empty());
    assert_eq!(
        back.layout.context.junction_groups[0].members[0],
        back.layout.junctions[0].id
    );
    assert_ne!(back.layout.junctions[0].id, "site");
    assert!(
        RoadProject::from_xodr(
            "Invalid",
            xml.replace("junction=\"site\"/>", "junction=\"lost\"/>")
        )
        .and_then(|x| x.compile())
        .is_err()
    );
    Ok(())
}

#[test]
fn retain_known_source_identifiers_and_report_unknown_extensions() -> Result<(), CoreError> {
    let source=SOURCE.replace("</header>",r#"<userData><vectorScene program="RoadRunner" version="1"/></userData></header>"#)
        .replace("</lane>",r#"<userData><vectorLane sOffset="0" laneId="A &amp; B" travelDir="forward"/></userData></lane>"#)
        .replace("</road>",r#"<userData code="viPartListRailML" value="1"><partRailML s="1" id="9"/><partRailML s="2" id="11"/></userData>
        <userData code="unknown"><foreign>unmapped data</foreign></userData>
        <userData/></road>"#);
    let p = RoadProject::from_xodr("Extensions", source)?;
    assert_eq!(p.source_only().unwrap()["userData"], 1);
    assert!(p.import_warnings()[0].contains("2 legacy extension blocks"));
    let saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let out = saved.export_xodr()?;
    let back = parse_xodr(&out.xml)?;
    assert!(back.warnings.is_empty());
    assert!(back.source_only.is_empty());
    let r = &back.layout.roads[0];
    assert_eq!(r.user_data[0].records.len(), 2);
    let lane = &r.lane_sections[0].right[0];
    assert_eq!(lane.user_data[0].records[0].attributes()["laneId"], "A & B");
    assert_eq!(back.layout.context.user_data, p.layout().context.user_data);
    Ok(())
}

#[test]
fn a_foreign_mount_follows_road_id_remapping_without_changing_the_controlled_lane()
-> Result<(), CoreError> {
    let source=SOURCE.replace(r#"<road id="1""#,r#"<road id="street""#)
        .replace("</signal>\n      <signal s=\"80\"",r#"<positionRoad roadId="support" s="6" t="2" zOffset="5" hOffset="0.2"/></signal>
      <signal s="80""#)
        .replace("<controller id=",r#"<road id="support" length="40" junction="-1">
        <planView><geometry s="0" x="100" y="20" hdg="0" length="40"><line/></geometry></planView>
        <lanes><laneSection s="0"><center><lane id="0" type="none"/></center>
        <right><lane id="-1" type="driving"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane></right></laneSection></lanes>
        </road><controller id="#);
    let p = RoadProject::from_xodr("Remote", source)?;
    let out = p.export_xodr()?;
    assert!(!out.xml.contains("roadId=\"support\""));
    for project in [p, RoadProject::from_xodr("Numeric", out.xml)?] {
        let net = project.compile()?.unwrap();
        let light = &net.signals[2];
        assert_eq!(light.position, Vec3::new(106., 22., 5.));
        assert_eq!(light.road_s, 60.);
        assert_eq!(light.lane_indices, [0]);
    }
    Ok(())
}

#[test]
fn legacy_lane_metadata_moves_to_legal_groups_and_stays_out_of_topology() -> Result<(), CoreError> {
    let source=SOURCE.replace(r#"<lane id="0" type="none"/>"#,r#"<lane id="0" type="none"><userData code="vectorLane"/></lane>"#)
    .replace("</laneSection>",r#"<userData code="vectorLaneSection"><vectorLaneSection><carriageway leftBoundary="0" rightBoundary="-1"/></vectorLaneSection></userData></laneSection>"#)
    .replace("</lane>\n        </right>",r#"<userData code="vectorLane"><vectorLane laneId="abc"><predecessor id="-42" virtual="true"/></vectorLane></userData></lane></right>"#);
    let parsed = parse_xodr(&source)?;
    assert!(
        parsed
            .warnings
            .iter()
            .any(|m| m.contains("center lane userData"))
    );
    assert!(parsed.source_only.is_empty());
    let p = RoadProject::from_xodr("Legacy", source)?;
    let json = serde_json::to_string(&p).unwrap();
    assert!(
        serde_json::from_str::<RoadProject>(
            &json.replace("predecessor\",\"attributes", "invalid\",\"attributes")
        )
        .is_err()
    );
    let saved: RoadProject = serde_json::from_str(&json).unwrap();
    let back = parse_xodr(&saved.export_xodr()?.xml)?;
    assert!(back.warnings.is_empty());
    let section = &back.layout.roads[0].lane_sections[0];
    assert_eq!(
        section.user_data[0].records[0].children()[0].tag(),
        "carriageway"
    );
    assert_eq!(section.center.as_ref().unwrap().user_data.len(), 1);
    assert_eq!(
        section.right[0].user_data[0].records[0].children()[0].attributes()["id"],
        "-42"
    );
    assert!(section.right[0].predecessors.is_empty());
    Ok(())
}

#[test]
fn explicit_rules_survive_catalog_edits_and_qualified_signs_stay_conditional()
-> Result<(), CoreError> {
    let xml = include_str!("fixtures/structures.xodr");
    let mut p = RoadProject::from_xodr("Rules", xml.into())?;
    let before = p.layout().clone();
    let net = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![
                edit("42", serde_json::json!({"value":40})),
                edit("43", serde_json::json!({"priority":"yield"})),
            ]),
        )?
        .unwrap();
    assert_eq!(
        net.signals[0].sign,
        Some(TrafficSign::SpeedLimit { mps: 40. * 0.44704 })
    );
    assert_eq!(net.signals[1].sign, Some(TrafficSign::Yield));
    assert_eq!(net.signals[4].sign, None);
    let out = p.export_xodr()?;
    assert!(out.xml.contains("priority type=\"yield\""));
    let edited = p.layout().clone();
    let mut expected = net.signals[4].conditional.unwrap();
    expected.sign = TrafficSign::SpeedLimit { mps: 65. * 0.44704 };
    let modified = p
        .transact(
            p.base(),
            ProjectAction::Apply(vec![edit("46", serde_json::json!({"value":65}))]),
        )?
        .unwrap();
    assert_eq!(modified.signals[4].sign, None);
    assert_eq!(modified.signals[4].conditional, Some(expected));
    let reopened = RoadProject::from_xodr("Rules", p.export_xodr()?.xml)?;
    assert_eq!(
        reopened.compile()?.unwrap().signals[4].conditional,
        Some(expected)
    );
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &edited);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &before);
    let foreign = RoadProject::from_xodr("Rules", xml.replace("country=\"DE\"", "country=\"XX\""))?;
    let net = foreign.compile()?.unwrap();
    assert_eq!(net.signals[1].sign, Some(TrafficSign::Stop));
    assert_eq!(
        net.signals[0].sign,
        Some(TrafficSign::SpeedLimit { mps: 30. * 0.44704 })
    );
    Ok(())
}

#[test]
fn board_faces_keep_local_offsets_links_and_display_areas() -> Result<(), CoreError> {
    let xml = include_str!("fixtures/structures.xodr");
    let p = RoadProject::from_xodr("Boards", xml.into())?;
    let output = p.export_xodr()?;
    assert!(output.xml.contains("<type>pedestrian</type>"));
    let restored = parse_xodr(&output.xml)?;
    assert!(restored.source_only.is_empty());
    assert!(
        restored
            .warnings
            .iter()
            .all(|w| !w.contains("compound rules"))
    );
    assert!(restored.warnings.iter().any(|w| w.contains("OpenCRG")));
    let panels = &restored.layout.roads[0].signals[5].details;
    assert_eq!(panels.boards[0].signs[1].v, Some(-0.5));
    assert_eq!(panels.boards[0].signs[0].signal.id, "48");
    assert_eq!(panels.message_boards[0].areas[0].index, Some(1));
    assert_eq!(
        panels.message_boards[0].links.dependencies[0].signal_id,
        "44"
    );
    assert_eq!(panels.message_boards[0].links.references[0].id, "line8");
    for bad in [
        xml.replace("sign id=\"48\"", "sign id=\"42\""),
        xml.replace("dependency id=\"44\"", "dependency id=\"404\""),
        xml.replace(
            "<displayArea index=\"1\"",
            "<displayArea index=\"1\"/><displayArea index=\"1\"",
        ),
    ] {
        assert!(
            RoadProject::from_xodr("Bad board", bad)
                .and_then(|p| p.compile())
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn edit_semantic_only_speed_and_weather_priority_without_adding_catalog_values()
-> Result<(), CoreError> {
    let xml = include_str!("fixtures/structures.xodr")
        .replace(r#"value="20" unit="mph" country="DE""#, r#"country="XX""#)
        .replacen(
            r#"<priority type="stop"/>"#,
            r#"<priority type="stop"/><supplementaryEnvironment type="snow"/>"#,
            1,
        );
    let mut p = RoadProject::from_xodr("Rules", xml)?;
    let before = p.layout().clone();
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![
            edit("46", serde_json::json!({"value":35})),
            edit("43", serde_json::json!({"priority":"yield"})),
        ]),
    )?;
    let out = RoadProject::from_xodr("Reopened", p.export_xodr()?.xml)?;
    let s = &out.layout().roads[0].signals[4];
    assert_eq!((s.value, s.unit.as_ref()), (None, None));
    let net = out.compile()?.unwrap();
    let speed = net.signals[4].conditional.unwrap();
    assert!(speed.rain && !speed.cars && speed.bicycles);
    assert_eq!(speed.sign, TrafficSign::SpeedLimit { mps: 35. * 0.44704 });
    let priority = net.signals[1].conditional.unwrap();
    assert!(priority.snow);
    assert_eq!(priority.sign, TrafficSign::Yield);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &before);
    Ok(())
}

#[test]
fn a_condition_without_an_executable_rule_is_reported_instead_of_asking_for_a_schedule()
-> Result<(), CoreError> {
    let xml = include_str!("fixtures/structures.xodr")
        .replace(
            r#"<speed type="maximum" value="20" unit="mph"/>"#,
            r#"<warning/>"#,
        )
        .replace(
            r#"<supplementaryEnvironment type="rain"/>"#,
            r#"<supplementaryTime type="time" value="1"/>"#,
        );
    let source = parse_xodr(&xml)?;
    assert!(
        source
            .warnings
            .iter()
            .any(|s| s.contains("signal 46: compound rules"))
    );
    assert!(
        !source
            .warnings
            .iter()
            .any(|s| s.contains("supply trial windows"))
    );
    Ok(())
}
