use movara_core::{CoreError, parse_xodr};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

const OBJECTS: &str = r#"
<object id="barrier" s="25" t="2" zOffset="0" type="barrier" subtype="guardRail" dynamic="no" orientation="+" perpToRoad="true" pitch="0.05" roll="0.01" validLength="25">
  <repeat s="25" length="15" distance="0" tStart="2" tEnd="3" heightStart="1" heightEnd="2" zOffsetStart="0" zOffsetEnd="0.3" widthStart="0.5" widthEnd="0.7"/>
  <repeat s="40" length="10" distance="2" tStart="3" tEnd="3" heightStart="2" heightEnd="2" zOffsetStart="0.3" zOffsetEnd="0.3" radiusStart="0.2" radiusEnd="0.25" detachFromReferenceLine="false"/>
  <material surface="wood &amp; steel" friction="0.5" roughness="0.03"/>
  <validity fromLane="-1" toLane="-1"/>
  <userData code="materialSource" value="local"/>
</object>
<object id="parking" type="parkingSpace" s="75" t="3" zOffset="0">
  <outlines><outline id="42" closed="true" outer="true" fillType="concrete">
    <cornerLocal id="8" u="0" v="0" z="0" height="0"/>
    <cornerLocal id="5" u="3" v="0" z="0" height="0"/>
    <cornerLocal id="3" u="0" v="2" z="0" height="0"/>
    <markings><marking color="white" spaceLength="0" lineLength="1" startOffset="0" stopOffset="0">
      <cornerReference id="8"/><cornerReference id="5"/>
    </marking></markings>
  </outline></outlines>
  <parkingSpace access="residents" restrictions="permit"/>
  <borders><border width="0.2" type="curb" outlineId="42" useCompleteOutline="true"/></borders>
  <surface><CRG file="patch.crg" zScale="2" hideRoadSurfaceCRG="false"/></surface>
</object>
<object id="gantry" type="gantry" s="82" t="2" zOffset="0">
  <skeleton><polyline id="1">
    <vertexRoad id="1" s="82" t="2" dz="0" intersectionPoint="true" radius="0.2"/>
    <vertexRoad id="2" s="82" t="2" dz="4"/>
  </polyline></skeleton>
</object>
"#;

fn input(objects: &str) -> String {
    include_str!("fixtures/signals.xodr").replace("</objects>", &format!("{objects}</objects>"))
}

#[test]
fn source_attachments_and_outline_references_round_trip() -> Result<(), CoreError> {
    let p = RoadProject::from_xodr("Objects", input(OBJECTS))?;
    let saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let objects = &saved.layout().roads[0].objects;
    let rail = &objects[2];
    assert_eq!(rail.attachment_span(), (25., 50.));
    assert_eq!(rail.details.repeats[1].radius, [Some(0.2), Some(0.25)]);
    assert_eq!(rail.details.repeats[0].distance, 0.);
    assert_eq!(
        rail.details.materials[0].surface.as_deref(),
        Some("wood & steel")
    );
    assert_eq!(rail.details.validity, [(-1, -1)]);
    assert_eq!(rail.details.perpendicular, Some(true));
    assert_eq!(rail.details.user_data[0].code, "materialSource");
    let parking = &objects[3];
    assert_eq!(parking.outlines[0].id, Some(42));
    assert_eq!(parking.outlines[0].markings[0].corners, [8, 5]);
    assert_eq!(parking.details.borders[0].outline_id, 42);
    assert_eq!(
        parking.details.parking.as_ref().unwrap().access,
        "residents"
    );
    assert_eq!(
        parking.details.surface.as_ref().unwrap().file.as_deref(),
        Some("patch.crg")
    );
    assert_eq!(
        objects[4].details.skeleton[0].vertices[0].intersection,
        Some(true)
    );
    let out = saved.export_xodr()?;
    let back = parse_xodr(&out.xml)?;
    assert!(back.source_only.is_empty());
    assert_eq!(back.layout.roads[0].objects, *objects);
    Ok(())
}

#[test]
fn missing_corners_and_invalid_repeat_extents_are_rejected() {
    for invalid in [
        OBJECTS.replace("outlineId=\"42\"", "outlineId=\"43\""),
        OBJECTS.replace("cornerReference id=\"5\"", "cornerReference id=\"16\""),
        OBJECTS.replace("length=\"15\"", "length=\"115\""),
        OBJECTS.replace("distance=\"2\"", "distance=\"-2\""),
    ] {
        let e = RoadProject::from_xodr("Invalid", input(&invalid))
            .and_then(|p| p.compile())
            .unwrap_err();
        assert!(e.to_string().contains("object"), "{e}");
    }
}

#[test]
fn moving_a_repeat_anchor_alone_is_not_a_valid_placement_change() -> Result<(), CoreError> {
    let xml = OBJECTS.replace("type=\"barrier\"", "type=\"roadMark\" name=\"StopLine\"");
    let mut p = RoadProject::from_xodr("Repeat", input(&xml))?;
    let old = p.clone();
    let edit: LayoutEdit = serde_json::from_value(
        serde_json::json!({"kind":"road_object","road":"1","id":"barrier","set":{"s":12}}),
    )
    .unwrap();
    assert!(
        p.transact(p.base(), ProjectAction::Apply(vec![edit]))
            .is_err()
    );
    assert_eq!(p, old);
    Ok(())
}

#[test]
fn bridges_tunnels_and_surface_references_round_trip_without_extra_objects() -> Result<(), CoreError>
{
    let xml = include_str!("fixtures/structures.xodr");
    let p = RoadProject::from_xodr("Structures", xml.to_owned())?;
    let r = &p.layout().roads[0];
    assert_eq!(r.objects.len(), 2);
    assert_eq!(r.infrastructure.references[0].validity, [(-1, -1)]);
    assert_eq!(
        r.infrastructure.structures[0].name.as_deref(),
        Some("West & East")
    );
    assert_eq!(r.infrastructure.structures[1].validity, [(-1, -1)]);
    assert_eq!(
        r.infrastructure.surfaces[1].purpose.as_deref(),
        Some("friction")
    );
    let out = p.export_xodr()?;
    let back = RoadProject::from_xodr("Back", out.xml)?;
    assert_eq!(r.infrastructure, back.layout().roads[0].infrastructure);
    for bad in [
        xml.replace(
            "objectReference id=\"line8\"",
            "objectReference id=\"absent\"",
        ),
        xml.replace("lighting=\"0.6\"", "lighting=\"1.1\""),
        xml.replace("sEnd=\"70\"", "sEnd=\"112\""),
        xml.replace("length=\"15\"", "length=\"100\""),
    ] {
        assert!(
            RoadProject::from_xodr("Bad", bad)
                .and_then(|p| p.compile())
                .is_err()
        );
    }
    Ok(())
}
