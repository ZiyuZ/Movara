use movara_core::{CoreError, RoadNetwork, parse_xodr};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

fn document(roads: &str) -> String {
    format!(r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>{roads}</OpenDRIVE>"#)
}

fn road(id: u32, x: u32, link: &str, contents: &str) -> String {
    format!(
        r#"<road id="{id}" length="120" junction="-1">{link}
        <planView><geometry s="0" x="{x}" y="0" hdg="0" length="120"><line/></geometry></planView>
        {contents}</road>"#
    )
}

fn lane(id: i32, width: u32, links: &str) -> String {
    format!(
        r#"<lane id="{id}" type="driving"><link>{links}</link>
        <width sOffset="0" a="{width}" b="0" c="0" d="0"/></lane>"#
    )
}

fn section(s: u32, lanes: &str) -> String {
    format!(
        r#"<laneSection s="{s}"><center><lane id="0" type="none"/></center>
        <right>{lanes}</right></laneSection>"#
    )
}

const PREV: &str = r#"<predecessor id="-1"/>"#;
const NEXT: &str = r#"<successor id="-1"/>"#;
const WORK_PREV: &str = r#"<predecessor id="-1" layer="temporary"/>"#;
const WORK_NEXT: &str = r#"<successor id="-1" layer="temporary"/>"#;

fn works() -> String {
    let first = section(0, &lane(-1, 4, &format!("{NEXT}{WORK_NEXT}")));
    let middle = section(40, &lane(-1, 4, &format!("{PREV}{NEXT}")));
    let last = section(80, &lane(-1, 4, &format!("{PREV}{WORK_PREV}")));
    let a = section(40, &lane(-1, 3, &format!("{PREV}{WORK_NEXT}")));
    let b = section(60, &lane(-1, 3, &format!("{WORK_PREV}{NEXT}")))
        .replace(r#"s="60""#, r#"s="60" length="20""#)
        .replace(r#"type="driving""#, r#"type="driving" roadWorks="true""#);
    let lanes = format!(
        r#"<lanes layer="permanent">{first}{middle}{last}</lanes>
        <lanes layer="temporary"><laneOffset s="40" a="-0.5" b="0" c="0" d="0"/>
        {a}{b}</lanes>"#
    );
    document(&road(1, 0, "", &lanes))
}

#[test]
fn work_zone_switches_twice_without_changing_the_authored_layers() -> Result<(), CoreError> {
    let project = RoadProject::from_xodr("Zone", works())?;
    let saved = serde_json::to_string(&project).unwrap();
    let p: RoadProject = serde_json::from_str(&saved).unwrap();
    assert_eq!(p.compile()?.unwrap().driving_lanes.len(), 3);
    let active = p.layout().with_temporary_lanes()?;
    let r = &active.roads[0];
    assert_eq!(r.lane_sections.len(), 4);
    assert!(r.lane_sections[2].right[0].road_works);
    assert_eq!(
        r.lane_offsets
            .iter()
            .map(|p| (p.s0, p.a))
            .collect::<Vec<_>>(),
        [(0., 0.), (40., -0.5), (80., 0.)]
    );
    let net = RoadNetwork::from_layout(&active, 2.5)?;
    for (a, b) in net
        .driving_lanes
        .iter()
        .zip(net.driving_lanes.iter().skip(1))
    {
        assert_eq!(a.successors, [b.index]);
    }
    let restored = parse_xodr(&p.export_xodr()?.xml)?.layout;
    assert_eq!(
        restored.roads[0].temporary_lanes,
        project.layout().roads[0].temporary_lanes
    );
    assert_eq!(
        restored.with_temporary_lanes()?.roads[0].lane_sections,
        r.lane_sections
    );
    assert_eq!(p.layout(), project.layout());
    Ok(())
}

#[test]
fn work_zone_checks_the_interior_of_each_width_polynomial() {
    // Both ends fit. At the middle of each span this lane is 5 m wide.
    let xml = works().replace(r#"a="3" b="0" c="0""#, r#"a="3" b="0.4" c="-0.02""#);
    let error = RoadProject::from_xodr("Outside", xml)
        .and_then(|p| p.compile())
        .unwrap_err();
    assert!(error.to_string().contains("extend outside"), "{error}");
    assert!(parse_xodr(&works().replace(r#"length="20""#, r#"length="70""#)).is_err());
    assert!(parse_xodr(&works().replace("temporary", "unknown")).is_err());
    assert!(parse_xodr(&works().replace(r#"revMinor="9""#, r#"revMinor="10""#)).is_err());
}

#[test]
fn positive_width_fork_and_merge_keep_all_successors_and_predecessors() -> Result<(), CoreError> {
    let a = section(0, &lane(-1, 6, &format!(r#"{NEXT}<successor id="-2"/>"#)));
    let mid = format!("{PREV}{NEXT}");
    let b = section(40, &(lane(-1, 3, &mid) + &lane(-2, 3, &mid)));
    let c = section(
        80,
        &lane(-1, 6, &format!(r#"{PREV}<predecessor id="-2"/>"#)),
    );
    let xml = document(&road(1, 0, "", &format!("<lanes>{a}{b}{c}</lanes>")));
    let p = RoadProject::from_xodr("Split", xml.clone())?;
    let restored = parse_xodr(&p.export_xodr()?.xml)?.layout;
    let net = RoadNetwork::from_layout(&restored, 2.5)?;
    assert_eq!(net.driving_lanes[0].successors.len(), 2);
    for &i in &net.driving_lanes[0].successors {
        assert_eq!(net.driving_lanes[i].successors, [3]);
    }
    assert_eq!(
        restored.roads[0].lane_sections[2].right[0]
            .predecessors
            .permanent,
        [-1, -2]
    );
    assert!(parse_xodr(&xml.replace(NEXT, &format!("{NEXT}{NEXT}"))).is_err());
    Ok(())
}

const DIRECT: &str = include_str!("fixtures/direct_fork.xodr");

#[test]
fn direct_junction_edits_gate_the_actual_exterior_pair() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Fork", DIRECT.into())?;
    let back = parse_xodr(&p.export_xodr()?.xml)?.layout;
    assert!(back.junctions[0].direct);
    assert_eq!(
        back.junctions[0].connections[0].lane_links[0].overlap_zone,
        Some(12.)
    );
    let build = p.build()?;
    let turns = &build.topology.imported["11"];
    assert_eq!(turns.len(), 2);
    assert!(turns.iter().all(|t| t.via.is_empty()));
    let lanes = &build.network.as_ref().unwrap().driving_lanes;
    let block = |i: usize| {
        ProjectAction::Apply(vec![LayoutEdit::ImportedTurn {
            id: "11".into(),
            from: lanes[turns[i].from].key.clone(),
            via: lanes[turns[i].to].key.clone(),
            allowed: false,
        }])
    };
    let net = p.transact(p.base(), block(0))?.unwrap();
    assert_eq!(net.driving_lanes[turns[0].from].successors, [turns[1].to]);
    assert_eq!(
        p.build()?.topology.imported["11"]
            .iter()
            .filter(|t| !t.allowed)
            .count(),
        1
    );
    assert!(p.transact(p.base(), block(1)).is_err());
    p.transact(p.base(), ProjectAction::Undo)?;
    assert!(p.build()?.topology.imported["11"].iter().all(|t| t.allowed));
    let wrong = DIRECT.replacen(r#"contactPoint="start""#, r#"contactPoint="end""#, 1);
    assert!(
        RoadProject::from_xodr("Wrong", wrong)
            .and_then(|p| p.compile())
            .is_err()
    );
    Ok(())
}

#[test]
fn curve_radius_and_inactive_roadside_records_survive_exchange() -> Result<(), CoreError> {
    let lanes = section(0, &lane(-1, 4, ""));
    let content = format!(
        r#"<lanes>{lanes}</lanes>
    <objects>
      <object type="trafficIsland" s="23" t="1" zOffset="0" id="4" temporary="true">
      <outlines><outline id="0"><curveLocal u="0" v="0" z="0" height="0.1" hdg="0" length="2">
        <arc curvature="0.25"/></curveLocal></outline></outlines></object>
      <object type="pole" s="42" t="1" zOffset="0" id="5" radius="0.1" invalidated="true"/>
      <object type="crosswalk" s="62" t="-2" zOffset="0" id="8" length="4" width="3" invalidated="true"/>
    </objects><signals>
      <signal id="6" s="30" t="-5" zOffset="0" dynamic="no" orientation="+" type="206" subtype="-1" country="DE" temporary="true"/>
      <signal id="7" s="48" t="-5" zOffset="0" dynamic="no" orientation="+" type="206" subtype="-1" country="DE" invalidated="true"/>
    </signals>"#
    );
    let p = RoadProject::from_xodr("Island", document(&road(1, 0, "", &content)))?;
    let back = parse_xodr(&p.export_xodr()?.xml)?.layout;
    let r = &back.roads[0];
    assert_eq!(r.objects, p.layout().roads[0].objects);
    assert!(r.objects[0].temporary && r.objects[1].invalidated);
    assert_eq!(r.objects[1].radius, Some(0.1));
    assert!(r.signals[0].temporary && r.signals[1].invalidated);
    let net = RoadNetwork::from_layout(&back, 2.5)?;
    assert_eq!(net.signals.len(), 1);
    assert!(net.crosswalks.is_empty());
    assert_eq!(net.signals[0].id, "6");
    Ok(())
}

#[test]
fn zero_length_paint_is_reported_but_a_short_last_stripe_is_kept() -> Result<(), CoreError> {
    let lane = lane(-1, 4, "").replace(
        "</lane>",
        r#"
    <roadMark sOffset="119.99" type="solid" color="white" width="0.15"/>
    <roadMark sOffset="120" type="broken" color="white" width="0.15"/></lane>"#,
    );
    let xml = document(&road(
        1,
        0,
        "",
        &format!("<lanes>{}</lanes>", section(0, &lane)),
    ));
    let p = RoadProject::from_xodr("Stripe", xml)?;
    assert_eq!(p.source_only().unwrap()["roadMark"], 1);
    assert_eq!(p.compile()?.unwrap().road_markings.len(), 1);
    let export = p.export_xodr()?;
    assert!(export.warnings.iter().any(|s| s.contains("<roadMark>")));
    let back = parse_xodr(&export.xml)?;
    assert!(!back.source_only.contains_key("roadMark"));
    let marks = &back.layout.roads[0].lane_sections[0].right[0].road_marks;
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].s_offset, 119.99);
    Ok(())
}
