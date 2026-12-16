use movara_core::{CoreError, RoadNetwork, parse_xodr};
use movara_scene::RoadProject;

fn work_zone(base: &str, overlay: &str) -> String {
    format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>
    <road id="1" length="100" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
    <lanes layer="permanent">{base}</lanes>
    <lanes layer="temporary">{overlay}</lanes>
    </road></OpenDRIVE>"#
    )
}

const PERMANENT: &str = r#"<laneSection s="0">
  <left><lane id="1" type="driving">
    <width sOffset="0" a="3" b="0.02" c="0.001" d="-0.00001"/>
    <roadMark sOffset="0" type="broken" color="white">
      <type name="broken" width="0.1"><line length="3" space="3" sOffset="0" tOffset="0" width="0.1"/></type>
    </roadMark>
    <speed sOffset="5" max="9" unit="m/s"/><speed sOffset="45" max="12" unit="m/s"/>
  </lane></left>
  <center><lane id="0" type="none"/></center>
  <right><lane id="-1" type="driving"><width sOffset="0" a="4" b="0" c="0" d="0"/></lane></right>
  </laneSection>"#;
const TEMPORARY: &str = r#"<laneSection s="20" length="40">
  <center><lane id="0" type="none"/></center>
  <right><lane id="-1" type="driving">
    <link><predecessor id="-1"/><successor id="-1"/></link>
    <width sOffset="0" a="3" b="0" c="0" d="0"/>
  </lane></right></laneSection>"#;

#[test]
fn staggered_single_side_work_zone_preserves_the_other_group_and_links() -> Result<(), CoreError> {
    let source = work_zone(PERMANENT, TEMPORARY);
    let mut layout = parse_xodr(&source.replace(
        &format!(r#"<lanes layer="temporary">{TEMPORARY}</lanes>"#),
        "",
    ))?
    .layout;
    layout.roads[0].temporary_lanes = parse_xodr(&source)?.layout.roads[0].temporary_lanes.take();
    let active = layout.with_temporary_lanes()?;
    let road = &active.roads[0];
    assert_eq!(road.lane_sections.len(), 3);
    let retained = &road.lane_sections[1].left[0];
    assert_eq!(
        retained
            .speeds
            .iter()
            .map(|v| (v.s_offset, v.mps))
            .collect::<Vec<_>>(),
        [(0., 9.), (25., 12.)]
    );
    let paint = &retained.road_marks[0].lines;
    assert!(paint[1].explicit);
    assert_eq!((paint[1].length, paint[0].s_offset), (1., 4.));
    for (index, s) in [(0, 5.), (1, 20.), (1, 44.), (2, 66.), (2, 100.)] {
        let expected = layout.roads[0].eval_lane_center(0, 1, s)?;
        let actual = road.eval_lane_center(index, 1, s)?;
        assert!((actual.width - expected.width).abs() < 1e-10);
        assert!((actual.position.y - expected.position.y).abs() < 1e-10);
        assert!((actual.heading - expected.heading).abs() < 1e-10);
    }
    let net = RoadNetwork::from_layout(&active, 2.5)?;
    assert_eq!(net.driving_lanes.len(), 6);
    assert_eq!(
        net.driving_lanes
            .iter()
            .map(|l| l.successors.len())
            .sum::<usize>(),
        4
    );
    assert_eq!(layout.roads[0].lane_sections.len(), 1);
    let broken = TEMPORARY.replace(r#"<predecessor id="-1"/>"#, "");
    assert!(
        parse_xodr(&work_zone(PERMANENT, &broken))?
            .layout
            .with_temporary_lanes()
            .is_err()
    );
    Ok(())
}

#[test]
fn overshoot_reports_its_side_amount_and_station() -> Result<(), CoreError> {
    let overlay = TEMPORARY.replace(r#"a="3" b="0" c="0""#, r#"a="3" b="0.2" c="-0.005""#);
    let error = parse_xodr(&work_zone(PERMANENT, &overlay))?
        .layout
        .with_temporary_lanes()
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("right") && error.contains("1.000000 m") && error.contains("s=40"),
        "{error}"
    );
    Ok(())
}

#[test]
fn zero_width_predecessor_needs_an_exact_independent_continuation() -> Result<(), CoreError> {
    let base = PERMANENT.replace(r#"a="4""#, r#"a="8""#);
    let overlay = r#"<laneSection s="20"><center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving">
      <link><predecessor id="-1"/><successor id="-2" layer="temporary"/></link>
      <width sOffset="0" a="3" b="0" c="0" d="0"/>
    </lane></right></laneSection>
    <laneSection s="40" length="20"><center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving">
      <link><predecessor id="-1" layer="temporary"/><successor id="-1"/></link>
      <width sOffset="0" a="0" b="0.1" c="0" d="0"/>
    </lane><lane id="-2" type="driving">
      <link><predecessor id="-2" layer="temporary"/><successor id="-1"/></link>
      <width sOffset="0" a="3" b="0" c="0" d="0"/>
    </lane></right></laneSection>"#;
    let p = RoadProject::from_xodr("Shift", work_zone(&base, overlay))?;
    assert_eq!(
        p.import_warnings()
            .iter()
            .filter(|w| w.contains("temporary predecessor"))
            .count(),
        2
    );
    let active = p.layout().with_temporary_lanes()?;
    let after = &active.roads[0].lane_sections[2].right;
    assert!(after[0].predecessors.is_empty());
    assert_eq!(after[1].predecessors.permanent, [-1]);
    RoadNetwork::from_layout(&active, 2.5)?;
    let changed = overlay.replacen(r#"a="3""#, r#"a="2.8""#, 1);
    let p = RoadProject::from_xodr("Ambiguous", work_zone(&base, &changed))?;
    assert!(
        !p.import_warnings()
            .iter()
            .any(|w| w.contains("temporary predecessor"))
    );
    assert!(
        p.export_xodr()
            .unwrap_err()
            .to_string()
            .contains("zero-width")
    );
    Ok(())
}

#[test]
fn import_splits_permanent_contacts_and_undo_roundtrips_for_both_travel_directions()
-> Result<(), CoreError> {
    use movara_core::road_layout::LaneSpeed;
    use movara_scene::{LayoutEdit, ProjectAction};
    for rule in ["RHT", "LHT"] {
        let xml = work_zone(PERMANENT, TEMPORARY)
            .replace("<road id=", &format!(r#"<road rule="{rule}" id="#));
        let mut p = RoadProject::from_xodr("Zone", xml)?;
        let original = p.layout().clone();
        let base = &original.roads[0].lane_sections;
        assert_eq!(base.len(), 3);
        assert_eq!(base[0].right[0].successors.temporary, [-1]);
        assert_eq!(base[0].right[0].successors.permanent, [-1]);
        assert_eq!(base[2].right[0].predecessors.temporary, [-1]);
        assert_eq!(p.import_warnings().len(), 2);
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::LaneSpeeds {
                road: "1".into(),
                section: 1,
                lane: 1,
                speeds: vec![LaneSpeed {
                    s_offset: 0.,
                    mps: 6.,
                }],
            }]),
        )?;
        p.transact(p.base(), ProjectAction::Undo)?;
        let saved: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(saved.layout(), &original);
        assert_eq!(saved.import_warnings(), p.import_warnings());
        let exported = saved.export_xodr()?;
        let restored = parse_xodr(&exported.xml)?;
        assert!(restored.warnings.is_empty());
        let active = restored.layout.with_temporary_lanes()?;
        assert_eq!(
            active.roads[0].lane_sections,
            original.with_temporary_lanes()?.roads[0].lane_sections
        );
        let net = RoadNetwork::from_layout(&active, 2.5)?;
        for lane in &net.driving_lanes {
            let forward = (lane.key.lane_id < 0) == (rule == "RHT");
            let next = lane.key.section_index as isize + if forward { 1 } else { -1 };
            if (0..3).contains(&next) {
                let [other] = lane.successors.as_slice() else {
                    panic!("missing continuation")
                };
                let key = &net.driving_lanes[*other].key;
                assert_eq!(
                    (key.lane_id, key.section_index),
                    (lane.key.lane_id, next as usize)
                );
            } else {
                assert!(lane.successors.is_empty())
            }
        }
    }
    Ok(())
}
