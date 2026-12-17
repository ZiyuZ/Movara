//! Add a direct merge or fork at a station or free carriageway end. The outer lane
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

const GORE_WIDTH: f64 = 3.1;

/// Project the far tip of the painted gore onto the mainline.
pub(crate) fn gore_reach(radius: f64, width: f64) -> f64 {
    ((radius + GORE_WIDTH).powi(2) - (radius - width).powi(2)).sqrt()
}

fn gore(ramp: &mut RoadSpec, r: f64, w: f64, merge: bool) {
    let station = |d: f64| if merge { ramp.length - d } else { d };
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
    let id = first
        .checked_add(1)
        .ok_or_else(|| invalid("No available road ID"))?;
    let mut ramp = branch(old, s, id, merge, r, 0.55)?;
    let junction = connect(old, &mut through, &mut ramp, j, merge, r)?;
    Ok((through, ramp, junction))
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

pub fn ramp_guide(main: &RoadSpec) -> Result<Option<RampGuide>, CoreError> {
    if !crate::can_intersect_import(main)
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

pub(super) fn place(
    main: &RoadSpec,
    id: i64,
    station: f64,
    merge: bool,
    radius: f64,
    angle: f64,
) -> Result<RoadSpec, CoreError> {
    if ramp_guide(main)?.is_none()
        || !(80.0..=500.).contains(&radius)
        || !(0.1..=1.57).contains(&angle)
        || !(0.0..main.length).contains(&station)
    {
        return Err(invalid(
            "Choose a straight one-way carriageway and a ramp radius of 80 to 500 m",
        ));
    }
    let mut ramp = branch(main, station, id, merge, radius, angle)?;
    ramp.ramp_anchor = Some(movara_core::road_layout::RampAnchor {
        road: main.id.clone(),
        station,
        merge,
        radius,
    });
    ramp.name = format!(
        "{} ramp · R{}",
        if merge { "Entrance" } else { "Exit" },
        main.id
    );
    Ok(ramp)
}

fn branch(
    main: &RoadSpec,
    s: f64,
    id: i64,
    merge: bool,
    r: f64,
    angle: f64,
) -> Result<RoadSpec, CoreError> {
    let p = main.eval_reference_line(s)?;
    let (sin, cos) = p.heading.sin_cos();
    let (x, y) = (p.position.x, p.position.y);
    let error = || invalid("Choose a free end of a divided right-hand carriageway");
    let sec = &main.lane_sections[crate::road_project::section::index_at(main, s)];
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
    let lane = main.eval_lane_center(
        crate::road_project::section::index_at(main, s),
        -(n as i32),
        s,
    )?;
    let w = lane.width;
    if !(2.5..=5.).contains(&w) {
        return Err(error());
    }
    if angle < ((r - w) / (r + GORE_WIDTH)).acos() + 0.01 {
        return Err(invalid("Pull farther along the road to clear the gore"));
    }
    let t = (lane.position.y - y) * cos - (lane.position.x - x) * sin + w / 2.;
    let a = x - t * sin;
    let b = y + t * cos;
    let shared = r * (1. - w / r).acos();
    let mut ramp =
        carriageway::carriageway(id, [a, b], [a + cos * 100., b + sin * 100.], 1, w, 1.75)?;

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
    ramp.elevations = vec![movara_core::road_layout::CubicPoly {
        s0: 0.,
        a: p.position.z,
        b: -p.pitch.tan(),
        c: 0.,
        d: 0.,
    }];
    if merge {
        ramp.elevations[0].a = p.position.z + ramp.length * p.pitch.tan();
    }
    ramp.types[0].kind = "rural".into();
    ramp.types[0].speed = Some(RoadSpeed::LimitMps(50. / 3.6));
    ramp.lane_sections[0].center.as_mut().unwrap().road_marks = edge(ramp.length, shared, merge);
    ramp.reference_controls = import_controls(&ramp);
    gore(&mut ramp, r, w, merge);
    Ok(ramp)
}

pub(crate) fn connect(
    old: &mut RoadSpec,
    through: &mut RoadSpec,
    ramp: &mut RoadSpec,
    j: String,
    merge: bool,
    r: f64,
) -> Result<JunctionSpec, CoreError> {
    let sec = &mut through.lane_sections[0];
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
    if through.length <= run || old.length < 3. {
        return Err(invalid(
            "Move the ramp away from the road end or adjacent junction",
        ));
    }
    // Replace only the opening and the adjacent solid run, preserving distant paint.
    let protect = |marks: &mut Vec<RoadMarkSpec>, d: f64, kind: &str| {
        if merge {
            let at = through.length - d;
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
    attach(old, merge, &j);
    attach(through, !merge, &j);
    attach(ramp, !merge, &j);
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
        connections: vec![connection(false, through), connection(true, ramp)],
    };
    Ok(junction)
}
