use movara_core::{CoreError, OpenWorldTraffic, RoadNetwork, TrafficFlowConfig};
use movara_scene::{JunctionControl, LayoutEdit, ProjectAction, RoadProject};

fn add(p: &mut RoadProject, a: [f64; 2], b: [f64; 2]) -> Result<RoadNetwork, CoreError> {
    let edit = p.draw_street(a, None, b, true, [1, 1])?;
    Ok(p.transact(p.base(), ProjectAction::Apply(vec![edit]))?
        .unwrap())
}

fn simple_xml() -> String {
    r#"<OpenDRIVE><header revMajor="1" revMinor="4"/>
 <road id="base" length="200" junction="-1">
 <planView><geometry s="0" x="-100" y="0" hdg="0" length="200"><line/></geometry></planView>
 <lanes><laneSection s="0"><left><lane id="1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></left>
 <center><lane id="0" type="none"><roadMark sOffset="0" type="broken" color="yellow" width="0.15"/><roadMark sOffset="135" type="solid" color="yellow" width="0.15"/></lane></center>
 <right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="12" unit="m/s"/><speed sOffset="135" max="9" unit="m/s"/></lane></right>
 </laneSection></lanes></road></OpenDRIVE>"#.into()
}

#[test]
fn branch_and_through_streets_preserve_imported_records() -> Result<(), CoreError> {
    for y in [0., 80.] {
        let mut p = RoadProject::from_xodr("Imported", simple_xml())?;
        let before = p.layout().clone();
        let net = add(&mut p, [0., -80.], [0., y])?;
        assert_eq!(net.junction_centers.len(), 1);
        assert_eq!(net.entry_lanes.len(), if y == 0. { 3 } else { 4 });
        assert_eq!(net.exit_lanes.len(), net.entry_lanes.len());
        assert_eq!(&p.layout().roads[0], &before.roads[0]);
        let layout = p.resolved_layout()?;
        let tail = layout.roads.iter().find(|r| r.id == "base@1").unwrap();
        let x = tail.geometries[0].x;
        let cross = &tail.lane_sections[0];
        assert_eq!(cross.right[0].speeds[0].mps, 12.);
        assert!((x + cross.right[0].speeds[1].s_offset - 35.).abs() < 1e-7);
        let paint = cross.center.as_ref().unwrap().road_marks.last().unwrap();
        assert_eq!(paint.kind, "solid");
        assert!((x + paint.s_offset - 35.).abs() < 1e-7);
        let id = layout.junctions[0].id.clone();
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::JunctionControl {
                id,
                control: Some(JunctionControl::AllStop),
            }]),
        )?;
        let mut saved: RoadProject =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(saved.compile()?.unwrap().junction_centers.len(), 1);
        for _ in 0..2 {
            saved.transact(saved.base(), ProjectAction::Undo)?;
        }
        assert_eq!(saved.layout(), &before);
    }
    Ok(())
}

#[test]
fn town10_branch_keeps_the_original_interchange_and_walks() -> Result<(), CoreError> {
    let mut p = RoadProject::import_xodr(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr"),
    )?;
    let old = p.compile()?.unwrap();
    let r = p.layout().roads.iter().find(|r| r.id == "1").unwrap();
    assert!(movara_scene::can_intersect_import(r));
    let a = r.eval_reference_line(32.)?;
    let point = [a.position.x, a.position.y];
    let end = [
        point[0] + a.heading.sin() * 75.,
        point[1] - a.heading.cos() * 75.,
    ];
    let net = add(&mut p, point, end)?;
    assert_eq!(net.junction_centers.len(), old.junction_centers.len() + 1);
    assert_eq!(net.entry_lanes.len(), old.entry_lanes.len() + 1);
    assert_eq!(net.exit_lanes.len(), old.exit_lanes.len() + 1);
    assert_eq!(net.crosswalks.len(), old.crosswalks.len() + 3);
    let tail = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "1@1" && l.key.lane_id == -1)
        .unwrap();
    assert!(!tail.successors.is_empty());
    let mut world = OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 18,
            target_pedestrian_count: Some(10),
            ..Default::default()
        },
        42,
    )?;
    for _ in 0..300 {
        world.step(0.02)?;
    }
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), old);
    Ok(())
}

#[test]
fn curved_import_preserves_width_corrections_at_both_ends_of_a_crossing() -> Result<(), CoreError> {
    let xml = simple_xml().replace("<line/>", r#"<arc curvature="0.002"/>"#);
    let mut p = RoadProject::from_xodr("Curve", xml)?;
    p.transact(
        p.base(),
        ProjectAction::Apply(vec![LayoutEdit::ImportedLaneWidths {
            road: "base".into(),
            section: 0,
            lane: -1,
            points: vec![[50., 4.5], [170., 3.]],
        }]),
    )?;
    let original = p.resolved_layout()?.roads[0].clone();
    let at = original.eval_reference_line(100.)?;
    let point = |d: f64| {
        [
            at.position.x + d * at.heading.sin(),
            at.position.y - d * at.heading.cos(),
        ]
    };
    let net = add(&mut p, point(-80.), point(80.))?;
    assert_eq!(net.junction_centers.len(), 1);
    let layout = p.resolved_layout()?;
    for id in ["base", "base@1"] {
        let part = layout.roads.iter().find(|r| r.id == id).unwrap();
        let first = part.geometries[0];
        let start = movara_scene::source_station(&original, first.x, first.y)?;
        for i in 0..=10 {
            let s = part.length * (i as f64 / 10.);
            let a = part.eval_lane_center(0, -1, s)?;
            let b = original.eval_lane_center(0, -1, s + start)?;
            assert!((a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 1e-6);
            assert!((a.width - b.width).abs() < 1e-6);
        }
    }
    Ok(())
}

#[test]
fn imported_objects_survive_and_prevent_destructive_cuts() -> Result<(), CoreError> {
    let xml=simple_xml().replace("</road>",r#"<objects><object id="keep" type="pole" zOffset="0" hdg="0" s="100" t="3" length="1" width="1" height="2"/></objects></road>"#);
    let mut p = RoadProject::from_xodr("Pole", xml)?;
    let before = p.clone();
    assert!(add(&mut p, [0., -60.], [0., 0.]).is_err());
    assert_eq!(p, before);
    add(&mut p, [-55., -60.], [-55., 0.])?;
    let layout = p.resolved_layout()?;
    let tail = layout.roads.iter().find(|r| r.id == "base@1").unwrap();
    let o = tail.objects.iter().find(|o| o.id == "keep").unwrap();
    assert!((o.s + tail.geometries[0].x).abs() < 1e-6);
    Ok(())
}

#[test]
fn split_approach_preserves_manual_paths_and_entry_permissions() -> Result<(), CoreError> {
    let mut p = RoadProject::import_xodr(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr"),
    )?;
    let net = p.compile()?.unwrap();
    let from = net
        .driving_lanes
        .iter()
        .find(|l| l.key.road_id == "6" && l.key.lane_id == -1)
        .unwrap();
    let via = net.driving_lanes[from.successors[0]].key.clone();
    let link = LayoutEdit::JunctionLinks {
        id: "23".into(),
        links: [movara_scene::StreetLink {
            from: "6".into(),
            lane: -1,
            to: "7".into(),
            target: -2,
            visits: [0; 2],
        }]
        .into(),
    };
    let restrict = LayoutEdit::ImportedTurn {
        id: "23".into(),
        from: from.key.clone(),
        via,
        allowed: false,
    };
    let before = p
        .transact(p.base(), ProjectAction::Apply(vec![link, restrict]))?
        .unwrap();
    let source = p.layout().roads.iter().find(|r| r.id == "6").unwrap();
    let pose = source.eval_reference_line(40.)?;
    let start = [pose.position.x, pose.position.y];
    let end = [
        start[0] + pose.heading.sin() * 30.,
        start[1] - pose.heading.cos() * 30.,
    ];
    let branch = p.draw_street(start, None, end, false, [1, 1])?;
    let net = p
        .transact(p.base(), ProjectAction::Apply(vec![branch]))?
        .unwrap();
    assert_eq!(net.crosswalks.len(), before.crosswalks.len());
    let check = |p: &RoadProject, net: &RoadNetwork| -> Result<(), CoreError> {
        let resolved = p.resolved_layout()?;
        let j = resolved.junctions.iter().find(|j| j.id == "23").unwrap();
        let source = p.layout().junctions.iter().find(|j| j.id == "23").unwrap();
        assert_eq!(source.blocked_entries.first().unwrap()[0].road_id, "6");
        assert_eq!(j.blocked_entries.first().unwrap()[0].road_id, "6@1");
        let paths = movara_scene::imported_movements(net, j, source)?;
        let m = paths.iter().find(|m| m.manual).unwrap();
        assert_eq!(net.driving_lanes[m.from].key.road_id, "6@1");
        assert_eq!(net.driving_lanes[m.from].successors, m.via);
        assert!(
            paths
                .iter()
                .any(|other| other.from == m.from && !other.allowed)
        );
        Ok(())
    };
    check(&p, &net)?;
    let mut saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    check(&saved, &saved.compile()?.unwrap())?;
    assert_eq!(p.transact(p.base(), ProjectAction::Undo)?.unwrap(), before);
    saved.transact(saved.base(), ProjectAction::Undo)?;
    let replay = saved.transact(saved.base(), ProjectAction::Redo)?.unwrap();
    check(&saved, &replay)?;
    Ok(())
}

#[test]
fn section_links_and_local_station_records_survive_a_new_junction() -> Result<(), CoreError> {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="4"/>
    <road id="base" length="200" junction="-1">
    <planView><geometry s="0" x="-100" y="0" hdg="0" length="200"><line/></geometry></planView>
    <lanes>
    <laneSection s="0"><center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving"><link><successor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="14" unit="m/s"/></lane></right></laneSection>
    <laneSection s="40"><center><lane id="0" type="none"><roadMark sOffset="0" type="broken" color="yellow" width="0.15"/><roadMark sOffset="95" type="solid" color="yellow" width="0.15"/></lane></center>
    <right><lane id="-1" type="driving"><link><predecessor id="-1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="12" unit="m/s"/><speed sOffset="95" max="9" unit="m/s"/></lane></right>
    </laneSection></lanes></road></OpenDRIVE>"#;
    for x in [-80., 0.] {
        let mut p = RoadProject::from_xodr("Sections", xml.to_owned())?;
        let source = p.layout().clone();
        add(&mut p, [x, -90.], [x, 90.])?;
        let build = p.build()?;
        let layout = build.resolved(&p)?;
        let index = layout.roads.iter().position(|r| r.id == "base@2").unwrap();
        let end = &layout.roads[index];
        let cross = &end.lane_sections[0];
        assert_eq!(cross.right[0].speeds[0].mps, 12.);
        let span = &build.spans["base@2"];
        assert_eq!(span.first_section, 1);
        let key = movara_core::LaneKey {
            opposite: false,
            road_id: end.id.clone(),
            section_index: 0,
            lane_id: -1,
        };
        let original = build.source_lane(&key);
        assert_eq!(original.road_id, "base");
        assert_eq!(original.section_index, 1);
        assert!((span.start + cross.right[0].speeds[1].s_offset - 135.).abs() < 1e-7);
        assert!(
            (span.start + cross.center.as_ref().unwrap().road_marks[1].s_offset - 135.).abs()
                < 1e-7
        );
        let i = usize::from(x < 0.);
        assert_eq!(
            layout.roads[i + 1].predecessor.as_ref().unwrap().element_id,
            layout.roads[i].id
        );
        assert_eq!(
            layout.roads[i].lane_sections[0].right[0]
                .successors
                .unique(),
            Some(-1)
        );
        assert_eq!(build.network.unwrap().entry_lanes.len(), 3);
        assert_eq!(p.layout().roads[0], source.roads[0]);
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.layout(), &source);
    }
    Ok(())
}

#[test]
fn a_branch_must_clear_the_whole_guard_rail_and_rebase_its_repeat() -> Result<(), CoreError> {
    let xml=simple_xml().replace("</road>",r#"<objects><object id="rail" type="barrier" zOffset="0" s="70" t="4">
    <repeat s="70" length="60" distance="0" tStart="4" tEnd="5" heightStart="1" heightEnd="1" zOffsetStart="0" zOffsetEnd="0"/>
    </object></objects></road>"#);
    let mut p = RoadProject::from_xodr("Guard rail", xml)?;
    let before = p.clone();
    assert!(add(&mut p, [0., -60.], [0., 0.]).is_err());
    assert_eq!(p, before);
    add(&mut p, [-65., -60.], [-65., 0.])?;
    let layout = p.resolved_layout()?;
    let tail = layout.roads.iter().find(|r| r.id == "base@1").unwrap();
    let rail = tail.objects.iter().find(|o| o.id == "rail").unwrap();
    assert_eq!(rail.s, rail.details.repeats[0].s);
    assert!((rail.s + tail.geometries[0].x + 30.).abs() < 1e-6);
    p.export_xodr()?;
    Ok(())
}

#[test]
fn station_interval_follows_the_retained_piece_or_rejects_a_cut() -> Result<(), CoreError> {
    let xml = simple_xml().replace(
        "</OpenDRIVE>",
        r#"<station name="Tram" id="12"><platform id="1">
      <segment roadId="base" sStart="80" sEnd="120" side="right"/>
    </platform></station></OpenDRIVE>"#,
    );
    let mut p = RoadProject::from_xodr("Platform", xml)?;
    let before = p.clone();
    let e = add(&mut p, [0., -60.], [0., 0.]).unwrap_err();
    assert!(e.to_string().contains("platform"), "{e}");
    assert_eq!(p, before);
    add(&mut p, [-65., -60.], [-65., 0.])?;
    let layout = p.resolved_layout()?;
    let seg = &layout.context.stations[0].platforms[0].segments[0];
    let tail = layout.roads.iter().find(|r| r.id == seg.road).unwrap();
    assert_eq!(tail.id, "base@1");
    assert!((seg.start + tail.geometries[0].x + 20.).abs() < 1e-6);
    assert!((seg.end - seg.start - 40.).abs() < 1e-6);
    p.export_xodr()?;
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), before.layout());
    Ok(())
}

#[test]
fn automatic_junction_cannot_sever_an_existing_switch_track() -> Result<(), CoreError> {
    let xml = simple_xml().replace(
        "</road>",
        r#"<railroad><switch id="one" position="straight" name="North">
      <mainTrack id="base" s="0" dir="+"/><sideTrack id="spur" s="0" dir="+"/>
    </switch></railroad></road>
    <road id="spur" length="40" junction="-1">
      <planView><geometry s="0" x="-100" y="0" hdg="1" length="40"><line/></geometry></planView>
      <lanes><laneSection s="0"><center><lane id="0" type="none"/></center>
        <right><lane id="-1" type="rail"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane></right>
      </laneSection></lanes><railroad/>
    </road>"#,
    );
    let mut p = RoadProject::from_xodr("Mixed", xml)?;
    let before = p.clone();
    let e = add(&mut p, [0., -60.], [0., 0.]).unwrap_err();
    assert!(e.to_string().contains("railroad switch"), "{e}");
    assert_eq!(p, before);
    Ok(())
}

#[test]
fn a_tunnel_and_surface_follow_the_retained_segment_without_duplication() -> Result<(), CoreError> {
    let xml=simple_xml().replace("</road>",r#"<objects><tunnel id="T1" s="80" length="60" type="standard" lighting="0.6" daylight="0.2"/></objects>
    <surface><CRG file="pavement.crg" sStart="75" sEnd="140" orientation="same" mode="attached" purpose="elevation" zScale="1.3"/></surface></road>"#);
    let mut p = RoadProject::from_xodr("Tunnel", xml)?;
    let before = p.clone();
    assert!(add(&mut p, [0., -60.], [0., 0.]).is_err());
    assert_eq!(p, before);
    add(&mut p, [-65., -60.], [-65., 0.])?;
    let layout = p.resolved_layout()?;
    let mut parts = layout.roads.iter().filter(|r| !r.infrastructure.is_empty());
    let tail = parts.next().unwrap();
    assert!(parts.next().is_none());
    assert_eq!(tail.id, "base@1");
    let shift = tail.geometries[0].x;
    assert!((tail.infrastructure.structures[0].s + shift + 20.).abs() < 1e-6);
    let surface = &tail.infrastructure.surfaces[0];
    assert!((surface.start + shift + 25.).abs() < 1e-6);
    assert!((surface.end + shift - 40.).abs() < 1e-6);
    p.export_xodr()?;
    Ok(())
}
