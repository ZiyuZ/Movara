use movara_core::{CoreError, OpenWorldTraffic, SidewalkPosition, TrafficFlowConfig, Vec2, Vec3};
use movara_scene::RoadProject;

fn map(heading: f64, outlines: &str) -> String {
    format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>
    <road id="1" length="40" junction="-1">
     <planView><geometry s="0" x="0" y="0" hdg="0" length="40"><line/></geometry></planView>
     <lanes><laneSection s="0">
       <left><lane id="2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane>
       <lane id="1" type="driving"><width sOffset="0" a="4" b="0" c="0" d="0"/></lane></left>
       <center><lane id="0" type="none"/></center>
       <right><lane id="-1" type="driving"><width sOffset="0" a="4" b="0" c="0" d="0"/></lane>
       <lane id="-2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane></right>
     </laneSection></lanes>
     <objects><object type="crosswalk" id="walk" s="20" t="0" hdg="{heading}" zOffset="0">
       <outlines>{outlines}</outlines>
     </object></objects>
    </road></OpenDRIVE>"#
    )
}

fn local(points: &[(f64, f64)], outer: bool) -> String {
    let mut out = format!(r#"<outline outer="{outer}" closed="true">"#);
    for (u, v) in points {
        out.push_str(&format!(
            r#"<cornerLocal u="{u}" v="{v}" z="0" height="0"/>"#
        ));
    }
    out.push_str("</outline>");
    out
}

fn world(xml: String) -> Result<OpenWorldTraffic, CoreError> {
    let p = RoadProject::from_xodr("Crossing", xml)?;
    let net = p.compile()?.unwrap();
    let back = RoadProject::from_xodr("Returned", p.export_xodr()?.xml)?
        .compile()?
        .unwrap();
    assert_eq!(back.crosswalks, net.crosswalks);
    OpenWorldTraffic::new_with_clear_junctions(
        net,
        TrafficFlowConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        21,
    )
}

fn check_routes(sim: &OpenWorldTraffic) -> Result<(), CoreError> {
    let walk = &sim.network().crosswalks[0];
    for (a, b) in [(0, 1), (1, 0)] {
        let at = |sidewalk| SidewalkPosition { sidewalk, s: 5. };
        let (_, points) = sim.pedestrian_route_preview(at(a), at(b))?;
        let mut samples = 0;
        for span in points.windows(2) {
            for i in 0..=100 {
                let t = i as f64 / 100.;
                let x = span[0].x * (1. - t) + span[1].x * t;
                let y = span[0].y * (1. - t) + span[1].y * t;
                if y.abs() < 3.95 {
                    assert!(
                        walk.contains_xy(Vec2::new(x, y)),
                        "route left crossing at {x},{y}"
                    );
                    samples += 1;
                }
            }
        }
        assert!(samples > 20);
    }
    Ok(())
}

#[test]
fn rotated_taper_uses_explicit_corners_and_both_walking_directions() -> Result<(), CoreError> {
    let outline = local(
        &[(-4., -1.), (-4., 1.), (4., 0.8), (4., -1.4), (-4., -1.)],
        true,
    );
    let sim = world(map(std::f64::consts::FRAC_PI_2, &outline))?;
    let w = &sim.network().crosswalks[0];
    assert_eq!(w.contours[0].len(), 4);
    assert!(w.contains_xy(Vec2::new(21.25, 3.5)));
    assert!(!w.contains_xy(Vec2::new(21.25, -3.5)));
    assert!((w.length - 8.).abs() < 0.01);
    assert!((w.center.x - 20.15).abs() < 1e-8);
    check_routes(&sim)
}

#[test]
fn road_corners_ignore_object_rotation_and_use_the_banked_road_frame() -> Result<(), CoreError> {
    let corners = r#"<outline>
    <cornerRoad s="18" t="-4" dz="0.2" height="0"/>
    <cornerRoad s="18" t="4" dz="0.2" height="0"/>
    <cornerRoad s="21" t="4" dz="0.2" height="0"/>
    <cornerRoad s="21" t="-4" dz="0.2" height="0"/>
    </outline>"#;
    let xml=map(0.8,corners).replace("<lanes>",r#"<lateralProfile><superelevation s="0" a="0.05" b="0" c="0" d="0"/></lateralProfile><lanes>"#);
    let sim = world(xml)?;
    let w = &sim.network().crosswalks[0];
    let p = w.contours[0][0];
    assert_eq!(p.x, 18.);
    assert!((p.y + 4. * 0.05f64.cos()).abs() < 1e-8);
    assert!((p.z - 0.2 + 4. * 0.05f64.sin()).abs() < 1e-8);
    assert_eq!(w.center.x, 19.5);
    check_routes(&sim)
}

#[test]
fn a_cutout_blocks_the_chord_but_leaves_a_safe_side_route() -> Result<(), CoreError> {
    let outline = local(&[(-4., -2.), (-4., 2.), (4., 2.), (4., -2.)], true)
        + &local(&[(-1., -0.7), (-1., 0.7), (1., 0.7), (1., -0.7)], false);
    let sim = world(map(std::f64::consts::FRAC_PI_2, &outline))?;
    let w = &sim.network().crosswalks[0];
    assert!(!w.contains_xy(Vec2::new(20., 0.)));
    assert!(w.centerline.len() > 2);
    check_routes(&sim)
}

#[test]
fn route_cannot_teleport_through_an_impassable_pinch() -> Result<(), CoreError> {
    let outline = local(
        &[
            (-4., -1.),
            (-4., 1.),
            (0., 0.2),
            (4., 1.),
            (4., -1.),
            (0., -0.2),
        ],
        true,
    );
    let sim = world(map(std::f64::consts::FRAC_PI_2, &outline))?;
    let w = &sim.network().crosswalks[0];
    assert!(w.centerline.is_empty());
    assert!(
        sim.pedestrian_route(
            SidewalkPosition { sidewalk: 0, s: 5. },
            SidewalkPosition { sidewalk: 1, s: 5. }
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn curved_sides_follow_local_arc_and_parametric_cubic() -> Result<(), CoreError> {
    let outline = r#"<outline>
      <curveLocal u="-4" v="-1" z="0" hdg="-0.3947911197" height="0" length="8.2116553"><arc curvature="0.0961538461538"/></curveLocal>
      <curveLocal u="4" v="-1" z="0" hdg="1.5707963267948966" height="0" length="2"><line/></curveLocal>
      <curveLocal u="4" v="1" z="0" hdg="0" height="0" length="8"><paramPoly3 aU="0" bU="-8" cU="0" dU="0" aV="0" bV="-1" cV="3" dV="-2" pRange="normalized"/></curveLocal>
      <curveLocal u="-4" v="1" z="0" hdg="-1.5707963267948966" height="0" length="2"><line/></curveLocal>
    </outline>"#;
    let sim = world(map(std::f64::consts::FRAC_PI_2, outline))?;
    let w = &sim.network().crosswalks[0];
    assert!(w.contours[0].len() > 24);
    assert!(w.contains_xy(Vec3::new(21.6, 0., 0.).xy()));
    assert!(!w.contains_xy(Vec2::new(21.6, 3.9)));
    check_routes(&sim)
}

#[test]
fn rounded_caps_keep_the_whole_body_inside_the_footprint() -> Result<(), CoreError> {
    let outline = r#"<outline>
      <curveLocal u="-3" v="-1" z="0" hdg="0" height="0" length="6"><line/></curveLocal>
      <curveLocal u="3" v="-1" z="0" hdg="0" height="0" length="3.141592653589793"><arc curvature="1"/></curveLocal>
      <curveLocal u="3" v="1" z="0" hdg="3.141592653589793" height="0" length="6"><line/></curveLocal>
      <curveLocal u="-3" v="1" z="0" hdg="3.141592653589793" height="0" length="3.141592653589793"><arc curvature="1"/></curveLocal>
    </outline>"#;
    let sim = world(map(std::f64::consts::FRAC_PI_2, outline))?;
    let w = &sim.network().crosswalks[0];
    assert!(w.centerline.len() >= 2);
    assert!(w.centerline.iter().all(|p| p.y.abs() <= 3.65));
    check_routes(&sim)
}

#[test]
fn town_import_uses_each_painted_footprint_for_its_crossing() -> Result<(), CoreError> {
    let xml = include_str!("../../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let network = RoadProject::from_xodr("Town", xml.into())?
        .compile()?
        .unwrap();
    assert_eq!(network.crosswalks.len(), 16);
    for walk in network.crosswalks {
        assert_eq!(walk.contours.len(), 1);
        assert_eq!(walk.contours[0].len(), 4);
        assert!(walk.centerline.len() >= 2, "missing crossing {}", walk.id);
        assert!(walk.centerline.iter().all(|p| walk.contains_xy(p.xy())));
    }
    Ok(())
}

#[test]
fn junction_cut_guard_covers_rotated_local_points_and_curved_extrema() -> Result<(), CoreError> {
    let trapezoid = local(&[(-4., -1.), (-4., 0.8), (4., 0.4), (4., -2.5)], true);
    let arc = r#"<outline>
      <curveLocal u="0" v="-2" z="0" hdg="0" height="0" length="6.283185307179586"><arc curvature="0.5"/></curveLocal>
      <curveLocal u="0" v="2" z="0" hdg="-1.5707963267948966" height="0" length="4"><line/></curveLocal>
    </outline>"#;
    for (xml, expected) in [
        (map(std::f64::consts::FRAC_PI_2, &trapezoid), (19.2, 22.5)),
        (map(0., arc), (20., 22.)),
    ] {
        let project = RoadProject::from_xodr("Guard", xml)?;
        let (start, end) = project.layout().roads[0].objects[0].attachment_span();
        assert!(
            (start - expected.0).abs() < 1e-7 && (end - expected.1).abs() < 1e-7,
            "span {start}..{end}"
        );
    }
    Ok(())
}

#[test]
fn invalid_area_never_turns_into_a_rectangular_shortcut() {
    let corners = [(-4., -1.), (-4., 1.), (4., 1.), (4., -1.)];
    let closed = local(&corners, true);
    for outline in [
        closed.replace("closed=\"true\"", "closed=\"false\""),
        local(&corners, false),
        local(&[(0., 1.), (0., 2.), (0., 3.)], true),
    ] {
        let xml = map(0., &outline).replace(
            "type=\"crosswalk\"",
            "type=\"crosswalk\" length=\"8\" width=\"2\"",
        );
        assert!(world(xml).is_err());
    }
}
