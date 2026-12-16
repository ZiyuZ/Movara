use movara_core::{CoreError, RoadNetwork, parse_xodr};
use movara_scene::RoadProject;

fn example(profile: &str) -> String {
    format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="9"/>
<road id="1" length="100" junction="-1">
<planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
<lateralProfile>{profile}</lateralProfile>
<lanes><laneSection s="0">
<left><lane id="1" type="driving"><width sOffset="0" a="4" b="0" c="0" d="0"/></lane></left>
<center><lane id="0" type="none"><roadMark sOffset="0" type="solid" color="white"/></lane></center>
<right>
<lane id="-1" type="driving"><width sOffset="0" a="4" b="0" c="0" d="0"/></lane>
<lane id="-2" type="sidewalk" level="true"><width sOffset="0" a="2" b="0" c="0" d="0"/>
<height sOffset="0" inner="0.12" outer="0.12"/></lane>
<lane id="-3" type="border" level="true"><width sOffset="0" a="1" b="0" c="0" d="0"/></lane>
</right></laneSection></lanes>
<signals><signal id="42" s="25" t="-1" orientation="+" zOffset="3" dynamic="yes" type="1000001" subtype="-1"/></signals>
</road></OpenDRIVE>"#
    )
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8, "{a} != {b}");
}
const SHAPES: &str = r#"
<shape s="0" t="-8" a="-0.8" b="0.1" c="0" d="0"/>
<shape s="0" t="0" a="0" b="-0.2" c="0" d="0"/>
<shape s="100" t="-8" a="0.2" b="0.1" c="0" d="0"/>"#;

#[test]
fn transverse_sections_interpolate_at_fixed_t_and_raise_facilities() -> Result<(), CoreError> {
    let project = RoadProject::from_xodr("Profile", example(SHAPES))?;
    let net = project.compile()?.unwrap();
    let road = &project.layout().roads[0];
    let right = road.eval_lane_center(0, -1, 25.)?;
    near(right.position.z, 0.05);
    near(right.roll.tan(), 0.1);
    near(right.pitch.tan(), -0.01);
    let left = road.eval_lane_center(0, 1, 25.)?;
    near(left.position.z, 0.);
    near(left.roll.tan(), 0.125);
    near(left.pitch.tan(), 0.016);
    near(net.signals[0].position.z, 3.15);
    near(net.road_markings[0].polyline.last().unwrap().z, 1.);
    near(road.eval_lane_center(0, -2, 25.)?.position.z, -0.03);
    near(road.eval_lane_center(0, -3, 25.)?.position.z, -0.15);
    let walk = net
        .road_surfaces
        .iter()
        .find(|v| v.key.lane_id == -2)
        .unwrap();
    near(walk.inner_boundary[0].z, -0.28);
    near(walk.outer_boundary[0].z, -0.28);
    let restored = RoadProject::from_xodr("Reopened", project.export_xodr()?.xml)?;
    assert_eq!(
        restored.layout().roads[0].lateral_surface,
        road.lateral_surface
    );
    assert_eq!(
        restored.compile()?.unwrap().road_surfaces,
        net.road_surfaces
    );
    Ok(())
}

const STRIPS: &str = r#"<crossSectionSurface>
<tOffset><coefficients s="0" a="0.25" b="0.01"/></tOffset>
<surfaceStrips>
<strip id="1"><linear><coefficients s="0" a="-0.1"/></linear></strip>
<strip id="-1"><width><coefficients s="0" a="1"/></width><linear><coefficients s="0" a="0.1"/></linear></strip>
<strip id="-2" mode="relative">
<constant><coefficients s="0" a="0.1"/></constant>
<linear><coefficients s="0" a="0.2"/><coefficients s="50" a="0.3"/></linear>
<quadratic><coefficients s="0" a="0.01"/></quadratic>
<cubic><coefficients s="0" a="-0.001"/></cubic>
</strip>
</surfaceStrips></crossSectionSurface>"#;

#[test]
fn strip_offsets_and_gradients_follow_the_moving_seam() -> Result<(), CoreError> {
    for (mode, base) in [("relative", 0.), ("independent", 0.1)] {
        let xml = example(&STRIPS.replace("relative", mode));
        let project = RoadProject::from_xodr("Strips", xml)?;
        let road = &project.layout().roads[0];
        let sample = road.eval_lane_center(0, -1, 25.)?;
        let x = -1.5;
        let gradient = 0.2 + 0.02 * x - 0.003 * x * x;
        near(
            sample.position.z,
            base + 0.2 * x + 0.01 * x * x - 0.001 * x * x * x,
        );
        near(sample.roll.tan(), gradient);
        near(sample.pitch.tan(), 0.01 * gradient);
        near(road.eval_lane_center(0, 1, 25.)?.position.z, -0.15);
        let net = project.compile()?.unwrap();
        let restored = parse_xodr(&project.export_xodr()?.xml)?;
        assert_eq!(
            restored.layout.roads[0].lateral_surface,
            road.lateral_surface
        );
        assert_eq!(
            RoadNetwork::from_layout(&restored.layout, 1.)?
                .driving_lanes
                .len(),
            net.driving_lanes.len()
        );
    }
    Ok(())
}

#[test]
fn level_lanes_extend_horizontally_from_the_banked_edge() -> Result<(), CoreError> {
    let layout = parse_xodr(&example(
        r#"<superelevation s="0" a="0.1" b="0" c="0" d="0"/>"#,
    ))?
    .layout;
    let road = &layout.roads[0];
    let walk = road.eval_lane_center(0, -2, 12.)?;
    near(walk.roll, 0.);
    near(walk.position.y, -4. * 0.1_f64.cos() - 1.);
    near(walk.position.z, -4. * 0.1_f64.sin() + 0.12);
    let net = RoadNetwork::from_layout(&layout, 2.)?;
    let strip = net
        .road_surfaces
        .iter()
        .find(|v| v.key.lane_id == -2)
        .unwrap();
    near(strip.inner_boundary[0].z, walk.position.z);
    near(strip.outer_boundary[0].z, walk.position.z);
    Ok(())
}

#[test]
fn invalid_surface_combinations_and_unproven_negative_widths_are_rejected() {
    for profile in [
        format!("{SHAPES}{STRIPS}"),
        format!("{SHAPES}{SHAPES}"),
        STRIPS.replace("id=\"-2\"", "id=\"-1\""),
        STRIPS.replace("a=\"1\"", "a=\"-1\""),
        STRIPS.replace("mode=\"relative\"", "mode=\"invalid\""),
        STRIPS.replace("id=\"1\"", "id=\"2\""),
    ] {
        assert!(
            RoadProject::from_xodr("Invalid", example(&profile))
                .and_then(|p| p.compile())
                .is_err(),
            "{profile}"
        );
    }
}

#[test]
fn placement_on_a_level_strip_uses_the_inner_edge_elevation() -> Result<(), CoreError> {
    let map = parse_xodr(&example(SHAPES).replace("t=\"-1\"", "t=\"-5\""))?;
    let net = RoadNetwork::from_opendrive(&map, 1.)?;
    near(net.signals[0].position.z, 2.85);
    Ok(())
}

#[test]
fn only_a_matching_median_and_end_tangent_can_correct_a_negative_width() -> Result<(), CoreError> {
    let profile = STRIPS.replace(
        r#"<coefficients s="0" a="1"/>"#,
        r#"<coefficients s="0" a="1" c="-0.06" d="0.004"/><coefficients s="10" a="3"/>"#,
    );
    let xml=example(&profile).replace(
        r#"<lane id="-1" type="driving"><width sOffset="0" a="4" b="0" c="0" d="0"/>"#,
        r#"<lane id="-1" type="median"><width sOffset="0" a="1" b="0" c="0.06" d="-0.004"/><width sOffset="10" a="3" b="0" c="0" d="0"/>"#);
    let map = parse_xodr(&xml)?;
    assert!(
        map.warnings
            .iter()
            .any(|w| w.contains("corrected negative width"))
    );
    map.layout.validate_parameters()?;
    let surface = &map.layout.roads[0].lateral_surface;
    near(surface.height(5., -1.5), -0.18);
    for bad in [
        xml.replace("median", "driving"),
        xml.replace(r#"s="10" a="3""#, r#"s="10" a="3" b="0.01""#),
    ] {
        let result = parse_xodr(&bad).and_then(|m| m.layout.validate_parameters());
        assert!(result.unwrap_err().to_string().contains("negative width"));
    }
    Ok(())
}

#[test]
fn an_interior_width_peak_must_fit_every_shape_section() {
    let xml = example(SHAPES).replace(r#"a="4" b="0" c="0""#, r#"a="4" b="0.08" c="-0.0008""#);
    let error = RoadProject::from_xodr("TooWide", xml)
        .and_then(|p| p.compile())
        .unwrap_err();
    assert!(
        error.to_string().contains("missing the right edge at s=50"),
        "{error}"
    );
}

#[test]
fn a_single_zero_shape_is_flat_even_if_the_road_widens_past_its_origin() -> Result<(), CoreError> {
    let record = r#"<shape s="0" t="-1" a="0" b="0" c="0" d="0"/>"#;
    let p = RoadProject::from_xodr("Neutral", example(record))?;
    assert!(p.layout().roads[0].lateral_surface.is_flat());
    let flat = RoadProject::from_xodr("Neutral", example(""))?;
    assert_eq!(p.compile()?, flat.compile()?);
    assert!(
        RoadProject::from_xodr(
            "Real slope",
            example(&record.replace("b=\"0\"", "b=\"0.01\""))
        )
        .and_then(|p| p.compile())
        .is_err()
    );
    Ok(())
}
