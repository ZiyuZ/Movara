//! Compile two-way local street axes without replacing the editable source roads.
mod intersection;
pub(in crate::road_project) use intersection::pose;
mod joins;
mod tapers;
use super::*;
use crate::road_project::{section, street_crossing};
use intersection::{crossings, curvature, strips};
pub use intersection::{source_station, station as street_station};
use movara_core::road_layout::RoadLayout;
use std::borrow::Cow;

#[derive(Clone, Copy)]
struct Cut {
    visit: usize,
    at: f64,
    setback: f64,
    junction: Option<usize>,
}

struct Arm<'a> {
    source: &'a RoadSpec,
    visit: usize,
    station: f64,
    road: usize,
    inbound: i32,
    bearing: f64,
}

fn closed(road: &RoadSpec) -> bool {
    road.control_points.len() >= 4 && road.control_points.first() == road.control_points.last()
}

pub(crate) fn validate_axis(r: &RoadSpec) -> Result<[(f64, f64); 2], CoreError> {
    let s = &r.lane_sections[0];
    let standard = |lanes: &[movara_core::road_layout::LaneSpec], sign: i32| {
        (2..=5).contains(&lanes.len())
            && lanes.iter().enumerate().all(|(i, l)| {
                let walk = i + 1 == lanes.len();
                l.id == sign * (i as i32 + 1)
                    && l.lane_type == if walk { "sidewalk" } else { "driving" }
                    && (!walk
                        || l.widths
                            == [CubicPoly {
                                s0: 0.,
                                a: 2.,
                                b: 0.,
                                c: 0.,
                                d: 0.,
                            }])
                    && l.predecessor_id.is_none()
                    && l.successor_id.is_none()
                    && l.road_marks.iter().all(|m| m.s_offset == 0.)
            })
    };
    if r.id.parse::<i64>().is_err()
        || r.lane_sections.len() != 1
        || !s
            .center
            .as_ref()
            .is_some_and(|c| matches!(c.road_marks.as_slice(), [m] if m.s_offset == 0.))
        || !standard(&s.left, 1)
        || !standard(&s.right, -1)
        || !r.right_hand_traffic
        || !r.elevations.is_empty()
        || !r.bank_angles.is_empty()
        || !r.lane_offsets.is_empty()
        || !r.signals.is_empty()
        || !r.signal_references.is_empty()
        || r.junction_id.is_some()
        || r.predecessor.is_some()
        || r.successor.is_some()
        || r.junction_crosswalk_width
            .is_some_and(|w| !(0.5..=12.).contains(&w))
        || r.objects
            .iter()
            .any(|o| o.object_type != "crosswalk" || !(0.5..=12.).contains(&o.width))
    {
        return Err(invalid(format!(
            "Road {} is not a two-way local street axis",
            r.id
        )));
    }
    for l in s
        .left
        .iter()
        .chain(&s.right)
        .filter(|l| l.lane_type == "driving")
    {
        let expected = section::widths(&section::controls(&l.widths), r.length)?;
        if !expected
            .iter()
            .zip(&l.widths)
            .all(|(a, b)| b.b == 0. && (a.c - b.c).abs() < 1e-8 && (a.d - b.d).abs() < 1e-8)
        {
            return Err(invalid("Street widths must match their control stations"));
        }
        if closed(r) && (expected[0].a - expected.last().unwrap().a).abs() > 1e-7 {
            return Err(invalid("Match both widths at the loop seam"));
        }
    }
    tapers::validate(r)?;
    let guided = !r.control_points.is_empty();
    if guided || !r.corner_radii.is_empty() || !r.tangents.is_empty() {
        let expected = crate::road_project::editable_geometry(
            &r.control_points,
            &r.corner_radii,
            &r.tangents,
        )?;
        // Trigonometric functions can round differently on another platform.
        if expected.len() != r.geometries.len()
            || !expected.iter().zip(&r.geometries).all(|(&a, &b)| {
                (a.x - b.x).hypot(a.y - b.y) < 1e-7
                    && (a.s - b.s).abs() < 1e-7
                    && (a.hdg - b.hdg).abs() < 1e-9
                    && (a.length - b.length).abs() < 1e-7
                    && (curvature(a) - curvature(b)).abs() < 1e-12
                    && std::mem::discriminant(&a.kind) == std::mem::discriminant(&b.kind)
            })
        {
            return Err(invalid("Road geometry does not match its control points"));
        }
    }
    let min_chord = if guided { 1e-9 } else { 1. - 1e-7 };
    let min_radius = if guided { WIDTH + 2.5 } else { WIDTH + 6. };
    let mut bounds = [(f64::INFINITY, f64::NEG_INFINITY); 2];
    let mut previous: Option<(f64, f64, f64, f64)> = None;
    for &g in &r.geometries {
        let k = curvature(g).abs();
        if k > 0. {
            let inside = if curvature(g) > 0. { &s.left } else { &s.right };
            let max_span: f64 = inside
                .iter()
                .map(|l| {
                    l.widths
                        .iter()
                        .enumerate()
                        .filter_map(|(i, w)| {
                            let start = w.s0.max(g.s);
                            let end = l
                                .widths
                                .get(i + 1)
                                .map_or(r.length, |p| p.s0)
                                .min(g.s + g.length);
                            (start <= end).then(|| w.eval(start).max(w.eval(end)))
                        })
                        .fold(0., f64::max)
                })
                .sum();
            if max_span * k >= 1. - 1e-8 {
                return Err(invalid(
                    "The inside sidewalk folds. Increase the radius or narrow the lanes",
                ));
            }
        }
        let (x, y, hdg) = intersection::pose(g, g.length);
        let valid = match g.kind {
            PlanGeometryKind::Line => true,
            PlanGeometryKind::Arc { .. } => {
                (1e-12..=1. / min_radius + 1e-12).contains(&k)
                    && k * g.length < std::f64::consts::PI
            }
            _ => false,
        };
        if !valid || !(min_chord..=5000. + 1e-7).contains(&(x - g.x).hypot(y - g.y)) {
            return Err(invalid("Invalid local street segment"));
        }
        if let Some((px, py, ph, at)) = previous {
            let turn: f64 = g.hdg - ph;
            if (g.x - px).hypot(g.y - py) > 1e-7
                || turn.sin().atan2(turn.cos()).abs() > 1e-8
                || (g.s - at).abs() > 1e-8
            {
                return Err(invalid(
                    "Street segments must share an endpoint and tangent",
                ));
            }
        } else if g.s != 0. {
            return Err(invalid("Street must start at station zero"));
        }
        previous = Some((x, y, hdg, g.s + g.length));
        let sagitta = if k == 0. {
            0.
        } else {
            2. * (k * g.length / 4.).sin().powi(2) / k
        };
        let margin = section::span(r) + sagitta;
        for ((lo, hi), (a, b)) in bounds.iter_mut().zip([(g.x, x), (g.y, y)]) {
            *lo = lo.min(a.min(b) - margin);
            *hi = hi.max(a.max(b) + margin);
        }
    }
    Ok(bounds)
}

fn clipped(source: &RoadSpec, start: f64, end: f64) -> Vec<PlanGeometry> {
    source
        .geometries
        .iter()
        .filter_map(|&g| {
            let lo = g.s.max(start);
            let hi = (g.s + g.length).min(end);
            if hi - lo <= 1e-9 {
                return None;
            }
            let (x, y, hdg) = intersection::pose(g, lo - g.s);
            Some(PlanGeometry {
                s: lo - start,
                x,
                y,
                hdg,
                length: hi - lo,
                kind: g.kind,
            })
        })
        .collect()
}

pub(crate) fn segment(
    source: &RoadSpec,
    index: usize,
    start: f64,
    end: f64,
) -> Result<RoadSpec, CoreError> {
    let mut part = source.clone();
    part.auto_junctions = false;
    part.junction_crosswalk_width = None;
    part.control_points.clear();
    part.corner_radii.clear();
    part.tangents.clear();
    if index > 0 {
        part.id = format!("{}@{index}", source.id);
    }
    part.geometries = clipped(source, start, end);
    part.length = end - start;
    part.objects = source
        .objects
        .iter()
        .filter(|w| w.s >= start && w.s <= end)
        .map(|w| RoadObjectSpec {
            s: w.s - start,
            ..w.clone()
        })
        .collect();
    // A record active before the cut becomes the first record of the new piece.
    let first = part
        .types
        .partition_point(|t| t.s <= start)
        .saturating_sub(1);
    part.types.drain(..first);
    part.types.retain(|t| t.s < end);
    for t in &mut part.types {
        t.s = (t.s - start).max(0.);
    }
    let section = &mut part.lane_sections[0];
    for l in section.left.iter_mut().chain(&mut section.right) {
        if l.lane_type == "driving" {
            let first = l
                .widths
                .partition_point(|w| w.s0 <= start)
                .saturating_sub(1);
            l.widths.drain(..first);
            l.widths.retain(|w| w.s0 <= end);
            for w in &mut l.widths {
                w.s0 = (w.s0 - start).max(0.);
            }
        }
        let first = l
            .speeds
            .partition_point(|v| v.s_offset <= start)
            .saturating_sub(1);
        l.speeds.drain(..first);
        l.speeds.retain(|v| v.s_offset < end);
        for v in &mut l.speeds {
            v.s_offset = (v.s_offset - start).max(0.);
        }
    }
    Ok(part)
}

// Break longitudinal paint at crossings and at the upstream face of a stop
// bar. Only the incoming carriageway reaches that bar. Keep curb lines intact.
fn trim_dividers(road: &mut RoadSpec) {
    let section = &mut road.lane_sections[0];
    let left = section.left.len() - 2;
    let right = section.right.len() - 2;
    for lane in section
        .center
        .iter_mut()
        .chain(&mut section.left[..left])
        .chain(&mut section.right[..right])
    {
        let marks = &mut lane.road_marks;
        let Some(style) = marks.first().cloned() else {
            continue;
        };
        let mut gaps: Vec<(f64, f64)> = Vec::new();
        for o in &road.objects {
            let (start, end) = if o.object_type == "crosswalk" {
                let half = o.width * 0.5 + 0.5;
                (o.s - half, o.s + half)
            } else if o.pavement == Some(movara_core::road_layout::PavementKind::StopLine)
                && f64::from(lane.id) * o.t >= 0.
            {
                if o.t > 0. {
                    (0., o.s + o.width * 0.5)
                } else {
                    (o.s - o.width * 0.5, road.length)
                }
            } else {
                continue;
            };
            gaps.push((start.max(0.), end.min(road.length)));
        }
        if gaps.is_empty() {
            continue;
        }
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        marks.clear();
        let mut resume = 0.;
        for (start, end) in gaps {
            if start > resume + 1e-8 {
                let mut paint = style.clone();
                paint.s_offset = resume;
                marks.push(paint);
                let mut gap = style.clone();
                gap.s_offset = start;
                gap.kind = "none".into();
                gap.lines.clear();
                marks.push(gap);
            }
            resume = resume.max(end);
        }
        if resume < road.length - 1e-8 {
            marks.push(movara_core::road_layout::RoadMarkSpec {
                s_offset: resume,
                ..style
            });
        }
    }
}

// The two stop lines delimit the portion available for mid-block crossings.
fn check_approach_space(part: &RoadSpec) -> Result<(), CoreError> {
    let mut lo = 0.;
    let mut hi = part.length;
    for signal in &part.signals {
        if signal.orientation == "-" {
            lo = signal.s + 0.5;
        } else {
            hi = signal.s - 0.5;
        }
    }
    if lo > hi
        || part
            .objects
            .iter()
            .filter(|w| w.object_type == "crosswalk")
            .any(|w| {
                let a = w.s - w.width / 2.;
                let b = w.s + w.width / 2.;
                if w.id.starts_with("crossing-") {
                    a < lo || b > hi
                } else if w.id.ends_with(":start") {
                    b > hi
                } else {
                    a < lo
                }
            })
    {
        return Err(invalid(
            "Leave room between stop lines and adjacent crossings",
        ));
    }
    Ok(())
}

fn attach(part: &mut RoadSpec, at_start: bool, junction: &str, walk: Option<f64>, offset: f64) {
    let link = Some(RoadLinkTarget {
        element_type: LinkElementType::Junction,
        element_id: junction.into(),
        contact_point: None,
    });
    let station = |d: f64| if at_start { d } else { part.length - d };
    if at_start {
        part.predecessor = link
    } else {
        part.successor = link
    }
    if let Some(width) = walk {
        part.objects.push(street_crossing(
            format!(
                "walk-{}:{junction}:{}",
                part.id,
                if at_start { "start" } else { "end" }
            ),
            station(offset + width / 2.),
            width,
        ));
    }
}

// Offset the original primitives for the through lane, including any
// curvature changes inside the intersection. Reverse positive-ID lanes.
fn through(a: &Arm, b: &Arm, src: i32) -> Vec<PlanGeometry> {
    let mut path = clipped(a.source, a.station.min(b.station), a.station.max(b.station));
    let reverse = a.inbound > 0;
    if reverse {
        path.reverse();
    }
    let cross = &a.source.lane_sections[0];
    let lanes = if src > 0 { &cross.left } else { &cross.right };
    let index = src.unsigned_abs() as usize - 1;
    let offset = f64::from(a.inbound)
        * (section::carriageway(&lanes[..index], a.station)
            + section::width_at(&lanes[index], a.station) / 2.);
    let mut at = 0.;
    for g in &mut path {
        let k = curvature(*g);
        let factor = 1. - offset * k;
        let (x, y, h) = intersection::pose(*g, if reverse { g.length } else { 0. });
        g.x = x - offset * h.sin();
        g.y = y + offset * h.cos();
        g.hdg = h + if reverse { std::f64::consts::PI } else { 0. };
        g.s = at;
        g.length *= factor;
        if k != 0. {
            g.kind = PlanGeometryKind::Arc {
                curvature: if reverse { -k } else { k } / factor,
            };
        }
        at += g.length;
    }
    path
}

// Search upstream from the stop line. A short approach or crosswalk
// can leave too little room to paint an arrow without obscuring other marks.
fn direction_arrow(road: &mut RoadSpec, inbound: i32, allowed: [bool; 3]) -> Result<(), CoreError> {
    use movara_core::road_layout::PavementKind::*;
    let kind = match allowed {
        [true, false, false] => ArrowLeft,
        [false, true, false] => ArrowThrough,
        [false, false, true] => ArrowRight,
        [true, true, false] => ArrowLeftThrough,
        [false, true, true] => ArrowThroughRight,
        [true, false, true] => ArrowLeftRight,
        [true, true, true] => ArrowLeftThroughRight,
        [false, false, false] => return Err(invalid("Keep at least one exit open per approach")),
    };
    let start = inbound > 0;
    let station = |distance| {
        if start {
            distance
        } else {
            road.length - distance
        }
    };
    let line = road
        .objects
        .iter()
        .find(|o| o.pavement == Some(StopLine) && o.t * f64::from(inbound) > 0.);
    let edge = line.map_or(0., |o| station(o.s) + o.width / 2.);
    let length = 4.;
    for i in 0..=24 {
        let d = edge + 1. + length / 2. + f64::from(i) * 0.5;
        if d + length / 2. + 0.5 > road.length {
            break;
        }
        let s = station(d);
        if road.objects.iter().any(|w| {
            w.object_type == "crosswalk" && (s - w.s).abs() < (length + w.width) / 2. + 0.5
        }) {
            continue;
        }
        let center = road.eval_lane_center(0, inbound, s)?;
        if center.width < 2.8 || center.curvature.abs() > 0.08 {
            continue;
        }
        let reference = road.eval_reference_line(s)?;
        road.objects.push(RoadObjectSpec {
            id: format!("guide:{}:{inbound}", road.id),
            name: "Direction arrow".into(),
            outlines: vec![],
            object_type: "roadMark".into(),
            pavement: Some(kind),
            s,
            t: (center.position.y - reference.position.y) * reference.heading.cos()
                - (center.position.x - reference.position.x) * reference.heading.sin(),
            z_offset: 0.,
            hdg: center.heading - reference.heading,
            length,
            width: 2.2,
            height: 0.,
        });
        break;
    }
    Ok(())
}

// The connector reference follows the vehicle path. Interpolate the
// pavement width with zero end slopes and keep that path centred.
fn connector_width(link: &mut RoadSpec, from: f64, to: f64) -> Result<(), CoreError> {
    let widths = if (from - to).abs() < 1e-8 {
        section::widths(&[[0., from]], link.length)?
    } else {
        section::widths(&[[0., from], [link.length, to]], link.length)?
    };
    link.lane_offsets = widths
        .iter()
        .map(|p| CubicPoly {
            s0: p.s0,
            a: p.a / 2.,
            b: p.b / 2.,
            c: p.c / 2.,
            d: p.d / 2.,
        })
        .collect();
    link.lane_sections[0].right[0].widths = widths;
    Ok(())
}

fn connect(
    junction: &mut JunctionSpec,
    roads: &mut [RoadSpec],
    arms: &mut [Arm],
    settings: Option<&crate::project::JunctionSettings>,
    out: &mut Vec<RoadSpec>,
) -> Result<(), CoreError> {
    // Bearings point away from the node. In right-hand traffic the next arm
    // counterclockwise shares the curb with the inbound lane of this arm.
    arms.sort_by(|a, b| a.bearing.total_cmp(&b.bearing));
    let mut prohibited = settings.map(|s| s.prohibited.clone()).unwrap_or_default();
    let same_axis = |a: &Arm, b: &Arm| a.source.id == b.source.id && a.visit == b.visit;
    let branch = |a: &Arm| arms.iter().filter(|b| same_axis(a, b)).count() == 1;
    for (i, a) in arms.iter().enumerate() {
        let incoming = section::counts(&roads[a.road])[usize::from(a.inbound > 0)];
        for rank in 1..=incoming as i32 {
            let src = a.inbound * rank;
            let mut allowed = [false; 3];
            for (j, b) in arms.iter().enumerate() {
                if i == j {
                    continue;
                }
                let from = &roads[a.road];
                let to = &roads[b.road];
                let outgoing = section::counts(to)[usize::from(b.inbound < 0)];
                let straight = same_axis(a, b);
                let left = (b.bearing - a.bearing).sin() < 0.;
                let (direction, slot) = if straight {
                    ("Through", 1)
                } else if left {
                    ("Left", 0)
                } else {
                    ("Right", 2)
                };
                // Keep through traffic in its lane. At a T, divide the branch
                // from the median outward between the two turning directions.
                let targets = if straight {
                    rank..=rank
                } else {
                    let eligible = if branch(a) {
                        branch_lanes(incoming, left).contains(&rank)
                    } else if left {
                        rank == 1
                    } else {
                        rank == incoming as i32
                    };
                    if !eligible {
                        continue;
                    }
                    if branch(b) {
                        branch_lanes(outgoing, left)
                    } else {
                        let depth = if left {
                            rank
                        } else {
                            incoming as i32 - rank + 1
                        };
                        let d = depth.min(outgoing as i32);
                        let n = if left { d } else { outgoing as i32 - d + 1 };
                        n..=n
                    }
                };
                for target in targets {
                    let dst = -b.inbound * target;
                    if straight {
                        let connector =
                            connection_road(&junction.id, from, src, to, dst, through(a, b, src));
                        record_connection(junction, out, from, src, connector);
                    } else {
                        add_connection(junction, out, from, src, to, dst)?;
                    }
                    let link = out.last_mut().unwrap();
                    let width = |arm: &Arm, id: i32| {
                        let cross = &arm.source.lane_sections[0];
                        let side = if id > 0 { &cross.left } else { &cross.right };
                        section::width_at(&side[id.unsigned_abs() as usize - 1], arm.station)
                    };
                    connector_width(link, width(a, src), width(b, dst))?;
                    let connection = junction.connections.last_mut().unwrap();
                    let extra = if branch(b) && target != if left { 1 } else { outgoing as i32 } {
                        format!(":to{target}")
                    } else {
                        String::new()
                    };
                    connection.id = format!("{}:{}:{src}{extra}:{direction}", a.source.id, a.visit);
                    if prohibited.remove(&connection.id) {
                        connection.lane_links.clear();
                        link.lane_sections[0].right[0].lane_type = "restricted".into();
                    } else {
                        allowed[slot] = true;
                    }
                    if j == (i + 1) % arms.len()
                        && rank == incoming as i32
                        && target == outgoing as i32
                    {
                        let mut sidewalk = from.lane_sections[0].right.last().unwrap().clone();
                        sidewalk.id = -2;
                        sidewalk.predecessor_id = Some(src + a.inbound);
                        sidewalk.successor_id = Some(dst - b.inbound);
                        link.lane_sections[0].right.push(sidewalk);
                    }
                    if straight {
                        let section = &from.lane_sections[0];
                        let lane = if src > 0 {
                            &section.left
                        } else {
                            &section.right
                        };
                        let at = if src > 0 { 0. } else { from.length };
                        if let Some(t) = from.types.iter().rev().find(|t| t.s <= at) {
                            link.types
                                .push(movara_core::road_layout::RoadType { s: 0., ..t.clone() });
                        }
                        if let Some(v) = lane[rank as usize - 1]
                            .speeds
                            .iter()
                            .rev()
                            .find(|v| v.s_offset <= at)
                        {
                            link.lane_sections[0].right[0].speeds.push(
                                movara_core::road_layout::LaneSpeed {
                                    s_offset: 0.,
                                    mps: v.mps,
                                },
                            );
                        }
                    }
                }
            }
            direction_arrow(&mut roads[a.road], src, allowed)?;
        }
    }
    if !prohibited.is_empty() {
        return Err(invalid("Unknown movement at generated junction"));
    }
    Ok(())
}

pub(crate) fn resolve<'a>(
    layout: &'a RoadLayout,
    controls: &std::collections::BTreeMap<String, crate::project::JunctionSettings>,
) -> Result<Cow<'a, RoadLayout>, CoreError> {
    if !layout.roads.iter().any(|r| r.auto_junctions) {
        return Ok(Cow::Borrowed(layout));
    }
    layout.validate_parameters()?;
    let axes: Vec<_> = layout.roads.iter().filter(|r| r.auto_junctions).collect();
    let mut cuts = vec![Vec::new(); axes.len()];
    let mut nodes = Vec::new();
    let mut joins = vec![];
    let mut trims = vec![[None; 2]; axes.len()];
    let mut ends = vec![[usize::MAX; 2]; axes.len()];
    let bounds = axes
        .iter()
        .map(|r| validate_axis(r))
        .collect::<Result<Vec<_>, _>>()?;
    for (i, a) in axes.iter().enumerate() {
        if closed(a) {
            joins.push(joins::Join {
                a: joins::End { axis: i, side: 1 },
                b: joins::End { axis: i, side: 0 },
                trim: 0.,
            });
        }
        for (j, b) in axes[..=i].iter().enumerate() {
            if bounds[i]
                .into_iter()
                .zip(bounds[j])
                .any(|((lo, hi), (start, end))| hi < start || end < lo)
            {
                continue;
            }
            let hits = if i == j {
                intersection::self_crossings(a)?
            } else {
                crossings(a, b)?
            };
            for (ordinal, [s, t]) in hits.into_iter().enumerate() {
                let x = a.eval_reference_line(s)?.heading;
                let y = b.eval_reference_line(t)?.heading;
                let end_a = s == 0. || s == a.length;
                let end_b = t == 0. || t == b.length;
                if (end_a && closed(a)) || (end_b && closed(b)) {
                    return Err(invalid("Move the junction away from the loop seam"));
                }
                if end_a && end_b {
                    let a_end = joins::End {
                        axis: i,
                        side: usize::from(s > 0.),
                    };
                    let b_end = joins::End {
                        axis: j,
                        side: usize::from(t > 0.),
                    };
                    let join = joins::Join::new(a_end, b_end, x, y, section::bend_radius(a, s))?;
                    for e in [a_end, b_end] {
                        if trims[e.axis][e.side].replace(join.trim).is_some() {
                            return Err(invalid(
                                "Only two roads can meet end to end. Use a through street for a junction",
                            ));
                        }
                    }
                    joins.push(join);
                    continue;
                }
                let angle = (x - y).sin().abs().min(1.).asin();
                let width = section::widest_side(a, s).max(section::widest_side(b, t));
                let suffix = if ordinal == 0 {
                    String::new()
                } else {
                    format!(":{ordinal}")
                };
                let id = format!("auto:{}+{}{suffix}", b.id, a.id);
                let geometry = controls
                    .get(&id)
                    .and_then(|c| c.geometry)
                    .unwrap_or_default();
                geometry.validate()?;
                let setback = (geometry.clearance + width) / (angle / 2.).tan();
                // Put the phase boundary halfway between the two undirected axes.
                // A fixed 45° world boundary can assign both streets the same green.
                use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
                let bisector = x + (y - x).rem_euclid(PI) / 2.;
                // Each approach must remain in its own signal sector.
                if [(a, s), (b, t)].into_iter().any(|(r, at)| {
                    [-1., 1.].iter().any(|sign| {
                        let far = at + sign * setback;
                        clipped(r, at.min(far), at.max(far))
                            .iter()
                            .map(|g| curvature(*g).abs() * g.length)
                            .sum::<f64>()
                            >= angle * 0.4
                    })
                }) {
                    return Err(invalid(
                        "Bend too tight for this junction. Increase the radius or move the intersection",
                    ));
                }
                let junction = nodes.len();
                nodes.push((
                    JunctionSpec {
                        signal_heading: bisector.rem_euclid(FRAC_PI_2) - FRAC_PI_4,
                        id,
                        name: format!("Junction {} + {}{suffix}", b.id, a.id),
                        connections: vec![],
                    },
                    Vec::new(),
                    end_a || end_b,
                ));
                for (k, at, visit) in [(i, s, 0), (j, t, usize::from(i == j))] {
                    cuts[k].push(Cut {
                        visit,
                        at,
                        setback,
                        junction: Some(junction),
                    });
                }
            }
        }
    }
    let mut resolved = RoadLayout {
        name: layout.name.clone(),
        roads: vec![],
        junctions: layout.junctions.clone(),
    };
    let mut axes_cuts = cuts.into_iter().enumerate();
    let mut imported = vec![];
    for source in &layout.roads {
        if !source.auto_junctions {
            if !source.reference_controls.is_empty() {
                imported.push(resolved.roads.len());
            }
            resolved.roads.push(source.clone());
            continue;
        }
        let (axis, mut cuts) = axes_cuts.next().unwrap();
        let [lo, hi] = trims[axis].map(|d| d.unwrap_or(0.));
        if source.length - lo - hi < 0.1 {
            return Err(invalid(
                "Road too short for the corner. Move an endpoint farther away",
            ));
        }
        // Only constant profiles can continue across a trimmed interval.
        let mut reserved = Vec::new();
        if trims[axis][0].is_some() {
            reserved.push((0., lo));
        }
        if trims[axis][1].is_some() {
            reserved.push((source.length - hi, source.length));
        }
        for cut in &cuts {
            reserved.push((
                (cut.at - cut.setback).max(0.),
                (cut.at + cut.setback).min(source.length),
            ));
        }
        tapers::add_cuts(source, &mut cuts, &mut reserved)?;
        let s = &source.lane_sections[0];
        for &(a, b) in &reserved {
            for l in s
                .left
                .iter()
                .chain(&s.right)
                .filter(|l| l.lane_type == "driving")
            {
                for (i, p) in l.widths.iter().enumerate() {
                    let end = l.widths.get(i + 1).map_or(source.length, |p| p.s0);
                    if end > a && p.s0 < b && (p.c != 0. || p.d != 0.) {
                        return Err(invalid(
                            "Keep width transitions outside joins and junctions",
                        ));
                    }
                }
            }
        }
        for w in &source.objects {
            let half = 0.5 * w.width + 0.5;
            if w.s < half
                || w.s + half > source.length
                || reserved
                    .iter()
                    .any(|&(a, b)| w.s + half > a && w.s - half < b)
            {
                return Err(invalid(
                    "Keep manual crosswalks away from road ends and junctions",
                ));
            }
        }
        ends[axis][0] = resolved.roads.len();
        if cuts.is_empty() {
            let mut road = segment(source, 0, lo, source.length - hi)?;
            section::finish_walks(&mut road)?;
            trim_dividers(&mut road);
            ends[axis][1] = resolved.roads.len();
            resolved.roads.push(road);
            continue;
        }
        if cuts.iter().any(|c| {
            (c.at == 0. && trims[axis][0].is_some())
                || (c.at == source.length && trims[axis][1].is_some())
        }) {
            return Err(invalid("A joined endpoint cannot also be a junction arm"));
        }
        cuts.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut index = 0;
        for i in 0..=cuts.len() {
            let prev = i.checked_sub(1).map(|x| cuts[x]);
            let next = cuts.get(i).copied();
            if i == 0 && cuts[0].at == 0. || i == cuts.len() && cuts[i - 1].at == source.length {
                continue;
            }
            let start = prev.map_or(lo, |c| c.at + c.setback);
            let end = next.map_or(source.length - hi, |c| c.at - c.setback);
            let has_transition = [prev, next]
                .into_iter()
                .flatten()
                .any(|c| c.junction.is_none());
            if has_transition && (prev.is_none() || next.is_none()) {
                if end - start < 3. - 1e-7 {
                    return Err(invalid(
                        "Leave 3 m of clear road at the end of a transition",
                    ));
                }
            } else if end - start < 10. - 1e-7 {
                if has_transition {
                    return Err(invalid("Leave 10 m between transitions and junctions"));
                }
                return Err(invalid(format!(
                    "Road {} needs 10 m of clear street beyond each junction. Extend the road or move the crossing",
                    source.id
                )));
            }
            let mut part = segment(source, index, start, end)?;
            tapers::shape(&mut part, start, end)?;
            for (cut, at_start) in [(prev, true), (next, false)] {
                let Some(cut) = cut else { continue };
                let Some(junction) = cut.junction else {
                    continue;
                };
                let (node, arms, tee) = &mut nodes[junction];
                let branch = cut.at == 0. || cut.at == source.length;
                let automatic = source.junction_crosswalk_width;
                let geometry = controls
                    .get(&node.id)
                    .and_then(|c| c.geometry)
                    .unwrap_or_default();
                attach(
                    &mut part,
                    at_start,
                    &node.id,
                    automatic,
                    geometry.crossing_offset,
                );
                let setting = controls.get(&node.id).and_then(|s| s.control);
                if setting.is_some() || !*tee || branch {
                    let stop = setting.map_or(*tee, |c| c == crate::JunctionControl::AllStop);
                    let kind = match (stop, at_start) {
                        (true, true) => Control::StopAtStart,
                        (true, false) => Control::StopAtEnd,
                        (false, true) => Control::LightAtStart,
                        (false, false) => Control::LightAtEnd,
                    };
                    control(&mut part, kind);
                    let setback = automatic.map_or(0., |width| width + geometry.crossing_offset)
                        + geometry.stop_gap;
                    if part.length < setback + 0.5 {
                        return Err(invalid("Crosswalk leaves no space for the stop line"));
                    }
                    let s = if at_start {
                        setback
                    } else {
                        part.length - setback
                    };
                    part.signals.last_mut().unwrap().s = s;
                    part.objects.last_mut().unwrap().s = s;
                    let signal = part.signals.last_mut().unwrap();
                    let line = part.objects.last_mut().unwrap();
                    let cross = &part.lane_sections[0];
                    let lanes = if at_start { &cross.left } else { &cross.right };
                    let side = if at_start { 1. } else { -1. };
                    line.length = section::carriageway(lanes, line.s);
                    line.t = side * line.length / 2.;
                    signal.t = side * (line.length + 0.75);
                }
                arms.push(Arm {
                    source,
                    visit: cut.visit,
                    station: if at_start { start } else { end },
                    road: resolved.roads.len(),
                    inbound: if at_start { 1 } else { -1 },
                    bearing: (source.eval_reference_line(cut.at)?.heading
                        + if at_start { 0. } else { std::f64::consts::PI })
                    .rem_euclid(std::f64::consts::TAU),
                });
            }
            section::finish_walks(&mut part)?;
            check_approach_space(&part)?;
            trim_dividers(&mut part);
            ends[axis][1] = resolved.roads.len();
            resolved.roads.push(part);
            if prev.is_some_and(|c| c.junction.is_none()) {
                tapers::link(&mut resolved.roads, ends[axis][1]);
            }
            index += 1;
        }
    }
    for join in joins {
        join.build(&ends, &mut resolved.roads)?;
    }
    joins::connect_imports(&axes, &ends, &imported, &mut resolved.roads)?;
    let mut links = vec![];
    for (mut node, mut arms, _) in nodes {
        let settings = controls.get(&node.id);
        connect(
            &mut node,
            &mut resolved.roads,
            &mut arms,
            settings,
            &mut links,
        )?;
        resolved.junctions.push(node);
    }
    resolved.roads.extend(links);
    Ok(Cow::Owned(resolved))
}

/// Explicit topology (e.g. an imported interchange) must never be silently
/// overwritten or crossed by a disconnected road on the same level.
pub(crate) fn check_explicit(
    layout: &RoadLayout,
    resolved: &RoadLayout,
    network: &movara_core::RoadNetwork,
) -> Result<(), CoreError> {
    let explicit: std::collections::BTreeSet<_> = layout
        .roads
        .iter()
        .filter(|r| !r.auto_junctions)
        .map(|r| &r.id)
        .collect();
    if explicit.is_empty() {
        return Ok(());
    }
    for road in layout.roads.iter().filter(|r| r.auto_junctions) {
        let joined: std::collections::BTreeSet<_> = resolved
            .roads
            .iter()
            .filter(|r| {
                r.id == road.id
                    || (r.id.split_once('@').is_some_and(|(id, _)| id == road.id)
                        && !explicit.contains(&r.id))
            })
            .flat_map(|r| [&r.predecessor, &r.successor])
            .flatten()
            .filter(|link| link.element_type == LinkElementType::Road)
            .map(|link| &link.element_id)
            .collect();
        for (g, half_width) in strips(road)? {
            let (s, c) = g.hdg.sin_cos();
            let local = |p: movara_core::Vec3| {
                let (x, y) = (p.x - g.x, p.y - g.y);
                [x * c + y * s, y * c - x * s, p.z]
            };
            let edge_hits = |a: movara_core::Vec3, b: movara_core::Vec3, seam: f64| {
                let (a, b) = (local(a), local(b));
                let (mut lo, mut hi) = (0_f64, 1_f64);
                // Contact along the boundary of a tangent continuation has zero area.
                for (i, (min, max)) in [
                    (seam, g.length - seam),
                    (-half_width, half_width),
                    (-4.99, 4.99),
                ]
                .into_iter()
                .enumerate()
                {
                    let d = b[i] - a[i];
                    if d.abs() < 1e-10 {
                        if a[i] < min || a[i] > max {
                            return false;
                        }
                    } else {
                        let (u, v) = ((min - a[i]) / d, (max - a[i]) / d);
                        lo = lo.max(u.min(v));
                        hi = hi.min(u.max(v));
                    }
                }
                lo <= hi
            };
            for surface in network
                .road_surfaces
                .iter()
                .filter(|s| explicit.contains(&s.key.road_id))
            {
                let seam = if joined.contains(&surface.key.road_id) {
                    1e-7
                } else {
                    0.
                };
                let inner = &surface.inner_boundary;
                let outer = &surface.outer_boundary;
                if inner
                    .iter()
                    .zip(outer)
                    .any(|(&a, &b)| edge_hits(a, b, seam))
                    || [inner, outer].iter().any(|line| {
                        line.windows(2)
                            .any(|pair| edge_hits(pair[0], pair[1], seam))
                    })
                {
                    return Err(invalid(format!(
                        "Road {} overlaps existing road {}. Automatic junctions require two drawn streets",
                        road.id, surface.key.road_id
                    )));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LayoutEdit, ProjectAction, RoadProject, straight_street};
    use movara_core::{OpenWorldTraffic, RoadNetwork, SidewalkPosition, TrafficFlowConfig};

    fn add(
        p: &mut RoadProject,
        a: [f64; 2],
        b: [f64; 2],
        walk: bool,
    ) -> Result<RoadNetwork, CoreError> {
        let road = straight_street(p.layout().roads.len() as i64 + 1, a, b, walk)?;
        Ok(p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::AddRoad {
                road: Box::new(road),
                index: None,
            }]),
        )?
        .unwrap())
    }

    #[test]
    fn unreachable_exit_does_not_spawn_traffic_in_the_junction() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Dead exit".into());
        add(&mut p, [-80., 0.], [80., 0.], false)?;
        add(&mut p, [0., -80.], [0., 80.], false)?;
        let net = p
            .transact(
                p.base(),
                ProjectAction::Apply(vec![LayoutEdit::JunctionTurns {
                    id: "auto:1+2".into(),
                    prohibited: ["1:0:-1:Through", "2:0:-1:Right", "2:0:1:Left"]
                        .map(String::from)
                        .into(),
                }]),
            )?
            .unwrap();
        let east = net
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == "1@1" && l.key.lane_id == -1)
            .unwrap();
        assert!(east.predecessors.is_empty());
        assert!(!net.entry_lanes.contains(&east.index));
        assert_eq!(net.entry_lanes.len(), 4);
        Ok(())
    }

    #[test]
    fn closing_a_turn_keeps_the_sidewalk_and_survives_history() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Turns".into());
        add(&mut p, [-80., 0.], [80., 0.], true)?;
        add(&mut p, [0., -80.], [0., 80.], true)?;
        let id = p.resolved_layout()?.junctions[0].id.clone();
        let block = |dirs: &[&str]| {
            ProjectAction::Apply(vec![LayoutEdit::JunctionTurns {
                id: id.clone(),
                prohibited: dirs.iter().map(|d| format!("1:0:-1:{d}")).collect(),
            }])
        };
        let net = p.transact(p.base(), block(&["Right"]))?.unwrap();
        let lane = net
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == "1" && l.key.lane_id == -1)
            .unwrap();
        assert_eq!(lane.successors.len(), 2);
        let resolved = p.resolved_layout()?;
        assert_eq!(
            resolved.junctions[0]
                .connections
                .iter()
                .map(|c| c.lane_links.len())
                .sum::<usize>(),
            11
        );
        assert_eq!(net.driving_lanes.len(), 19);
        assert_eq!(net.sidewalk_links.len(), 8);
        assert_eq!(net.crosswalks.len(), 4);
        assert_eq!(net.signalized_junctions.len(), 1);
        assert!(
            p.transact(p.base(), block(&["Through", "Left", "Right"]))
                .is_err()
        );
        assert!(p.transact(p.base(), block(&["Unknown"])).is_err());
        let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(p.compile()?.unwrap().driving_lanes.len(), 19);
        assert_eq!(
            p.transact(p.base(), ProjectAction::Undo)?
                .unwrap()
                .driving_lanes
                .len(),
            20
        );
        assert_eq!(
            p.transact(p.base(), ProjectAction::Redo)?
                .unwrap()
                .driving_lanes
                .len(),
            19
        );
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::RemoveRoad { id: "2".into() }]),
        )?;
        assert_eq!(
            p.transact(p.base(), ProjectAction::Undo)?
                .unwrap()
                .driving_lanes
                .len(),
            19
        );
        Ok(())
    }

    #[test]
    fn shared_endpoint_keeps_the_other_roads_radius_and_controls() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Corner".into());
        add(&mut p, [-90., 0.], [0., 0.], false)?;
        add(&mut p, [0., 0.], [80., 0.], true)?;
        let path = |id: &str, points, radii| {
            ProjectAction::Apply(vec![LayoutEdit::StreetPath {
                tangents: vec![],
                id: id.into(),
                points,
                radii,
            }])
        };
        p.transact(
            p.base(),
            path("2", vec![[0., 0.], [80., 0.], [80., 80.]], vec![Some(18.)]),
        )?;
        p.transact(p.base(), path("1", vec![[-90., 0.], [5., -20.]], vec![]))?;
        let r = &p.layout().roads[1];
        assert_eq!(r.corner_radii, [Some(18.)]);
        assert_eq!(r.control_points, [[5., -20.], [80., 0.], [80., 80.]]);
        assert_eq!(r.junction_crosswalk_width, Some(3.));
        Ok(())
    }

    #[test]
    fn shared_endpoint_reshapes_both_streets_in_one_edit() -> Result<(), CoreError> {
        for front in [false, true] {
            for reverse in [false, true] {
                let mut p = RoadProject::blank("Shared".into());
                let (a, b, c) = ([-90., 0.], [0., 0.], [0., 90.]);
                let (start, end) = if front { (b, a) } else { (a, b) };
                add(&mut p, start, end, false)?;
                let (s, t) = if reverse { (c, b) } else { (b, c) };
                add(&mut p, s, t, true)?;
                let old = p.layout().clone();
                let reshape = |q| {
                    ProjectAction::Apply(vec![LayoutEdit::StreetPath {
                        tangents: vec![],
                        id: "1".into(),
                        points: if front { vec![q, a] } else { vec![a, q] },
                        radii: vec![],
                    }])
                };
                assert!(p.transact(p.base(), reshape(c)).is_err());
                assert_eq!(p.layout(), &old);
                let q = [15., 10.];
                let net = p.transact(p.base(), reshape(q))?.unwrap();
                assert_eq!(net.driving_lanes.len(), 6);
                let neighbor = &p.layout().roads[1];
                let pos = neighbor
                    .eval_reference_line(if reverse { neighbor.length } else { 0. })?
                    .position;
                assert!((pos.x - q[0]).hypot(pos.y - q[1]) < 1e-7);
                let moved = p.layout().clone();
                p.transact(p.base(), ProjectAction::Undo)?;
                assert_eq!(p.layout(), &old);
                p.transact(p.base(), ProjectAction::Redo)?;
                assert_eq!(p.layout(), &moved);
            }
        }
        Ok(())
    }

    #[test]
    fn self_crossing_has_two_passages_and_one_junction() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Loop".into());
        add(&mut p, [-80., -80.], [80., 80.], true)?;
        let net = p
            .transact(
                p.base(),
                ProjectAction::Apply(vec![LayoutEdit::StreetPath {
                    tangents: vec![],
                    id: "1".into(),
                    points: vec![[-80., -80.], [80., 80.], [-80., 80.], [80., -80.]],
                    radii: vec![],
                }]),
            )?
            .unwrap();
        assert_eq!(p.layout().roads.len(), 1);
        assert_eq!(net.junction_centers.len(), 1);
        assert_eq!(net.signalized_junctions.len(), 1);
        assert_eq!(net.crosswalks.len(), 4);
        assert_eq!(net.sidewalk_links.len(), 8);
        let connectors: Vec<_> = net
            .driving_lanes
            .iter()
            .filter(|l| l.is_junction_lane)
            .collect();
        assert_eq!(connectors.len(), 12);
        for lane in connectors {
            assert_eq!(lane.predecessors.len(), 1);
            assert_eq!(lane.successors.len(), 1);
            assert!(lane.length < 40.);
        }
        assert_eq!(
            net.driving_lanes
                .iter()
                .filter(|l| l.successors.len() == 3)
                .count(),
            4
        );
        assert!(
            p.transact(p.base(), ProjectAction::Undo)?
                .unwrap()
                .junction_centers
                .is_empty()
        );
        assert_eq!(
            p.transact(p.base(), ProjectAction::Redo)?
                .unwrap()
                .junction_centers
                .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn crossing_is_one_edit_with_driving_and_walking_connections() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Cross".into());
        let original = add(&mut p, [-80., 0.], [80., 0.], true)?;
        let net = add(&mut p, [0., -80.], [0., 80.], true)?;
        assert_eq!(p.layout().roads.len(), 2);
        assert_eq!(net.junction_centers.len(), 1);
        assert_eq!(net.sidewalk_links.len(), 8);
        assert_eq!(net.crosswalks.len(), 4);
        let yellow = net
            .road_markings
            .iter()
            .filter(|m| m.spec.color == "yellow" && m.spec.kind == "solid")
            .collect::<Vec<_>>();
        assert_eq!(yellow.len(), 4);
        assert!(yellow.iter().all(|m| (m.length - 65.8).abs() < 1e-6));
        assert_eq!(net.signalized_junctions.len(), 1);
        assert_eq!(net.driving_lanes.len(), 20);
        let mut inbound = 0;
        for lane in &net.driving_lanes {
            if lane.is_junction_lane {
                assert_eq!(lane.predecessors.len(), 1);
                assert_eq!(lane.successors.len(), 1);
            } else if !lane.successors.is_empty() {
                inbound += 1;
                assert_eq!(lane.successors.len(), 3);
            }
        }
        assert_eq!(inbound, 4);
        let mut world = OpenWorldTraffic::new_with_clear_junctions(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 18,
                target_pedestrian_count: Some(1),
                ..Default::default()
            },
            42,
        )?;
        let point = |sidewalk| SidewalkPosition { sidewalk, s: 3. };
        for i in 1..8 {
            world.pedestrian_route(point(0), point(i))?;
        }
        assert!(
            world
                .vehicles()
                .iter()
                .all(|v| !world.network().driving_lanes[v.lane_index].is_junction_lane)
        );
        let mut entered = false;
        let mut exited = false;
        for _ in 0..2000 {
            world.step(0.02)?;
            for v in world.vehicles() {
                let lane = &world.network().driving_lanes[v.lane_index];
                entered |= lane.is_junction_lane;
                exited |=
                    !lane.is_junction_lane && !lane.predecessors.is_empty() && v.s_along_lane > 3.;
            }
        }
        assert!(entered && exited);
        let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        let undone = p.transact(p.base(), ProjectAction::Undo)?.unwrap();
        assert_eq!(undone.driving_lanes.len(), original.driving_lanes.len());
        assert!(undone.crosswalks.is_empty());
        assert!(undone.junction_centers.is_empty());
        assert_eq!(
            p.transact(p.base(), ProjectAction::Redo)?
                .unwrap()
                .crosswalks
                .len(),
            4
        );
        Ok(())
    }

    #[test]
    fn angles_and_tees_have_continuous_paths() -> Result<(), CoreError> {
        for (a, b, legs) in [
            ([-60., -60.], [60., 60.], 4),
            ([0., 0.], [0., 80.], 3),
            ([40., -80.], [0., 0.], 3),
        ] {
            let mut p = RoadProject::blank("Test".into());
            add(&mut p, [-80., 0.], [80., 0.], false)?;
            let net = add(&mut p, a, b, false)?;
            assert_eq!(net.sidewalk_links.len(), legs * 2);
            assert_eq!(net.driving_lanes.len(), legs * (legs + 1));
            assert!(net.crosswalks.is_empty());
            if legs == 4 {
                let j = &net.signalized_junctions[0];
                assert_eq!((j.ns_entrances.len(), j.ew_entrances.len()), (2, 2));
                for light in &net.signals {
                    assert_eq!(
                        light.signal_group,
                        net.driving_lanes[light.lane_indices[0]].signal_group
                    );
                }
            }
            for l in &net.driving_lanes {
                for &i in &l.successors {
                    let a = l.polyline.last().unwrap();
                    let b = net.driving_lanes[i].polyline[0];
                    assert!((b.x - a.x).hypot(b.y - a.y) < 1e-6);
                }
            }
            for pair in net.sidewalk_links {
                let [a, b] = pair.map(|e| {
                    let path = &net.sidewalks[e.path];
                    if e.at_end {
                        *path.last().unwrap()
                    } else {
                        path[0]
                    }
                });
                assert!((a.x - b.x).hypot(a.y - b.y) < 1e-6);
            }
        }
        Ok(())
    }

    #[test]
    fn joining_keeps_lane_speed_overrides_and_explicit_topology_is_protected()
    -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Limits".into());
        add(&mut p, [-60., 0.], [60., 0.], false)?;
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::LaneSpeeds {
                road: "1".into(),
                section: 0,
                lane: -1,
                speeds: vec![
                    movara_core::road_layout::LaneSpeed {
                        s_offset: 0.,
                        mps: 8.,
                    },
                    movara_core::road_layout::LaneSpeed {
                        s_offset: 90.,
                        mps: 12.,
                    },
                ],
            }]),
        )?;
        let net = add(&mut p, [0., -60.], [0., 60.], false)?;
        let far = net
            .driving_lanes
            .iter()
            .find(|l| l.key.road_id == "1@1" && l.key.lane_id == -1)
            .unwrap();
        assert_eq!(far.speed_limit_at(0.), 8.);
        assert_eq!(far.speed_limit_at(25.), 12.);
        let mut p = RoadProject::blank("Explicit".into());
        let mut explicit = straight_street(1, [-60., 0.], [60., 0.], false)?;
        explicit.auto_junctions = false;
        p.transact(
            p.base(),
            ProjectAction::Apply(vec![LayoutEdit::AddRoad {
                road: Box::new(explicit),
                index: None,
            }]),
        )?;
        let before = p.clone();
        assert!(add(&mut p, [0., -60.], [0., 60.], false).is_err());
        assert_eq!(before, p);
        Ok(())
    }

    #[test]
    fn multiple_junctions_and_rejected_overlap_are_atomic() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Multiple".into());
        add(&mut p, [0., -60.], [0., 60.], true)?;
        add(&mut p, [60., -60.], [60., 60.], true)?;
        let net = add(&mut p, [-80., 0.], [120., 0.], true)?;
        assert_eq!(net.junction_centers.len(), 2);
        assert_eq!(net.crosswalks.len(), 8);
        let snapshot = p.clone();
        assert!(add(&mut p, [15., -60.], [15., 60.], true).is_err());
        assert!(add(&mut p, [0., -30.], [0., 30.], true).is_err());
        assert_eq!(p, snapshot);
        Ok(())
    }
}
