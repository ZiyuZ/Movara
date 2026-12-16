//! Physical lane IDs remain unchanged when a direction or contact changes.
use movara_core::{ContactPoint, CoreError, LaneDirection};
use movara_scene::{LaneLocation, RoadProject};

fn lane(id: i32, kind: &str, dir: &str, links: &str) -> String {
    let attr = if dir.is_empty() {
        String::new()
    } else {
        format!(r#" direction="{dir}""#)
    };
    format!(
        r#"<lane id="{id}" type="{kind}"{attr}><link>{links}</link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>"#
    )
}

fn road(id: i32, x: f64, junction: i32, links: &str, left: &str, right: &str) -> String {
    format!(
        r#"<road id="{id}" length="20" junction="{junction}" rule="RHT">
        <link>{links}</link>
        <planView><geometry s="0" x="{x}" y="0" length="20" hdg="0"><line/></geometry></planView>
        <lanes><laneSection s="0"><left>{left}</left><center><lane id="0" type="driving"/></center>
        <right>{right}</right></laneSection></lanes></road>"#
    )
}

fn project(body: String) -> Result<RoadProject, CoreError> {
    RoadProject::from_xodr(
        "Directions",
        format!(r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>{body}</OpenDRIVE>"#),
    )
}

const BEFORE: &str = r#"<predecessor elementType="junction" elementId="9"/>"#;
const AFTER: &str = r#"<successor elementType="junction" elementId="9"/>"#;

#[test]
fn primary_reversal_and_shared_pavement_bind_signals_by_traversal() -> Result<(), CoreError> {
    let both = lane(-1, "driving", "both", "");
    let reversed = lane(-2, "driving", "reversed", "");
    let xml=road(1,0.,-1,"","",&(both+&reversed)).replace("</road>",r#"<signals><signal id="S" s="4" t="0" zOffset="1" dynamic="no" type="123" orientation="-"/></signals></road>"#);
    let p = project(xml.clone())?;
    let copy = RoadProject::from_xodr("again", p.export_xodr()?.xml)?;
    assert_eq!(
        copy.layout().roads[0].lane_sections[0].right[1].direction,
        Some(LaneDirection::Reversed)
    );
    let build = copy.build()?;
    let net = build.network.as_ref().unwrap();
    assert_eq!(net.signals[0].lane_indices, [1, 2]);
    assert_eq!(net.road_surfaces.len(), 2);
    assert_eq!(build.topology.boundaries.len(), 3);
    assert_eq!(net.driving_lanes.len(), 3);
    let d = &net.driving_lanes;
    assert!(!d[0].key.opposite && d[1].key.opposite && !d[2].key.opposite);
    assert_eq!(d[0].road_s_direction, 1.);
    assert_eq!(d[1].road_s_direction, -1.);
    assert_eq!(d[2].road_s_direction, -1.);
    assert_eq!(
        d[1].polyline.iter().rev().copied().collect::<Vec<_>>(),
        d[0].polyline
    );
    assert!(
        copy.layout().roads[0]
            .eval_lane_center(0, -2, 10.)?
            .heading
            .cos()
            < -0.999
    );
    assert!(project(xml.replace("reversed", "reverse")).is_err());
    Ok(())
}

fn shared_junction() -> String {
    let both = lane(-1, "driving", "both", "");
    let connector = lane(
        -1,
        "driving",
        "both",
        r#"<predecessor id="-1"/><successor id="-1"/>"#,
    );
    let back = r#"<predecessor elementType="road" elementId="1" contactPoint="end"/><successor elementType="road" elementId="2" contactPoint="start"/>"#;
    road(1, -20., -1, AFTER, "", &both)
        + &road(2, 20., -1, BEFORE, "", &both)
        + &road(3, 0., 9, back, "", &connector)
        + r#"<junction id="9"><connection id="1" incomingRoad="1" connectingRoad="3" contactPoint="start"><laneLink from="-1" to="-1"/></connection>
        <connection id="2" incomingRoad="2" connectingRoad="3" contactPoint="end"><laneLink from="-1" to="-1"/></connection></junction>"#
}

#[test]
fn bidirectional_connector_has_two_distinct_routes_and_no_implicit_reverse_turn()
-> Result<(), CoreError> {
    let p = project(shared_junction())?;
    let copy = RoadProject::from_xodr("again", p.export_xodr()?.xml)?;
    let b = copy.build()?;
    let d = &b.network.as_ref().unwrap().driving_lanes;
    assert_eq!(b.topology.imported["9"].len(), 2);
    let at = |index: usize| LaneLocation {
        key: d[index].key.clone(),
        station: 10.,
    };
    assert_eq!(b.motor_path(&at(0), &at(2))?, Some(vec![0, 4, 2]));
    assert_eq!(b.motor_path(&at(3), &at(1))?, Some(vec![3, 5, 1]));
    assert_eq!(b.motor_path(&at(0), &at(1))?, None);
    let xml=shared_junction().replace(r#"<connection id="2" incomingRoad="2" connectingRoad="3" contactPoint="end"><laneLink from="-1" to="-1"/></connection>"#,"");
    let one = project(xml)?.build()?;
    assert_eq!(one.topology.imported["9"].len(), 1);
    assert!(one.network.unwrap().driving_lanes[3].successors.is_empty());
    Ok(())
}

#[test]
fn only_an_unambiguous_reciprocal_contact_can_fill_a_gap() -> Result<(), CoreError> {
    let xml = shared_junction().replace(r#"elementId="1" contactPoint="end""#, r#"elementId="1""#);
    let p = project(xml.clone())?;
    assert_eq!(p.import_warnings().len(), 1);
    assert_eq!(
        p.layout().roads[2]
            .predecessor
            .as_ref()
            .unwrap()
            .contact_point,
        Some(ContactPoint::End)
    );
    let copy = RoadProject::from_xodr("again", p.export_xodr()?.xml)?;
    assert!(copy.import_warnings().is_empty());
    assert!(project(xml.replace(AFTER, &(BEFORE.to_string() + AFTER))).is_err());
    Ok(())
}

#[test]
fn direct_ramp_repairs_require_independent_lane_link_and_coincident_endpoints()
-> Result<(), CoreError> {
    let src =
        lane(-1, "exit", "standard", r#"<successor id="-1"/>"#) + &lane(-2, "shoulder", "", "");
    let dst = lane(-1, "offRamp", "", "");
    let xml = road(1, -20., -1, AFTER, "", &src)
        + &road(2, 0., -1, BEFORE, "", &dst)
        + r#"<junction id="9" type="direct"><connection id="1" incomingRoad="1" linkedRoad="2" contactPoint="start"><laneLink from="-1" to="1"/><laneLink from="-2" to="-4"/></connection></junction>"#;
    let p = project(xml.clone())?;
    assert_eq!(p.import_warnings().len(), 2);
    let copy = RoadProject::from_xodr("again", p.export_xodr()?.xml)?;
    assert!(copy.import_warnings().is_empty());
    let n = copy.compile()?.unwrap();
    assert_eq!(n.driving_lanes.len(), 2);
    assert_eq!(n.driving_lanes[0].successors, [1]);
    assert_eq!(n.driving_lanes[1].predecessors, [0]);
    for wrong in [
        xml.replace(r#"<successor id="-1"/>"#, ""),
        xml.replace(r#"x="-20""#, r#"x="-19""#),
        xml.replace(r#"to="1""#, r#"to="3""#),
    ] {
        assert!(project(wrong)?.compile().is_err());
    }
    Ok(())
}

#[test]
fn inverted_lht_arm_requires_all_incoming_and_outgoing_tangents() -> Result<(), CoreError> {
    let left = lane(1, "driving", "", "");
    let right = lane(-1, "driving", "", "");
    let f = lane(
        1,
        "driving",
        "",
        r#"<predecessor id="-1"/><successor id="1"/>"#,
    );
    let b = lane(
        1,
        "driving",
        "",
        r#"<predecessor id="-1"/><successor id="-1"/>"#,
    );
    let back = r#"<predecessor elementType="road" elementId="1" contactPoint="start"/><successor elementType="road" elementId="2" contactPoint="start"/>"#;
    let reverse = r#"<predecessor elementType="road" elementId="2" contactPoint="start"/><successor elementType="road" elementId="1" contactPoint="start"/>"#;
    let xml = road(1, -20., -1, BEFORE, &left, &right)
        + &road(2, 20., -1, BEFORE, &left, &right)
        + &road(3, 0., 9, back, &f, "")
        + &road(4, 20., 9, reverse, &b, "").replace(r#"hdg="0""#, r#"hdg="3.141592653589793""#)
        + r#"<junction id="9"><connection id="1" incomingRoad="1" connectingRoad="3" contactPoint="start"><laneLink from="-1" to="1"/></connection>
        <connection id="2" incomingRoad="2" connectingRoad="4" contactPoint="start"><laneLink from="-1" to="1"/></connection></junction>"#;
    let xml = xml.replace("RHT", "LHT");
    let p = project(xml.clone())?;
    assert_eq!(p.import_warnings().len(), 1);
    let copy = RoadProject::from_xodr("again", p.export_xodr()?.xml)?;
    assert!(copy.import_warnings().is_empty());
    let net = copy.compile()?.unwrap();
    let d = &net.driving_lanes;
    assert_eq!(d[0].successors, [4]);
    assert_eq!(d[4].successors, [2]);
    assert_eq!(d[3].successors, [5]);
    assert_eq!(d[5].successors, [1]);
    let broken = project(xml.replace(r#"hdg="3.141592653589793""#, r#"hdg="3.1""#))?;
    assert!(broken.compile().is_err());
    Ok(())
}

#[test]
fn sparse_ids_report_the_actual_road_section_and_missing_rank() {
    let sparse = lane(-1, "driving", "", "") + &lane(-3, "walking", "", "");
    let err = project(road(82, 0., -1, "", "", &sparse))
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("road 82 section 0 at s=0") && err.contains("ID -2, found -3 (walking)"),
        "{err}"
    );
}

#[test]
fn traffic_seeding_and_replenishment_avoid_head_on_spawns_across_shared_strips()
-> Result<(), CoreError> {
    use movara_core::{OpenWorldTraffic, TrafficFlowConfig};
    for xml in [
        shared_junction(),
        shared_junction().replace(
            r#"type="driving" direction="both""#,
            r#"type="bidirectional""#,
        ),
    ] {
        let net = project(xml)?.compile()?.unwrap();
        let mut world = OpenWorldTraffic::new(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 4,
                ..Default::default()
            },
            2026,
        )?;
        let initial = world.total_spawned();
        assert!(initial > 0);
        for _ in 0..600 {
            let directions = world
                .vehicles()
                .iter()
                .map(|car| world.network().driving_lanes[car.lane_index].key.opposite);
            assert!(directions.clone().all(|d| d) || directions.clone().all(|d| !d));
            world.step(0.02)?;
        }
        assert!(world.total_spawned() > initial);
    }
    Ok(())
}
