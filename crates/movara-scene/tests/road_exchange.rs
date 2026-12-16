use movara_core::{CoreError, parse_xodr};
use movara_scene::{BoundaryRole, LayoutEdit, ProjectAction, RoadProject, straight_street};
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
        assert!(
            edges
                .iter()
                .any(|e| matches!(&e.key.role, BoundaryRole::StripEdge{kind,..} if kind==expected))
        );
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
fn a_curb_shares_its_address_across_a_lane_drop() -> Result<(), CoreError> {
    let mut p = RoadProject::blank("Taper".into());
    let road = straight_street(1, [0., 0.], [240., 0.], true)?;
    let mut edits = vec![LayoutEdit::AddRoad {
        road: Box::new(road),
        index: None,
    }];
    let more:Vec<LayoutEdit>=serde_json::from_value(json!([
        {"kind":"street_lanes","id":"1","forward":2,"reverse":2},
        {"kind":"street_tapers","road":"1","lane":-2,"tapers":[{"wide":100.,"tip":140.,"mode":"inner"}]}
    ])).unwrap();
    edits.extend(more);
    p.transact(p.base(), ProjectAction::Apply(edits))?;
    let build = p.build()?;
    let curbs: Vec<_> = build
        .topology
        .boundaries
        .iter()
        .filter(|e| e.key.side < 0 && matches!(e.key.role, BoundaryRole::CarriagewayEdge { .. }))
        .collect();
    assert_eq!(curbs.len(), 3);
    assert_eq!(curbs[0].key, curbs[2].key);
    assert_eq!(curbs[0].marking, curbs[2].marking);
    assert_eq!(curbs[0].left.as_ref().unwrap().lane_id, -2);
    assert_eq!(curbs[2].left.as_ref().unwrap().lane_id, -1);
    assert_eq!(p.check_wuhan_tapers("1", 60)?[0].shortfall_m, Some(20.));
    assert_eq!(p.check_wuhan_tapers("1", 40)?[0].shortfall_m, Some(0.));
    assert_eq!(p.check_wuhan_tapers("1", 50)?[0].shortfall_m, None);
    assert!(p.export_xodr().unwrap_err().to_string().contains("taper"));
    Ok(())
}

#[test]
fn automatic_junction_exports_real_connectors_and_xml_attributes() -> Result<(), CoreError> {
    let name = "A & B <C> \"D\"\nE";
    let mut p = RoadProject::blank(name.into());
    let roads = [
        straight_street(1, [-100., 0.], [100., 0.], true)?,
        straight_street(2, [0., -100.], [0., 100.], true)?,
    ];
    p.transact(
        p.base(),
        ProjectAction::Apply(
            roads
                .into_iter()
                .map(|road| LayoutEdit::AddRoad {
                    road: Box::new(road),
                    index: None,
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
    assert!(back.layout.roads.len() > 4);
    Ok(())
}
