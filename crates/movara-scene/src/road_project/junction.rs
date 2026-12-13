//! Orthogonal junctions with straight approaches and tangent turns.
mod grid;
mod turns;
use super::{WIDTH, invalid, lane};
pub(super) use grid::grid;
use movara_core::CoreError;
use movara_core::opendrive::{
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

pub(super) fn build(
    mut main: RoadSpec,
    mut branch: RoadSpec,
    roads: &mut Vec<RoadSpec>,
) -> Result<JunctionSpec, CoreError> {
    let axis = main.geometries[0];
    let arm = branch.geometries[0];
    let (sin, cos) = axis.hdg.sin_cos();
    let dx = arm.x - axis.x;
    let dy = arm.y - axis.y;
    let station = dx * cos + dy * sin;
    let angle = arm.hdg - axis.hdg;
    if (dy * cos - dx * sin).abs() > 0.02 || (angle.cos() * arm.length).abs() > 0.02 {
        return Err(invalid(format!(
            "Branch {} must start on road {} at a right angle",
            branch.id, main.id
        )));
    }
    let cut = setback(&branch);
    let side_cut = setback(&main);
    if station.min(main.length - station) < cut + 10.0 || branch.length < side_cut + 10.0 {
        return Err(invalid(format!(
            "Branch {} needs {:.1} m to both ends of road {} and a length of at least {:.1} m",
            branch.id,
            cut + 10.0,
            main.id,
            side_cut + 10.0
        )));
    }
    let turn_left = angle.sin() > 0.;
    let mut far = main.clone();
    far.id = format!("{}:end", main.id);
    trim(&mut main, 0., station - cut);
    trim(&mut far, station + cut, axis.length);
    let g = &mut branch.geometries[0];
    g.x = axis.x + station * cos;
    g.y = axis.y + station * sin;
    g.hdg = axis.hdg + if turn_left { FRAC_PI_2 } else { -FRAC_PI_2 };
    trim(&mut branch, side_cut, arm.length);
    control(&mut branch, Control::Stop);

    let mut junction = JunctionSpec {
        id: main.id.clone(),
        name: format!("Junction {}", main.id),
        connections: vec![],
    };
    let link = RoadLinkTarget {
        element_type: LinkElementType::Junction,
        element_id: junction.id.clone(),
        contact_point: None,
    };
    main.successor = Some(link.clone());
    far.predecessor = Some(link.clone());
    branch.predecessor = Some(link);
    let mut connect = |from: &RoadSpec, src, to: &RoadSpec, dst| {
        add_connection(&mut junction, roads, from, src, to, dst)
    };
    // The near leg meets the junction at its end, the far leg at its start.
    for (from, to, sign, left) in [(&main, &far, -1, turn_left), (&far, &main, 1, !turn_left)] {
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
        for i in branch_lanes(branch.lane_sections[0].right.len(), left) {
            connect(from, src, &branch, -i)?;
        }
        for i in branch_lanes(branch.lane_sections[0].left.len(), !left) {
            connect(&branch, i, from, dst)?;
        }
    }
    roads.extend([main, far, branch]);
    Ok(junction)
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
    junction.connections.push(JunctionConnection {
        id: connector.id.clone(),
        incoming_road: from.id.clone(),
        connecting_road: connector.id.clone(),
        contact_point: ContactPoint::Start,
        lane_links: vec![JunctionLaneLink { from: src, to: -1 }],
    });
    roads.push(connector);
    Ok(())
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
    LightAtStart,
    LightAtEnd,
}

fn control(road: &mut RoadSpec, control: Control) {
    let section = &road.lane_sections[0];
    let (s, side, count, suffix, orientation) = match control {
        Control::Stop => (1., 1., section.left.len(), "", "-"),
        Control::LightAtStart => (1., 1., section.left.len(), ":start", "-"),
        Control::LightAtEnd => (road.length - 1., -1., section.right.len(), ":end", "+"),
    };
    let dynamic = !matches!(control, Control::Stop);
    let count = count as i32;
    let width = WIDTH * f64::from(count);
    road.signals.push(SignalSpec {
        stop_line: false,
        id: format!("{}{}:stop", road.id, suffix),
        name: if dynamic { "Traffic light" } else { "Stop" }.into(),
        s,
        t: side * (width + 0.75),
        z_offset: 0.,
        h_offset: 0.,
        orientation: orientation.into(),
        dynamic,
        signal_type: if dynamic { "1000001" } else { "206" }.into(),
        country: "DE".into(),
        subtype: String::new(),
        value: None,
        unit: None,
        validity: vec![if side > 0. { (1, count) } else { (-count, -1) }],
    });
    road.objects.push(RoadObjectSpec {
        id: format!("{}{}:line", road.id, suffix),
        name: "Stop line".into(),
        pavement: Some(movara_core::opendrive::PavementKind::StopLine),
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
    if (b.heading - a.heading).cos() > 0.5 {
        append(
            a.position.x,
            a.position.y,
            a.heading,
            along,
            PlanGeometryKind::Line,
        );
    } else {
        // A tangent arc of the largest fitting radius leaves at most one straight.
        let r = along.min(across.abs());
        let before = along - r;
        let after = across.abs() - r;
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
            FRAC_PI_2 * r,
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
    let mut path = lane(-1, false);
    path.road_marks.clear();
    path.predecessor_id = Some(src);
    path.successor_id = Some(dst);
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
    Ok(RoadSpec {
        id: format!("{}:{src}>{}:{dst}", from.id, to.id),
        name: "Connector".into(),
        length,
        junction_id: Some(id.into()),
        right_hand_traffic: true,
        predecessor: link(from, src > 0),
        successor: link(to, dst < 0),
        geometries,
        elevations: vec![],
        // The path geometry follows the lane centre, not its left boundary.
        lane_offsets: vec![CubicPoly {
            s0: 0.,
            a: WIDTH / 2.,
            b: 0.,
            c: 0.,
            d: 0.,
        }],
        lane_sections: vec![LaneSection {
            s: 0.,
            center: None,
            left: vec![],
            right: vec![path],
        }],
        signals: vec![],
        signal_references: vec![],
        objects: vec![],
    })
}
