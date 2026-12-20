mod opendrive19 {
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
        let active = p.resolved_layout()?.with_temporary_lanes()?;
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
    fn positive_width_fork_and_merge_keep_all_successors_and_predecessors() -> Result<(), CoreError>
    {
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
        assert_eq!(net.view.signals.len(), 1);
        assert!(net.view.crosswalks.is_empty());
        assert_eq!(net.view.signals[0].id, "6");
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
        assert_eq!(p.compile()?.unwrap().view.road_markings.len(), 1);
        let export = p.export_xodr()?;
        assert!(export.warnings.iter().any(|s| s.contains("<roadMark>")));
        let back = parse_xodr(&export.xml)?;
        assert!(!back.source_only.contains_key("roadMark"));
        let marks = &back.layout.roads[0].lane_sections[0].right[0].road_marks;
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].s_offset, 119.99);
        Ok(())
    }
}

mod opendrive_geometry {
    use movara_core::{CoreError, parse_xodr};
    use movara_scene::RoadProject;

    const LANES: &str = r#"<lanes><laneSection s="0"><center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/>
    </lane></right></laneSection></lanes>"#;

    fn single(length: f64, primitive: &str) -> String {
        format!(
            r#"<OpenDRIVE><header revMajor="1" revMinor="5"/>
    <road id="1" length="{length}" junction="-1">
    <planView><geometry s="0" x="12" y="-3" hdg="0.5" length="{length}">
    {primitive}</geometry></planView>{LANES}</road></OpenDRIVE>"#
        )
    }

    #[test]
    fn legacy_poly3_respects_arc_station_and_rotated_origin() -> Result<(), CoreError> {
        // v(u) = u² / 40. The analytic arc length is an independent reference.
        let arc = |u: f64| 0.5 * u * (u / 20.).hypot(1.) + 10. * (u / 20.).asinh();
        let src = single(arc(50.), r#"<poly3 a="0" b="0" c="0.025" d="0"/>"#);
        let p = RoadProject::from_xodr("Curve", src)?;
        let export = p.export_xodr()?;
        assert!(!export.xml.contains("<poly3"));
        assert!(export.xml.contains("<paramPoly3"));
        let restored = parse_xodr(&export.xml)?.layout;
        let road = &restored.roads[0];
        assert_eq!(road.geometries, p.layout().roads[0].geometries);
        let (sin, cos) = 0.5_f64.sin_cos();
        for n in 0..=500 {
            let u = n as f64 / 10.;
            let v = u * u / 40.;
            let sample = road.eval_reference_line(arc(u))?;
            let dx = sample.position.x - (12. + u * cos - v * sin);
            let dy = sample.position.y - (-3. + u * sin + v * cos);
            assert!(dx.hypot(dy) < 0.0001);
            assert!((sample.heading - (0.5 + (u / 20.).atan())).abs() < 5e-6);
            assert!((sample.curvature - 0.05 / (u / 20.).hypot(1.).powi(3)).abs() < 3e-7);
        }
        Ok(())
    }

    #[test]
    fn nonzero_legacy_offsets_and_tangents_keep_the_exact_cubic_locus() -> Result<(), CoreError> {
        let src = single(50., r#"<poly3 a="2" b="0.3" c="-0.015" d="0.0002"/>"#);
        let project = RoadProject::from_xodr("Inflection", src)?;
        let layout = parse_xodr(&project.export_xodr()?.xml)?.layout;
        let road = &layout.roads[0];
        let (sin, cos) = 0.5_f64.sin_cos();
        for n in 0..=100 {
            let p = road.eval_reference_line(n as f64 / 2.)?;
            let (x, y) = (p.position.x - 12., p.position.y + 3.);
            let (u, v) = (x * cos + y * sin, y * cos - x * sin);
            assert!((v - (2. + u * (0.3 + u * (-0.015 + u * 0.0002)))).abs() < 1e-10);
            assert!((p.heading - (0.5 + (0.3 - 0.03 * u + 0.0006 * u * u).atan())).abs() < 1e-10);
        }
        Ok(())
    }

    #[test]
    fn edited_spline_round_trips_and_reset_restores_the_original_primitive() -> Result<(), CoreError>
    {
        use movara_scene::{LayoutEdit, ProjectAction};
        let mut p = RoadProject::from_xodr("Line", single(80., "<line/>"))?;
        let change = |dy| {
            ProjectAction::Apply(vec![LayoutEdit::MoveReferencePoint {
                id: "1".into(),
                index: 0,
                offset: [0., dy],
            }])
        };
        p.transact(p.base(), change(1.))?;
        let xml = p.export_xodr()?.xml;
        assert!(xml.contains("<paramPoly3"));
        let copy = RoadProject::from_xodr("Edited", xml)?;
        for i in 0..=80 {
            let a = p.layout().roads[0].eval_reference_line(i as f64)?;
            let b = copy.layout().roads[0].eval_reference_line(i as f64)?;
            assert!((a.position.x - b.position.x).hypot(a.position.y - b.position.y) < 1e-7);
        }
        p.transact(p.base(), change(0.))?;
        assert!(p.export_xodr()?.xml.contains("<line"));
        Ok(())
    }
}

mod object_exchange {
    use movara_core::{CoreError, parse_xodr};
    use movara_scene::RoadProject;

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

    fn bridges_tunnels_and_surface_references_round_trip_without_extra_objects()
    -> Result<(), CoreError> {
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
}

mod road_exchange {
    use movara_core::{CoreError, parse_xodr};
    use movara_scene::{BoundaryRole, LayoutEdit, ProjectAction, RoadProject};
    use serde_json::json;
    const BORDER: &str = r#"<OpenDRIVE>
<header revMajor="1" revMinor="8" name="West &amp; East"><geoReference><![CDATA[+proj=tmerc +lat_0=0]]></geoReference></header>
<road name="A" id="1" length="100" junction="-1">
<planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
<lanes><laneSection s="0"><left>
<lane id="1" type="median"><border sOffset="0" a="1" b="0" c="0" d="0"/></lane>
<lane id="2" type="biking"><border sOffset="0" a="3" b="0" c="0" d="0"/></lane>
</left><center><lane id="0"/></center><right>
<lane id="-2" type="driving"><border sOffset="0" a="-6" b="0" c="-0.0001" d="0"/>
<border sOffset="40" a="-6.16" b="-0.008" c="0" d="0"/></lane>
<lane id="-1" type="driving"><border sOffset="0" a="-3" b="0" c="0" d="-0.000001"/>
<border sOffset="20" a="-3.008" b="-0.0012" c="0" d="0"/></lane>
</right></laneSection></lanes></road></OpenDRIVE>"#;

    #[test]
    fn independent_border_knots_and_strip_roles_survive_exchange() -> Result<(), CoreError> {
        let mut p = RoadProject::from_xodr("sample", BORDER.into())?;
        assert!(!p.source_only().unwrap().contains_key("border"));
        let section = &p.layout().roads[0].lane_sections[0];
        assert_eq!(section.left[1].widths[0].a, 2.);
        let outer = &section.right[1].widths;
        assert_eq!(outer.len(), 3);
        for s in [0_f64, 10., 20., 30., 40., 60., 99.] {
            let t1 = if s < 20. {
                3. + 1e-6 * s.powi(3)
            } else {
                3.008 + 0.0012 * (s - 20.)
            };
            let t2 = if s < 40. {
                6. + 0.0001 * s * s
            } else {
                6.16 + 0.008 * (s - 40.)
            };
            let width = outer.iter().rev().find(|p| p.s0 <= s).unwrap().eval(s);
            assert!((width + t1 - t2).abs() < 1e-10);
        }
        let edits = json!([{"kind":"lane_speeds","road":"1","section":0,"lane":-1,"speeds":[{"s_offset":0,"mps":9.5}]}]);
        p.transact(
            p.base(),
            ProjectAction::Apply(serde_json::from_value(edits).unwrap()),
        )?;
        let build = p.build()?;
        let edges = &build.topology.boundaries;
        assert_eq!(edges.len(), 5);
        for expected in ["median", "biking"] {
            assert!(edges.iter().any(
                |e| matches!(&e.key.role, BoundaryRole::StripEdge{kind,..} if kind==expected)
            ));
        }
        let shared = edges
            .iter()
            .find(|e| matches!(e.key.role, BoundaryRole::Divider { .. }))
            .unwrap();
        assert_eq!(shared.left.as_ref().unwrap().lane_id, -1);
        assert_eq!(shared.right.as_ref().unwrap().lane_id, -2);
        let exported = p.export_xodr()?;
        assert!(exported.xml.contains("+proj=tmerc"));
        assert!(!exported.xml.contains("<border"));
        let back = parse_xodr(&exported.xml)?;
        assert_eq!(back.layout.name, "West & East");
        assert_eq!(
            back.layout.roads[0].lane_sections[0].right[0].speeds[0].mps,
            9.5
        );
        assert_eq!(
            &back.layout.roads[0].lane_sections[0].right[1].widths,
            &p.layout().roads[0].lane_sections[0].right[1].widths
        );
        Ok(())
    }
    #[test]
    fn reject_conflicting_border_sources() {
        for bad in [
            BORDER.replace(r#"a="-6" b="0" c="-0.0001""#, r#"a="-4" b="3" c="-1""#),
            BORDER.replace(
                "<lanes>",
                r#"<lanes><laneOffset s="0" a="1" b="0" c="0" d="0"/>"#,
            ),
            BORDER.replace(r#"a="-6""#, r#"a="-1""#),
            BORDER.replacen("<border", "<width", 1),
        ] {
            assert!(parse_xodr(&bad).is_err());
        }
    }

    #[test]
    fn automatic_junction_exports_real_connectors_and_xml_attributes() -> Result<(), CoreError> {
        let name = "A & B <C> \"D\"\nE";
        let mut p = RoadProject::blank(name.into());
        let roads = [([-100., 0.], [100., 0.]), ([0., -100.], [0., 100.])];
        p.transact(
            p.base(),
            ProjectAction::Apply(
                roads
                    .into_iter()
                    .map(|(start, end)| LayoutEdit::DrawRoad {
                        start,
                        through: None,
                        end,
                        crossing: true,
                        counts: [1, 1],
                        target: None,
                    })
                    .collect(),
            ),
        )?;
        let back = parse_xodr(&p.export_xodr()?.xml)?;
        assert_eq!(back.layout.name, name);
        assert_eq!(back.layout.junctions.len(), 1);
        assert!(
            back.layout
                .roads
                .iter()
                .all(|r| r.id.parse::<u32>().is_ok())
        );
        assert!(back.layout.junctions[0].id.parse::<u32>().is_ok());
        assert!(!back.layout.junctions[0].connections.is_empty());
        for turn in &back.layout.junctions[0].connections {
            assert!(!turn.lane_links.is_empty());
            assert!(
                back.layout
                    .roads
                    .iter()
                    .any(|road| road.id == turn.connecting_road)
            );
        }
        Ok(())
    }
}

#[test]
fn closing_one_branch_preserves_the_other_through_undo() {
    use movara_scene::{LayoutEdit, ProjectAction, RoadProject};
    let mut project =
        RoadProject::from_xodr("Fork", include_str!("fixtures/connector_fork.xodr").into())
            .unwrap();
    let original = project.compile().unwrap().unwrap();
    let movements = |project: &RoadProject, net: &movara_core::RoadNetwork| {
        let j = &project.layout().junctions[0];
        movara_scene::imported_movements(net, j, j).unwrap()
    };
    let choices = movements(&project, &original);
    let [a, b] = choices[0].gate;
    let close = LayoutEdit::ImportedTurn {
        id: "J".into(),
        from: original.driving_lanes[a].key.clone(),
        via: original.driving_lanes[b].key.clone(),
        allowed: false,
    };
    let changed = project
        .transact(project.base(), ProjectAction::Apply(vec![close]))
        .unwrap()
        .unwrap();
    let updated = movements(&project, &changed);
    assert!(updated.iter().any(|m| m.gate == [a, b] && !m.allowed));
    assert!(updated.iter().any(|m| m.gate != [a, b] && m.allowed));
    assert!(!changed.driving_lanes[a].successors.contains(&b));
    let restored = project
        .transact(project.base(), ProjectAction::Undo)
        .unwrap()
        .unwrap();
    assert_eq!(original, restored);
}
