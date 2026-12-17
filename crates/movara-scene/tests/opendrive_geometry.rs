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

fn stale_approach() -> String {
    format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>
    <road id="6" length="80" junction="-1">
      <link><successor elementType="junction" elementId="10"/></link>
      <planView><geometry s="0" x="0" y="0" hdg="0" length="110"><line/></geometry></planView>
      {LANES}
      <signals><signal id="42" s="109" t="-2" zOffset="0" dynamic="no" type="stop" orientation="+"/></signals>
    </road>
    <road id="46" length="20" junction="10">
      <link><successor elementType="road" elementId="6" contactPoint="end"/></link>
      <planView><geometry s="0" x="130" y="0" hdg="3.141592653589793" length="20"><line/></geometry></planView>
      {LANES}
    </road>
    <junction id="10"><connection id="0" incomingRoad="6" connectingRoad="46" contactPoint="end"/></junction>
    </OpenDRIVE>"#
    )
}

#[test]
fn correcting_an_approach_requires_both_a_station_and_a_consistent_junction_contact()
-> Result<(), CoreError> {
    let src = stale_approach();
    let p = RoadProject::from_xodr("Stale", src.clone())?;
    let stored: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(stored.layout().roads[0].length, 110.);
    let [warning] = stored.import_warnings() else {
        panic!("expected a single length diagnostic")
    };
    assert!(
        warning.contains("Road 6")
            && warning.contains("80")
            && warning.contains("110")
            && warning.contains("42")
    );
    for (from, to) in [
        (r#"s="109""#, r#"s="70""#),
        (r#"x="130""#, r#"x="129""#),
        (r#"elementId="6""#, r#"elementId="4""#),
        (r#"incomingRoad="6""#, r#"incomingRoad="5""#),
        (r#"length="80""#, r#"length="130""#),
    ] {
        assert!(parse_xodr(&src.replace(from, to)).is_err(), "{from}");
    }
    // Exactly coincident positions but the connector points the wrong way.
    let reversed = src.replace("130", "90").replace("3.141592653589793", "0");
    assert!(parse_xodr(&reversed).is_err());
    Ok(())
}

#[test]
fn edited_spline_round_trips_and_reset_restores_the_original_primitive() -> Result<(), CoreError> {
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
