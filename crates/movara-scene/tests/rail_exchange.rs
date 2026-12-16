use movara_core::{CoreError, parse_xodr};
use movara_scene::RoadProject;

fn rail_map() -> String {
    let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>"#);
    for (id, y, sw) in [
        (
            "north",
            10.,
            r#"<switch id="swA" name="A" position="dynamic">
          <mainTrack id="north" s="5" dir="+"/><sideTrack id="spur" s="0" dir="+"/><partner id="swB" name="B"/>
        </switch>"#,
        ),
        (
            "south",
            0.,
            r#"<switch id="swB" name="B" position="dynamic">
          <mainTrack id="south" s="15" dir="-"/><sideTrack id="spur" s="20" dir="-"/><partner id="swA"/>
        </switch>"#,
        ),
        ("spur", 5., ""),
    ] {
        xml.push_str(&format!(r#"<road id="{id}" length="20" junction="-1">
        <planView><geometry s="0" x="0" y="{y}" hdg="0" length="20"><line/></geometry></planView>
        <lanes><laneSection s="0"><center><lane id="0" type="none"/></center>
          <right><lane id="-1" type="rail"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane></right>
        </laneSection></lanes>
        <railroad>{sw}</railroad>
        </road>"#));
    }
    xml.push_str(
        r#"<station name="One" id="A" type="large"><platform name="West" id="A1">
    <segment roadId="north" sStart="0" sEnd="10" side="left"/>
    <segment roadId="south" sStart="10" sEnd="20" side="right"/>
    </platform></station></OpenDRIVE>"#,
    );
    xml
}

#[test]
fn railway_partners_and_platforms_follow_road_id_projection() -> Result<(), CoreError> {
    let p = RoadProject::from_xodr("Rail", rail_map())?;
    let saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert!(saved.source_only().unwrap().is_empty());
    let out = saved.export_xodr()?;
    let layout = parse_xodr(&out.xml)?.layout;
    let roads = &layout.roads;
    let switches = |i: usize| &roads[i].railroad.as_ref().unwrap().switches;
    assert!(switches(2).is_empty());
    assert_eq!(switches(0)[0].main.road, roads[0].id);
    assert_ne!(roads[0].id, "north");
    assert_eq!(switches(0)[0].side.road, roads[2].id);
    assert_eq!(switches(1)[0].side.road, roads[2].id);
    assert!(!switches(1)[0].side.forward);
    assert_eq!(switches(0)[0].partner.as_ref().unwrap().id, "swB");
    let segs = &layout.context.stations[0].platforms[0].segments;
    assert_eq!(segs[0].road, roads[0].id);
    assert_eq!(segs[1].road, roads[1].id);
    assert!(segs[0].left && !segs[1].left);
    Ok(())
}

#[test]
fn unresolved_or_contradictory_railway_links_are_rejected() {
    for (source, reason) in [
        (
            rail_map().replace("partner id=\"swB\"", "partner id=\"missing\""),
            "missing partner",
        ),
        (
            rail_map().replacen("sideTrack id=\"spur\"", "sideTrack id=\"north\"", 1),
            "side track",
        ),
        (
            rail_map().replace("mainTrack id=\"north\"", "mainTrack id=\"unknown\""),
            "invalid track",
        ),
        (rail_map().replace("sEnd=\"10\"", "sEnd=\"21\""), "platform"),
        (
            rail_map().replace("roadId=\"north\"", "roadId=\"unknown\""),
            "platform",
        ),
        (
            rail_map().replace("dir=\"-\"", "dir=\"none\""),
            "track direction",
        ),
    ] {
        let e = RoadProject::from_xodr("Broken", source)
            .and_then(|p| p.compile())
            .unwrap_err();
        assert!(e.to_string().contains(reason), "{e}");
    }
}
