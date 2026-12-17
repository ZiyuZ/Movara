//! Add a direct merge or fork at a free carriageway end. The outer lane
//! remains open to both movements until the two pavement edges separate.
use super::*;
use movara_core::road_layout::{
    ContactPoint, JunctionConnection, JunctionLaneLink, JunctionSpec, LinkElementType,
    ObjectOutline, OutlinePoint, PavementKind, PlanGeometryKind, RoadLinkTarget, RoadMarkSpec,
    RoadSpeed,
};

fn paint(s: f64, kind: &str) -> RoadMarkSpec {
    let mut m = crate::road_project::lane(-1, kind == "solid")
        .road_marks
        .remove(0);
    m.kind = kind.into();
    m.s_offset = s;
    m
}

fn edge(length: f64, opening: f64, merge: bool) -> Vec<RoadMarkSpec> {
    if merge {
        vec![paint(0., "solid"), paint(length - opening, "none")]
    } else {
        vec![paint(0., "none"), paint(opening, "solid")]
    }
}

fn gore(ramp: &mut RoadSpec, r: f64, w: f64, merge: bool) {
    let station = |d: f64| if merge { ramp.length - d } else { d };
    let gap = |d: f64| (r - w) / (d / r).cos() - r;
    let start = r * ((r - w) / (r + 0.65)).acos();
    let end = r * ((r - w) / (r + 3.1)).acos();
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
    ramp.objects.push(movara_core::RoadObjectSpec {
        temporary: false,
        invalidated: false,
        radius: None,
        crossing_owner: None,
        id: format!("gore-{}", ramp.id),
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

fn attach(r: &mut RoadSpec, front: bool, j: &str) {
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

pub(super) fn create(
    old: &mut RoadSpec,
    first: i64,
    j: String,
    merge: bool,
    r: f64,
) -> Result<(RoadSpec, RoadSpec, JunctionSpec), CoreError> {
    let error = || invalid("Choose a free end of a divided right-hand carriageway");
    if old.auto_junctions || !old.right_hand_traffic || !(80.0..=500.).contains(&r) {
        return Err(error());
    }
    let s = if merge { 0. } else { old.length };
    let p = old.eval_reference_line(s)?;
    let sign = if merge { -1. } else { 1. };
    let (sin, cos) = p.heading.sin_cos();
    let x = p.position.x;
    let y = p.position.y;
    let through_length = 180.;
    let mut through = carriageway::extend(
        old,
        first,
        merge,
        [
            x + sign * through_length * cos,
            y + sign * through_length * sin,
        ],
    )?;
    let sec = &mut through.lane_sections[0];
    let n = sec
        .right
        .iter()
        .take_while(|l| l.lane_type == "driving")
        .count();
    if n == 0
        || sec.left.iter().any(|l| l.lane_type != "shoulder")
        || sec.right[n..].iter().any(|l| l.lane_type != "shoulder")
        || p.roll.abs() > 1e-6
    {
        return Err(error());
    }
    let w = sec.right[n - 1].widths[0].a;
    if !(2.5..=5.).contains(&w) {
        return Err(error());
    }
    let t = through.lane_offsets.first().map_or(0., |v| v.a)
        - sec.right[..n - 1]
            .iter()
            .map(|l| l.widths[0].a)
            .sum::<f64>();
    let a = x - t * sin;
    let b = y + t * cos;
    let gap = (w * (2. * r - w)).sqrt();
    let shared = r * (1. - w / r).acos();
    sec.right[n - 1].road_marks = edge(through.length, gap, merge);
    if n > 1 {
        let run = gap + if merge { 50. } else { 18. };
        sec.right[n - 2].road_marks = if merge {
            vec![paint(0., "broken"), paint(through.length - run, "solid")]
        } else {
            vec![paint(0., "solid"), paint(run, "broken")]
        };
    }
    let second = first
        .checked_add(1)
        .ok_or_else(|| invalid("No available road ID"))?;
    let mut ramp =
        carriageway::carriageway(second, [a, b], [a + cos * 100., b + sin * 100.], 1, w, 1.75)?;
    let angle = 0.55_f64;
    let h = p.heading + angle;
    let g = &mut ramp.geometries[0];
    g.x = if merge {
        a + r * (p.heading.sin() - h.sin())
    } else {
        a
    };
    g.y = if merge {
        b + r * (h.cos() - p.heading.cos())
    } else {
        b
    };
    g.hdg = if merge { h } else { p.heading };
    g.length = r * angle;
    g.kind = PlanGeometryKind::Arc { curvature: -1. / r };
    ramp.length = g.length;
    ramp.elevations = through.elevations.clone();
    if merge {
        ramp.elevations[0].a = p.position.z + ramp.length * p.pitch.tan();
    }
    ramp.types[0].kind = "rural".into();
    ramp.types[0].speed = Some(RoadSpeed::LimitMps(50. / 3.6));
    ramp.lane_sections[0].center.as_mut().unwrap().road_marks = edge(ramp.length, shared, merge);
    ramp.reference_controls = import_controls(&ramp);
    gore(&mut ramp, r, w, merge);
    attach(old, merge, &j);
    attach(&mut through, !merge, &j);
    attach(&mut ramp, !merge, &j);
    let outer = -(n as i32);
    let connection = |branch: bool, road: &RoadSpec| {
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
        context: Default::default(),
        direct: true,
        blocked_entries: Default::default(),
        id: j,
        name: if merge { "Merge" } else { "Diverge" }.into(),
        signal_heading: 0.,
        connections: vec![connection(false, &through), connection(true, &ramp)],
    };
    Ok((through, ramp, junction))
}
