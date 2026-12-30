//! Add a direct merge or fork at a station or free carriageway end. The outer lane
//! remains open to both movements until the two pavement edges separate.
use super::*;
use movara_core::road_layout::{
    ContactPoint, JunctionConnection, JunctionLaneLink, JunctionSpec, LinkElementType,
    ObjectOutline, OutlinePoint, PavementKind, PlanGeometryKind, RoadLinkTarget, RoadMarkSpec,
};
use serde::Serialize;

fn paint(s: f64, kind: &str) -> RoadMarkSpec {
    let mut m = crate::compile::construction::lane(-1, kind == "solid")
        .road_marks
        .remove(0);
    m.kind = kind.into();
    m.s_offset = s;
    m
}

pub(crate) fn edge(length: f64, opening: f64, merge: bool) -> Vec<RoadMarkSpec> {
    if merge {
        vec![paint(0., "solid"), paint(length - opening, "none")]
    } else {
        vec![paint(0., "none"), paint(opening, "solid")]
    }
}

pub(crate) const GORE_WIDTH: f64 = 3.1;

/// Project the far tip of the painted gore onto the mainline.
pub(crate) fn gore_reach(radius: f64, width: f64) -> f64 {
    ((radius + GORE_WIDTH).powi(2) - (radius - width).powi(2)).sqrt()
}

/// The ramp and the through lane initially share pavement. An untapered
/// shoulder here would put a grey strip right across the other traffic path.
/// Only replace the end profile, preserving any other ramp at the far end.
fn shoulder_end(lane: &mut AuthoredLane, length: f64, merge: bool, mut edge: Vec<(f64, f64)>) {
    let station = |d| if merge { length - d } else { d };
    let &(reach, width) = edge.last().unwrap();
    if reach >= length || lane.widths.is_empty() {
        return;
    }
    let (lo, hi) = if merge {
        (length - reach, length)
    } else {
        (0., reach)
    };
    let Some(old) = lane.widths.iter().rev().find(|p| p.s0 <= lo).copied() else {
        return;
    };
    // Do not rewrite an imported, variable-width approach.
    if old.b != 0.
        || old.c != 0.
        || old.d != 0.
        || lane.widths.iter().any(|p| p.s0 > lo && p.s0 < hi)
    {
        return;
    }
    let available = if merge {
        lo - old.s0
    } else {
        lane.widths
            .iter()
            .find(|p| p.s0 > hi)
            .map_or(length, |p| p.s0)
            - hi
    };
    let end = reach + 16_f64.min(available * 0.8);
    if end <= reach + 1e-5 {
        return;
    }
    let constant = |s0, a| CubicPoly {
        s0,
        a,
        b: 0.,
        c: 0.,
        d: 0.,
    };
    let mut widths = vec![constant(station(0.), 0.)];
    if merge {
        widths.clear();
        edge.reverse();
    }
    for pair in edge.windows(2) {
        let (start, a) = pair[0];
        let (stop, b) = pair[1];
        let s0 = station(start);
        let mut line = constant(s0, a);
        line.b = (b - a) / (station(stop) - s0);
        widths.push(line);
    }
    let mut blend = if merge {
        profile::hermite(end - reach, old.a, width, 0., 0.)
    } else {
        profile::hermite(end - reach, width, old.a, 0., 0.)
    };
    if merge {
        blend.s0 = station(end);
        widths.push(constant(station(edge.last().unwrap().0), 0.));
        lane.widths.retain(|p| p.s0 < blend.s0);
    } else {
        blend.s0 = reach;
        widths.push(constant(end, old.a));
        lane.widths.retain(|p| p.s0 > end);
    }
    lane.widths.push(blend);
    lane.widths.extend(widths);
    lane.widths.sort_by(|p, q| p.s0.total_cmp(&q.s0));
}

/// Meet on a single seam under the chevrons. The two road station
/// systems are different, one is measured along an arc, one along a line.
fn fit_shoulders(
    through: &mut AuthoredRoad,
    ramp: &mut AuthoredRoad,
    n: usize,
    r: f64,
    w: f64,
    merge: bool,
) {
    let (tl, rl) = (through.length, ramp.length);
    let Some(main) = through.lane_sections[0]
        .right
        .get_mut(n)
        .filter(|l| l.lane_type == "shoulder")
    else {
        return;
    };
    let Some(branch) = ramp.lane_sections[0]
        .left
        .first_mut()
        .filter(|l| l.lane_type == "shoulder")
    else {
        return;
    };
    let start = (1. - w / r).acos();
    let end = ((r - w) / (r + GORE_WIDTH)).acos();
    let mut straight = Vec::new();
    let mut curved = Vec::new();
    for i in 0..=12 {
        let theta = start + (end - start) * f64::from(i) / 12.;
        let gap = ((r - w) / theta.cos() - r).max(0.);
        let inside = 0.75 * gap / GORE_WIDTH;
        straight.push(((r + inside) * theta.sin(), (gap - inside) * theta.cos()));
        curved.push((r * theta, inside));
    }
    shoulder_end(main, tl, merge, straight);
    shoulder_end(branch, rl, merge, curved);
}

pub(crate) fn gore(ramp: &mut AuthoredRoad, r: f64, w: f64, merge: bool) {
    let station = |d: f64| if merge { ramp.spec.length - d } else { d };
    let gap = |d: f64| (r - w) / (d / r).cos() - r;
    let start = r * ((r - w) / (r + 0.65)).acos();
    let end = r * ((r - w) / (r + GORE_WIDTH)).acos();
    let mid = (start + end) / 2.;
    let count = (((end - start) / 2.15).round() as u64).max(3);
    let outlines = (0..count)
        .map(|i| {
            let d = start + (end - start) * (i as f64 + 0.5) / count as f64;
            let tip = d - (gap(d) * 0.38).min(0.95);
            let points = [
                (d, 0.08),
                (tip, gap(tip) / 2.),
                (d, gap(d) - 0.08),
                (d + 0.36, gap(d) - 0.08),
                (tip + 0.36, gap(tip) / 2.),
                (d + 0.36, 0.08),
            ]
            .into_iter()
            .enumerate()
            .map(|(j, (u, t))| OutlinePoint::Road {
                id: Some(6 * i + j as u64),
                s: station(u),
                t,
                dz: 0.,
                height: 0.,
            })
            .collect();
            ObjectOutline {
                id: Some(i),
                fill_type: None,
                outer: Some(true),
                closed: Some(true),
                lane_type: None,
                points,
                markings: vec![],
            }
        })
        .collect();
    ramp.spec.objects.push(movara_core::RoadObjectSpec {
        temporary: false,
        invalidated: false,
        radius: None,
        crossing_owner: None,
        id: format!("gore-{}", ramp.spec.id),
        name: "Gore".into(),
        pavement: Some(PavementKind::Gore),
        outlines,
        details: Default::default(),
        object_type: "roadMark".into(),
        s: station(mid),
        t: gap(mid) / 2.,
        z_offset: 0.,
        hdg: 0.,
        length: end - start,
        width: gap(end),
        height: 0.,
    });
}

fn attach(r: &mut AuthoredRoad, front: bool, j: &str) {
    let target = Some(RoadLinkTarget {
        element_type: LinkElementType::Junction,
        element_id: j.into(),
        contact_point: None,
    });
    if front {
        r.predecessor = target;
    } else {
        r.successor = target;
    }
    let sec = if front {
        r.lane_sections.first_mut()
    } else {
        r.lane_sections.last_mut()
    }
    .unwrap();
    for l in sec.left.iter_mut().chain(&mut sec.right) {
        if front {
            l.predecessors = Default::default();
        } else {
            l.successors = Default::default();
        }
    }
}

/// Inner edge of the outermost through lane. Both the preview and placement
/// use this frame, including the imported road's constant lateral offset.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct RampGuide {
    pub x: f64,
    pub y: f64,
    pub heading: f64,
    pub width: f64,
}

pub fn ramp_guide(main: &AuthoredRoad) -> Result<Option<RampGuide>, CoreError> {
    if !crate::compile::can_intersect_import(main)
        || main.ramp_anchor.is_some()
        || main.lane_sections.len() != 1
        || main.geometries.len() != 1
        || main.geometries[0].kind != PlanGeometryKind::Line
    {
        return Ok(None);
    }
    let sec = &main.lane_sections[0];
    let n = sec
        .right
        .iter()
        .take_while(|l| l.lane_type == "driving")
        .count();
    let constant = |p: &movara_core::road_layout::CubicPoly| p.b == 0. && p.c == 0. && p.d == 0.;
    if n == 0
        || sec
            .left
            .iter()
            .chain(&sec.right[n..])
            .any(|l| l.lane_type != "shoulder")
        || sec.right[..n]
            .iter()
            .any(|l| l.widths.len() != 1 || !constant(&l.widths[0]))
        || main.lane_offsets.len() > 1
        || !main.lane_offsets.iter().all(constant)
        || main.bank_angles.iter().any(|p| p.a != 0. || !constant(p))
    {
        return Ok(None);
    }
    let lane = main.eval_lane_center(0, -(n as i32), 0.)?;
    if !(2.5..=5.).contains(&lane.width) {
        return Ok(None);
    }
    let heading = main.geometries[0].hdg;
    Ok(Some(RampGuide {
        x: lane.position.x - heading.sin() * lane.width * 0.5,
        y: lane.position.y + heading.cos() * lane.width * 0.5,
        heading,
        width: lane.width,
    }))
}

pub(crate) fn connect(
    old: &mut AuthoredRoad,
    through: &mut AuthoredRoad,
    ramp: &mut AuthoredRoad,
    j: String,
    merge: bool,
    r: f64,
) -> Result<JunctionSpec, CoreError> {
    let sec = &mut through.spec.lane_sections[0];
    let n = sec
        .right
        .iter()
        .take_while(|l| l.lane_type == "driving")
        .count();
    if n == 0 {
        return Err(invalid("A ramp needs an outer driving lane"));
    }
    let w = ramp
        .lane_sections
        .first()
        .and_then(|section| section.right.first())
        .filter(|l| l.id == -1 && l.lane_type == "driving")
        .and_then(|l| l.widths.first())
        .map(|w| w.a)
        .filter(|w| (2.5..=5.).contains(w))
        .ok_or_else(|| invalid("A ramp needs an outer driving lane"))?;
    let gap = (w * (2. * r - w)).sqrt();
    let shared = r * (1. - w / r).acos();
    let run = gap + if merge { 50. } else { 18. };
    if through.spec.length <= run || old.length < 3. {
        return Err(invalid(
            "Move the ramp away from the road end or adjacent junction",
        ));
    }
    // Replace only the opening and the adjacent solid run, preserving distant paint.
    let protect = |marks: &mut Vec<RoadMarkSpec>, d: f64, kind: &str| {
        if merge {
            let at = through.spec.length - d;
            marks.retain(|m| m.s_offset < at);
            marks.push(paint(at, kind));
        } else {
            let mut resume = marks
                .iter()
                .rev()
                .find(|m| m.s_offset <= d)
                .cloned()
                .unwrap_or_else(|| paint(d, "none"));
            resume.s_offset = d;
            marks.retain(|m| m.s_offset > d);
            marks.splice(..0, [paint(0., kind), resume]);
        }
    };
    protect(&mut sec.right[n - 1].road_marks, gap, "none");
    if n > 1 {
        protect(&mut sec.right[n - 2].road_marks, run, "solid");
    }
    fit_shoulders(through, ramp, n, r, w, merge);
    attach(old, merge, &j);
    attach(through, !merge, &j);
    attach(ramp, !merge, &j);
    let outer = -(n as i32);
    let connection = |branch: bool, road: &AuthoredRoad| {
        let (src, dst) = if merge { (road, &*old) } else { (&*old, road) };
        let lane_links = (1..=n as i32)
            .map(|i| -i)
            .filter(|&id| !branch || id == outer)
            .map(|id| JunctionLaneLink {
                from: if branch && merge { -1 } else { id },
                to: if branch && !merge { -1 } else { id },
                overlap_zone: (id == outer).then_some(shared),
            })
            .collect();
        JunctionConnection {
            visits: [0, 0],
            id: u8::from(branch).to_string(),
            incoming_road: src.id.clone(),
            connecting_road: dst.id.clone(),
            contact_point: ContactPoint::Start,
            lane_links,
        }
    };
    let junction = JunctionSpec {
        central_island: None,
        context: Default::default(),
        direct: true,
        blocked_entries: Default::default(),
        id: j,
        name: if merge { "Merge" } else { "Diverge" }.into(),
        signal_heading: 0.,
        connections: vec![connection(false, through), connection(true, ramp)],
    };
    Ok(junction)
}
