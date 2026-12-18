//! Local junctions with tangent turns between straight or curved approaches.
mod grid;
pub(crate) mod streets;
mod turns;
use super::{WIDTH, invalid, lane};
pub(super) use grid::{continuation, grid};
use movara_core::CoreError;
use movara_core::road_layout::{
    ContactPoint, CubicPoly, JunctionConnection, JunctionLaneLink, JunctionSpec, LaneSection,
    LinkElementType, PlanGeometry, PlanGeometryKind, RoadLinkTarget, RoadObjectSpec, RoadSpec,
    SignalSpec,
};
use std::f64::consts::FRAC_PI_2;
pub use turns::junction_options;
pub(super) use turns::validate_turns;

fn setback(cross: &RoadSpec) -> f64 {
    let section = &cross.lane_sections[0];
    setback_for_lanes(section.left.len().max(section.right.len()) as i32)
}

fn setback_for_lanes(count: i32) -> f64 {
    6.0 + WIDTH * f64::from(count)
}

fn trim(road: &mut RoadSpec, start: f64, end: f64) {
    let g = &mut road.geometries[0];
    g.x += start * g.hdg.cos();
    g.y += start * g.hdg.sin();
    g.length = end - start;
    road.length = g.length;
}

fn connect_tee(
    junction: &mut JunctionSpec,
    roads: &mut Vec<RoadSpec>,
    main: &RoadSpec,
    far: &RoadSpec,
    branch: &RoadSpec,
    at_start: bool,
) -> Result<(), CoreError> {
    let angle = branch.geometries[0].hdg - main.geometries[0].hdg;
    let turn_left = (angle.sin() > 0.) == at_start;
    let section = &branch.lane_sections[0];
    let (in_sign, inbound, outbound) = if at_start {
        (1, section.left.len(), section.right.len())
    } else {
        (-1, section.right.len(), section.left.len())
    };
    let mut connect = |from: &RoadSpec, src, to: &RoadSpec, dst| {
        add_connection(junction, roads, from, src, to, dst)
    };
    // The near leg meets the junction at its end, the far leg at its start.
    for (from, to, sign, left) in [(main, far, -1, turn_left), (far, main, 1, !turn_left)] {
        let section = &from.lane_sections[0];
        let (incoming, outgoing) = if sign == -1 {
            (&section.right, &section.left)
        } else {
            (&section.left, &section.right)
        };
        for source in incoming {
            connect(from, source.id, to, source.id)?;
        }
        // Turning into a leg reverses the turn sense of departing from it.
        let src = if left {
            sign
        } else {
            sign * incoming.len() as i32
        };
        let dst = if left {
            -sign * outgoing.len() as i32
        } else {
            -sign
        };
        for i in branch_lanes(outbound, left) {
            connect(from, src, branch, -in_sign * i)?;
        }
        for i in branch_lanes(inbound, !left) {
            connect(branch, in_sign * i, from, dst)?;
        }
    }
    Ok(())
}

fn add_connection(
    junction: &mut JunctionSpec,
    roads: &mut Vec<RoadSpec>,
    from: &RoadSpec,
    src: i32,
    to: &RoadSpec,
    dst: i32,
) -> Result<(), CoreError> {
    let connector = connector(&junction.id, from, src, to, dst)?;
    record_connection(junction, roads, from, src, connector);
    Ok(())
}

fn record_connection(
    junction: &mut JunctionSpec,
    roads: &mut Vec<RoadSpec>,
    from: &RoadSpec,
    src: i32,
    connector: RoadSpec,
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

fn branch_lanes(count: usize, left: bool) -> std::ops::RangeInclusive<i32> {
    let middle = count.div_ceil(2) as i32;
    if left || count == 1 {
        1..=middle
    } else {
        middle + 1..=count as i32
    }
}

enum Control {
    Stop,
    Light,
    Yield,
}

fn control(road: &mut RoadSpec, control: Control, start: bool) {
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
    let count = lanes.iter().filter(|l| l.lane_type == "driving").count();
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
    let count = count as i32;
    let width = WIDTH * f64::from(count);
    road.signals.push(SignalSpec {
        details: Default::default(),
        dependencies: vec![],
        temporary: false,
        invalidated: false,
        approach: None,
        stop_line: false,
        id: format!("{}{}:stop", road.id, suffix),
        name: name.into(),
        s,
        t: side * (width + 0.75),
        z_offset: 0.,
        h_offset: 0.,
        orientation: orientation.into(),
        dynamic: matches!(control, Control::Light),
        signal_type: code.into(),
        country: "DE".into(),
        subtype: String::new(),
        value: None,
        unit: None,
        validity: vec![if side > 0. { (1, count) } else { (-count, -1) }],
    });
    road.objects.push(RoadObjectSpec {
        temporary: false,
        invalidated: false,
        radius: None,
        crossing_owner: None,
        outlines: vec![],
        details: Default::default(),
        id: format!("{}{}:line", road.id, suffix),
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

fn connector(
    id: &str,
    from: &RoadSpec,
    src: i32,
    to: &RoadSpec,
    dst: i32,
) -> Result<RoadSpec, CoreError> {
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

fn tangent_path(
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

fn connection_road(
    id: &str,
    from: &RoadSpec,
    src: i32,
    to: &RoadSpec,
    dst: i32,
    geometries: Vec<PlanGeometry>,
) -> RoadSpec {
    let length = geometries.iter().map(|g| g.length).sum();
    let mut path = lane(-1, false);
    path.road_marks.clear();
    path.predecessors = (src).into();
    path.successors = (dst).into();
    let link = |road: &RoadSpec, start: bool| {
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
    RoadSpec {
        infrastructure: Default::default(),
        railroad: None,
        user_data: vec![],
        auto_junctions: false,
        roundabout: false,
        junction_crosswalk_width: None,
        control_points: vec![],
        corner_radii: vec![],
        tangents: vec![],
        reference_controls: vec![],
        reference_base: vec![],
        ramp_anchor: None,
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
        lane_sections: vec![LaneSection {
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
    }
}
