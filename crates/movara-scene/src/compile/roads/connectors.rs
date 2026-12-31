//! Construct road connectors, lane links and approach controls.
use super::*;

pub(super) fn add_connection(
    junction: &mut JunctionSpec,
    roads: &mut Vec<AuthoredRoad>,
    from: &AuthoredRoad,
    src: i32,
    to: &AuthoredRoad,
    dst: i32,
) -> Result<(), CoreError> {
    let connector = connector(&junction.id, from, src, to, dst)?;
    record_connection(junction, roads, from, src, connector);
    Ok(())
}

pub(super) fn record_connection(
    junction: &mut JunctionSpec,
    roads: &mut Vec<AuthoredRoad>,
    from: &AuthoredRoad,
    src: i32,
    connector: AuthoredRoad,
) {
    junction.connections.push(JunctionConnection {
        visits: [0; 2],
        id: connector.id.clone(),
        incoming_road: from.id.clone(),
        connecting_road: connector.id.clone(),
        contact_point: ContactPoint::Start,
        lane_links: vec![JunctionLaneLink {
            overlap_zone: None,
            from: src,
            to: -1,
        }],
    });
    roads.push(connector);
}

pub(super) fn branch_lanes(count: usize, left: bool) -> std::ops::RangeInclusive<i32> {
    let middle = count.div_ceil(2) as i32;
    if left || count == 1 {
        1..=middle
    } else {
        middle + 1..=count as i32
    }
}

pub(super) enum Control {
    Stop,
    Light,
    Yield,
}

pub(super) fn control(road: &mut AuthoredRoad, control: Control, start: bool) {
    use movara_core::road_layout::PavementKind;
    let section = &road.lane_sections[0];
    let (s, side, lanes, suffix, orientation) = if start {
        let suffix = if matches!(control, Control::Stop) {
            ""
        } else {
            ":start"
        };
        (1., 1., &section.left, suffix, "-")
    } else {
        (road.length - 1., -1., &section.right, ":end", "+")
    };
    // The curb and stop line include the cycle lane. The network keeps
    // bicycle signals out of the motor-vehicle approach head list.
    let count = lanes
        .iter()
        .filter(|l| matches!(l.lane_type.as_str(), "driving" | "biking"))
        .map(|l| l.id.abs())
        .max()
        .unwrap_or_default();
    let (name, code, stripe, line_name) = match control {
        Control::Light => (
            "Traffic light",
            "1000001",
            PavementKind::StopLine,
            "Stop line",
        ),
        Control::Stop => ("Stop", "206", PavementKind::StopLine, "Stop line"),
        Control::Yield => ("Yield", "205", PavementKind::YieldLine, "Yield line"),
    };
    let width = section::carriageway(lanes, s);
    let country = section::sign_catalogue(road, s);
    road.spec.signals.push(SignalSpec {
        details: Default::default(),
        dependencies: vec![],
        temporary: false,
        invalidated: false,
        approach: None,
        stop_line: false,
        id: format!("{}{}:stop", road.spec.id, suffix),
        name: name.into(),
        s,
        t: side * (width + section::post_inset(lanes, s, 0.75)),
        z_offset: 0.,
        h_offset: 0.,
        orientation: orientation.into(),
        dynamic: matches!(control, Control::Light),
        signal_type: code.into(),
        country: country.into(),
        subtype: String::new(),
        value: None,
        unit: None,
        validity: vec![if side > 0. { (1, count) } else { (-count, -1) }],
    });
    road.spec.objects.push(RoadObjectSpec {
        temporary: false,
        invalidated: false,
        radius: None,
        crossing_owner: None,
        outlines: vec![],
        details: Default::default(),
        id: format!("{}{}:line", road.spec.id, suffix),
        name: line_name.into(),
        pavement: Some(stripe),
        object_type: "roadMark".into(),
        s,
        t: side * width / 2.,
        z_offset: 0.,
        hdg: FRAC_PI_2,
        length: width,
        width: 0.4,
        height: 0.,
    });
}

pub(super) fn connector(
    id: &str,
    from: &AuthoredRoad,
    src: i32,
    to: &AuthoredRoad,
    dst: i32,
) -> Result<AuthoredRoad, CoreError> {
    let a = from.eval_lane_center(0, src, if src < 0 { from.length } else { 0. })?;
    let b = to.eval_lane_center(0, dst, if dst < 0 { 0. } else { to.length })?;
    Ok(connection_road(
        id,
        from,
        src,
        to,
        dst,
        tangent_path(id, a, b)?,
    ))
}

/// Endpoints and bearings always follow the current physical lane cuts.
pub(super) fn guided_path(
    from: &AuthoredRoad,
    src: i32,
    to: &AuthoredRoad,
    dst: i32,
    curve: &crate::model::MovementCurve,
) -> Result<Vec<PlanGeometry>, CoreError> {
    let handles = curve.handles;
    let a = from.eval_lane_center(0, src, if src < 0 { from.length } else { 0. })?;
    let b = to.eval_lane_center(0, dst, if dst < 0 { 0. } else { to.length })?;
    if !handles.iter().all(|d| (0.1..=150.).contains(d)) {
        return Err(invalid("Use connector handles between 0.1 and 150 m"));
    }
    let offset = |p: &movara_core::CurveSample3D, d: f64| {
        [
            p.position.x + d * p.heading.cos(),
            p.position.y + d * p.heading.sin(),
        ]
    };
    let mut geometry = Vec::new();
    let cubic = [
        offset(&a, 0.),
        offset(&a, handles[0]),
        offset(&b, -handles[1]),
        offset(&b, 0.),
    ];
    let mut station = 0.;
    if let Some(distance) = curve.mid_offset {
        // Move the shared anchor and its tangent handles together. This
        // keeps both end bearings and the derivative across the middle.
        let [mut first, mut last] = crate::compile::bezier::split(cubic, 0.5);
        let dx = last[1][0] - first[2][0];
        let dy = last[1][1] - first[2][1];
        let norm = dx.hypot(dy);
        if norm < 1e-6 || !distance.is_finite() || distance.abs() > norm * 0.5 {
            return Err(invalid("Reduce the lateral offset of the connector"));
        }
        for p in first[2..].iter_mut().chain(&mut last[..2]) {
            p[0] -= distance * dy / norm;
            p[1] += distance * dx / norm;
        }
        for part in [first, last] {
            crate::compile::bezier::compile(part, &mut geometry, &mut station)?;
        }
    } else {
        crate::compile::bezier::compile(cubic, &mut geometry, &mut station)?;
    }
    let half = a.width.max(b.width) * 0.5;
    if geometry
        .iter()
        .any(|g| matches!(g.kind, PlanGeometryKind::Arc{curvature} if curvature.abs()*half>=1.))
    {
        return Err(invalid("Connector radius is too tight for the lane width"));
    }
    Ok(geometry)
}

pub(super) fn tangent_path(
    id: &str,
    a: movara_core::CurveSample3D,
    b: movara_core::CurveSample3D,
) -> Result<Vec<PlanGeometry>, CoreError> {
    let dx = b.position.x - a.position.x;
    let dy = b.position.y - a.position.y;
    let along = dx * a.heading.cos() + dy * a.heading.sin();
    let across = dy * a.heading.cos() - dx * a.heading.sin();
    let mut geometries = Vec::new();
    let mut length = 0.;
    let mut append = |x, y, hdg, span: f64, kind| {
        if span > 1e-8 {
            geometries.push(PlanGeometry {
                s: length,
                x,
                y,
                hdg,
                length: span,
                kind,
            });
            length += span;
        }
    };
    let delta = (b.heading - a.heading)
        .sin()
        .atan2((b.heading - a.heading).cos());
    if delta.abs() < 1e-5 {
        append(
            a.position.x,
            a.position.y,
            a.heading,
            along,
            PlanGeometryKind::Line,
        );
    } else {
        // A tangent arc of the largest fitting radius leaves at most one straight.
        let outgoing = across / delta.sin();
        let incoming = along - outgoing * delta.cos();
        let tangent = incoming.min(outgoing);
        let r = tangent / (0.5 * delta.abs()).tan();
        // Both walking and driving connectors follow their own centreline.
        // A positive inside radius is required at the widest end.
        if !r.is_finite() || r <= a.width.max(b.width) / 2. + 1e-8 {
            return Err(invalid(format!(
                "Junction {id} has insufficient turning clearance"
            )));
        }
        let before = incoming - tangent;
        let after = outgoing - tangent;
        append(
            a.position.x,
            a.position.y,
            a.heading,
            before,
            PlanGeometryKind::Line,
        );
        append(
            a.position.x + before * a.heading.cos(),
            a.position.y + before * a.heading.sin(),
            a.heading,
            delta.abs() * r,
            PlanGeometryKind::Arc {
                curvature: across.signum() / r,
            },
        );
        append(
            b.position.x - after * b.heading.cos(),
            b.position.y - after * b.heading.sin(),
            b.heading,
            after,
            PlanGeometryKind::Line,
        );
    }
    Ok(geometries)
}

pub(super) fn connection_road(
    id: &str,
    from: &AuthoredRoad,
    src: i32,
    to: &AuthoredRoad,
    dst: i32,
    geometries: Vec<PlanGeometry>,
) -> AuthoredRoad {
    let length = geometries.iter().map(|g| g.length).sum();
    let mut path = lane(-1, false);
    path.road_marks.clear();
    path.predecessors = (src).into();
    path.successors = (dst).into();
    let link = |road: &AuthoredRoad, start: bool| {
        Some(RoadLinkTarget {
            element_type: LinkElementType::Road,
            element_id: road.id.clone(),
            contact_point: Some(if start {
                ContactPoint::Start
            } else {
                ContactPoint::End
            }),
        })
    };
    AuthoredRoad {
        auto_junctions: false,
        roundabout: false,
        junction_crosswalk_width: None,
        control_points: vec![],
        corner_radii: vec![],
        tangents: vec![],
        reference_controls: vec![],
        stencils: vec![],
        reference_base: vec![],
        median_guardrail: false,
        bike_guardrail: false,
        ramp_anchor: None,
        spec: movara_core::RoadSpec {
            shifted_reference: false,

            infrastructure: Default::default(),
            railroad: None,
            user_data: vec![],
            id: format!("{}:{src}>{}:{dst}", from.id, to.id),
            name: "Connector".into(),
            length,
            junction_id: Some(id.into()),
            right_hand_traffic: true,
            types: Vec::new(),
            predecessor: link(from, src > 0),
            successor: link(to, dst < 0),
            geometries,
            elevations: vec![],
            bank_angles: vec![],
            lateral_surface: Default::default(),
            // The path geometry follows the lane centre, not its left boundary.
            lane_offsets: vec![CubicPoly {
                s0: 0.,
                a: WIDTH / 2.,
                b: 0.,
                c: 0.,
                d: 0.,
            }],
            temporary_lanes: None,
            lane_sections: vec![AuthoredSection {
                user_data: vec![],
                length: None,
                s: 0.,
                center: None,
                left: vec![],
                right: vec![path],
            }],
            signals: vec![],
            signal_references: vec![],
            objects: vec![],
        },
    }
}
