use movara_core::{CoreError, RoadSpec, parse_xodr};
use movara_scene::{LayoutEdit, ProjectAction, RoadProject};

const SHAPE: &str = r#"
<shape s="0" t="-6" a="0.1" b="0.03" c="0" d="0"/>
<shape s="80" t="-6" a="0" b="0" c="0" d="0"/>
<shape s="80" t="1" a="0" b="0" c="0" d="0"/>
<shape s="120" t="-6" a="0" b="0" c="0" d="0"/>
<shape s="120" t="-1" a="0" b="0" c="0" d="0"/>
<shape s="200" t="-6" a="0" b="0.03" c="0.002" d="0.0001"/>
<shape s="200" t="0" a="0.2736" b="-0.04" c="0.003" d="-0.0002"/>
"#;
const STRIPS: &str = r#"<crossSectionSurface>
<tOffset><coefficients s="0" a="0" b="0.001"/></tOffset>
<surfaceStrips>
<strip id="1"><width><coefficients s="0" a="0.9" b="0.0005"/></width>
<linear><coefficients s="0" a="0.01"/><coefficients s="70" a="0"/><coefficients s="120" a="0" b="0.0002"/></linear></strip>
<strip id="2" mode="relative"><quadratic><coefficients s="120" b="0.0001"/></quadratic></strip>
<strip id="-1"><cubic><coefficients s="125" b="-0.00003"/></cubic></strip>
</surfaceStrips></crossSectionSurface>"#;
const GRADES: &str = r#"<elevation s="0" a="1.6" b="-0.04" c="0.00025" d="0"/>
<elevation s="80" a="0" b="0" c="0" d="0"/>
<elevation s="120" a="0" b="0" c="0.0005" d="0.000001"/>"#;

fn fixture(surface: &str, grades: &str) -> String {
    let section = |s, tag| {
        format!(
            r#"<laneSection s="{s}"><left><lane id="1" type="driving">
    <link><{tag} id="1"/></link><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></left>
    <center><lane id="0" type="none"/></center>
    <right><lane id="-1" type="driving"><link><{tag} id="-1"/></link>
    <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection>"#
        )
    };
    format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>
    <road id="1" name="Main" length="200" junction="-1">
    <planView><geometry s="0" x="-100" y="0" hdg="0" length="200"><line/></geometry></planView>
    <elevationProfile>{grades}</elevationProfile><lateralProfile>{surface}</lateralProfile>
    <lanes><laneOffset s="120" a="0" b="0" c="0.0001" d="0"/>
    {}{}</lanes></road></OpenDRIVE>"#,
        section(0, "successor"),
        section(150, "predecessor")
    )
}
fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 1e-8, "{x} vs {y}")
}
fn verify(original: &RoadSpec, roads: &[RoadSpec]) -> Result<(), CoreError> {
    let mut count = 0;
    for r in roads.iter().filter(|r| r.name == "Main") {
        count += 1;
        let from = r.geometries[0].x + 100.;
        for step in [0.001, 0.27, 0.8, 0.999] {
            let ds = step * r.length;
            let s = from + ds;
            for t in [-3., -1.6, -0.1, 0.7, 1.8, 3.] {
                near(
                    original.lateral_surface.height(s, t),
                    r.lateral_surface.height(ds, t),
                );
            }
            for lane in [1, -1] {
                let a = original.eval_lane_center(usize::from(s >= 150.), lane, s)?;
                let b = r.eval_lane_center(0, lane, ds)?;
                near(a.position.x, b.position.x);
                near(a.position.y, b.position.y);
                near(a.position.z, b.position.z);
                near(a.pitch, b.pitch);
                near(a.roll, b.roll);
            }
        }
    }
    assert_eq!(count, 3);
    Ok(())
}

#[test]
fn a_flat_junction_keeps_graded_and_shaped_approaches_across_section_cuts() -> Result<(), CoreError>
{
    let bank = r#"<superelevation s="120" a="0" b="0" c="0.00001" d="-0.00000001"/>"#;
    for surface in [format!("{bank}{SHAPE}"), STRIPS.to_owned()] {
        let mut p = RoadProject::from_xodr("Cuts", fixture(&surface, GRADES))?;
        let source = p.layout().clone();
        let edit = p.draw_street([0., -75.], None, [0., 75.], false, [1, 1])?;
        let network = p
            .transact(p.base(), ProjectAction::Apply(vec![edit]))?
            .unwrap();
        assert_eq!(network.junction_centers.len(), 1);
        verify(&source.roads[0], &p.resolved_layout()?.roads)?;
        let reopened: RoadProject =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        let restored = parse_xodr(&reopened.export_xodr()?.xml)?;
        verify(&source.roads[0], &restored.layout.roads)?;
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(p.layout(), &source);
    }
    Ok(())
}

#[test]
fn elevated_level_plateau_is_a_junction_only_for_matching_heights() -> Result<(), CoreError> {
    let grades = r#"<elevation s="0" a="6" b="0" c="0" d="0"/>"#;
    for z in [0., 6.] {
        let mut p = RoadProject::from_xodr("Bridge", fixture(SHAPE, grades))?;
        let edit = p.draw_street([0., -75.], None, [0., 75.], false, [1, 1])?;
        let profile = LayoutEdit::StreetProfile {
            id: "2".into(),
            points: vec![[0., z, 0.], [150., z, 0.]],
        };
        let net = p
            .transact(p.base(), ProjectAction::Apply(vec![edit, profile]))?
            .unwrap();
        assert_eq!(net.junction_centers.len(), usize::from(z > 0.));
        if z > 0. {
            for lane in net.driving_lanes.iter().filter(|l| l.is_junction_lane) {
                for point in &lane.polyline {
                    near(point.z, 6.);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn an_active_camber_inside_the_removed_span_prevents_the_whole_edit() -> Result<(), CoreError> {
    let pulse = r#"<superelevation s="102" a="0" b="0.02" c="0" d="0"/><superelevation s="103" a="0" b="0" c="0" d="0"/>"#;
    for surface in [
        pulse.to_owned(),
        SHAPE.replace("s=\"120\"", "s=\"101\""),
        STRIPS.replace("s=\"120\"", "s=\"101\""),
    ] {
        let mut p = RoadProject::from_xodr("Refuse", fixture(&surface, GRADES))?;
        let before = p.layout().clone();
        let base = p.base();
        let edit = p.draw_street([0., -75.], None, [0., 75.], false, [1, 1])?;
        let error = p
            .transact(base, ProjectAction::Apply(vec![edit]))
            .unwrap_err();
        assert!(
            error.to_string().contains("level, centered cross section"),
            "{error}"
        );
        assert_eq!(p.base(), base);
        assert_eq!(p.layout(), &before);
    }
    Ok(())
}

#[test]
fn a_section_seam_owns_its_device_once_and_preserves_object_flags() -> Result<(), CoreError> {
    let xml=fixture(SHAPE,GRADES).replace("</lanes>",r#"</lanes>
    <objects>
      <object type="pole" s="160" t="4" zOffset="0" id="5" radius="0.1" invalidated="true"/>
      <object type="pole" s="170" t="4" zOffset="0" id="7" radius="0.2" temporary="true"/>
      <object type="none" s="150" t="3" zOffset="0" id="8"/>
    </objects>
    <signals>
      <signal id="6" s="150" t="-4" zOffset="0" dynamic="no" orientation="+" type="206" subtype="-1" country="DE" temporary="true"/>
      <signalReference id="6" s="150" t="-3" orientation="+"/>
    </signals>"#);
    let mut p = RoadProject::from_xodr("Seam", xml)?;
    let edit = p.draw_street([0., -75.], None, [0., 75.], false, [1, 1])?;
    p.transact(p.base(), ProjectAction::Apply(vec![edit]))?;
    let back = parse_xodr(&p.export_xodr()?.xml)?;
    let main = || back.layout.roads.iter().filter(|r| r.name == "Main");
    let objects = main()
        .flat_map(|r| &r.objects)
        .filter(|v| matches!(v.id.as_str(), "5" | "7" | "8"))
        .collect::<Vec<_>>();
    assert_eq!(objects.len(), 3);
    assert!(
        objects
            .iter()
            .any(|v| v.id == "5" && v.invalidated && v.radius == Some(0.1))
    );
    assert!(
        objects
            .iter()
            .any(|v| v.id == "7" && v.temporary && v.radius == Some(0.2))
    );
    assert!(objects.iter().any(|v| v.id == "8" && v.s == 0.));
    assert_eq!(
        main()
            .flat_map(|r| &r.signals)
            .filter(|v| v.id == "6" && v.s == 0.)
            .count(),
        1
    );
    assert_eq!(main().flat_map(|r| &r.signal_references).count(), 1);
    Ok(())
}

#[test]
fn changing_one_imported_grade_keeps_distant_polynomials_and_surface() -> Result<(), CoreError> {
    let mut p = RoadProject::from_xodr("Surface", fixture(SHAPE, GRADES))?;
    let original = p.layout().clone();
    let mut points = p
        .build()?
        .topology
        .profile_guide(&original.roads[0])
        .unwrap()
        .points;
    points.insert(1, [40., 0.7, 1.25]);
    let edit = LayoutEdit::StreetProfile {
        id: "1".to_string(),
        points,
    };
    p.transact(p.base(), ProjectAction::Apply(vec![edit]))?;
    let changed = &p.layout().roads[0];
    assert_eq!(changed.elevations[2..], original.roads[0].elevations[1..]);
    assert_eq!(changed.lateral_surface, original.roads[0].lateral_surface);
    assert_eq!(changed.lane_offsets, original.roads[0].lane_offsets);
    near(changed.eval_reference_line(40.)?.position.z, 0.7);
    p.transact(p.base(), ProjectAction::Undo)?;
    assert_eq!(p.layout(), &original);
    Ok(())
}
