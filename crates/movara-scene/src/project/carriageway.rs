//! Explicit carriageways keep their stationing when extended. Link a fresh
//! section so source objects, profiles and junction records stay in place.
use super::*;
use movara_core::road_layout::{
    ContactPoint, CubicPoly, LinkElementType, RoadLinkTarget, RoadSpeed,
};

pub(super) fn next_id(layout: &ProjectLayout) -> Result<i64, CoreError> {
    layout
        .roads
        .iter()
        .filter_map(|r| r.id.parse::<i64>().ok())
        .max()
        .unwrap_or(0)
        .max(0)
        .checked_add(1)
        .ok_or_else(|| invalid("No available road ID"))
}

fn constant(a: f64) -> CubicPoly {
    CubicPoly {
        s0: 0.,
        a,
        b: 0.,
        c: 0.,
        d: 0.,
    }
}

#[derive(Clone, Copy)]
pub(super) enum Edge {
    Shoulder(f64),
    Street { sidewalk: f64, cycleway: f64 },
}

pub(super) fn divided(
    first: i64,
    start: [f64; 2],
    end: [f64; 2],
    lanes: usize,
    width: f64,
    median: f64,
    edge: Edge,
) -> Result<Vec<AuthoredRoad>, CoreError> {
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let length = dx.hypot(dy);
    if !(1. ..=5000.).contains(&length)
        || !(1..=6).contains(&lanes)
        || !(2.5..=5.).contains(&width)
        || !(1.5..=super::corridor::MAX_MEDIAN_M).contains(&median)
        || match edge {
            Edge::Shoulder(w) => !(0.25..=6.).contains(&w),
            Edge::Street { sidewalk, cycleway } => {
                !(1.5..=6.).contains(&sidewalk)
                    || (cycleway != 0. && !(1.2..=4.5).contains(&cycleway))
            }
        }
    {
        return Err(invalid("Invalid divided road dimensions"));
    }
    let second = first
        .checked_add(1)
        .ok_or_else(|| invalid("No available road ID"))?;
    [(first, start, end, 1.), (second, end, start, -1.)]
        .into_iter()
        .map(|(id, a, b, sign)| {
            let offset = sign * median / 2. / length;
            let shift = |p: [f64; 2]| [p[0] + dy * offset, p[1] - dx * offset];
            carriageway(id, shift(a), shift(b), lanes, width, edge)
        })
        .collect()
}

pub(super) fn carriageway(
    id: i64,
    start: [f64; 2],
    end: [f64; 2],
    lanes: usize,
    width: f64,
    edge: Edge,
) -> Result<AuthoredRoad, CoreError> {
    let mut road = crate::straight_road(id, start, end, false)?;
    road.auto_junctions = false;
    road.reference_controls = initial_controls(&road);
    let (kind, speed) = match edge {
        Edge::Shoulder(_) => ("motorway", 25.),
        Edge::Street { .. } => {
            road.junction_crosswalk_width = Some(4.5);
            ("town", 50. / 3.6)
        }
    };
    road.types = vec![RoadType {
        country: None,
        s: 0.,
        kind: kind.into(),
        speed: Some(RoadSpeed::LimitMps(speed)),
    }];
    let sec = &mut road.lane_sections[0];
    let strip = |id, w, kind: &str| {
        let mut lane = crate::compile::construction::lane(id, true);
        lane.lane_type = kind.into();
        lane.widths = vec![constant(w)];
        if kind != "biking" {
            lane.road_marks.clear();
        }
        lane
    };
    sec.center = Some(crate::compile::construction::lane(0, true));

    sec.right = (1..=lanes)
        .map(|n| {
            let mut lane = crate::compile::construction::lane(-(n as i32), n == lanes);
            lane.widths = vec![constant(width)];
            lane
        })
        .collect();
    let outer = -(lanes as i32) - 1;
    match edge {
        Edge::Shoulder(w) => {
            sec.left = vec![strip(1, 0.75, "shoulder")];
            sec.right.push(strip(outer, w, "shoulder"));
        }
        Edge::Street { sidewalk, cycleway } => {
            // The narrow inside strip forms the refuge at the median.
            sec.left = vec![strip(1, 0.75, "sidewalk")];
            if cycleway > 0. {
                sec.right.push(strip(outer, cycleway, "biking"));
            }
            sec.right.push(strip(
                outer - i32::from(cycleway > 0.),
                sidewalk,
                "sidewalk",
            ));
        }
    }
    Ok(road)
}

// Retain all records sharing the active station (for example access rules).
fn active<T>(records: &mut Vec<T>, at: f64, offset: fn(&mut T) -> &mut f64) {
    let mut latest = None;
    for r in &mut *records {
        let s = *offset(r);
        if s <= at {
            latest = Some(s);
        }
    }
    records.retain_mut(|r| {
        let s = offset(r);
        let keep = Some(*s) == latest;
        *s = 0.;
        keep
    });
}

pub(super) fn extend(
    old: &mut AuthoredRoad,
    id: i64,
    front: bool,
    point: [f64; 2],
) -> Result<AuthoredRoad, CoreError> {
    if old.junction_id.is_some()
        || old.ramp_anchor.as_ref().is_some_and(|a| a.merge != front)
        || if front {
            old.predecessor.is_some()
        } else {
            old.successor.is_some()
        }
    {
        return Err(invalid("Road endpoint is already connected"));
    }
    let station = if front { 0. } else { old.length };
    let pose = old.eval_reference_line(station)?;
    let endpoint = [pose.position.x, pose.position.y];
    let mut road = crate::straight_road(id, endpoint, point, false)?;
    road.auto_junctions = false;
    road.right_hand_traffic = old.right_hand_traffic;
    let mut geometry = crate::project::construction::fit_extension(old, front, point)?;
    geometry.s = 0.;
    road.length = geometry.length;
    road.geometries = vec![geometry];
    road.reference_controls = initial_controls(&road);
    let grade = -pose.pitch.tan();
    let z = pose.position.z - if front { road.length * grade } else { 0. };
    road.elevations = vec![CubicPoly {
        b: grade,
        ..constant(z)
    }];
    road.bank_angles = vec![constant(pose.roll)];
    road.lane_offsets = old
        .lane_offsets
        .iter()
        .rev()
        .find(|p| p.s0 <= station)
        .map(|p| constant(p.eval(station)))
        .into_iter()
        .collect();
    road.types = old.types.clone();
    active(&mut road.types, station, |v| &mut v.s);
    let index = if front {
        0
    } else {
        old.lane_sections
            .len()
            .checked_sub(1)
            .ok_or_else(|| invalid("Missing lane section"))?
    };
    let mut sec = old
        .lane_sections
        .get(index)
        .ok_or_else(|| invalid("Missing lane section"))?
        .clone();
    let local = station - sec.s;
    sec.s = 0.;
    sec.length = None;
    for lane in sec
        .left
        .iter_mut()
        .chain(&mut sec.right)
        .chain(&mut sec.center)
    {
        lane.predecessors = Default::default();
        lane.successors = Default::default();
        if lane.id != 0 {
            let width = old.eval_lane_center(index, lane.id, station)?.width;
            lane.widths = vec![constant(width)];
            lane.width_controls.clear();
            lane.seam_width = None;
            lane.tapers.clear();
            lane.taper = None;
            if lane.lane_type == "taper" {
                lane.lane_type = "driving".into();
            }
        }
        active(&mut lane.speeds, local, |v| &mut v.s_offset);
        active(&mut lane.road_marks, local, |v| &mut v.s_offset);
        for mark in &mut lane.road_marks {
            mark.lines.clear();
            mark.sway.clear();
            mark.type_name = None;
            mark.type_width = None;
        }
        let p = &mut lane.properties;
        active(&mut p.access, local, |v| &mut v.s_offset);
        active(&mut p.materials, local, |v| &mut v.s_offset);
        active(&mut p.heights, local, |v| &mut v.s_offset);
        active(&mut p.rules, local, |v| &mut v.s_offset);
    }
    road.lane_sections = vec![sec];
    link(old, front, &mut road, !front);
    // At the narrow end two travel paths occupy one physical lane. Preserve
    // their links to that lane without duplicating its width in the extension.
    let source = &mut old.lane_sections[index];
    let next = &mut road.lane_sections[0];
    for (from, to) in [
        (&mut source.left, &mut next.left),
        (&mut source.right, &mut next.right),
    ] {
        for i in (1..from.len()).rev() {
            let Some(t) = from[i].taper.filter(|t| (t.tip - local).abs() <= 1e-7) else {
                continue;
            };
            let outer = to.remove(i);
            let inner = &mut to[i - 1];
            inner.road_marks = outer.spec.road_marks;
            if t.mode == movara_core::road_layout::TaperMode::Outer {
                set_link(inner, !front, from[i].id);
            }
            set_link(&mut from[i], front, inner.id);
            for lane in &mut to[i..] {
                let original = if front {
                    &lane.successors
                } else {
                    &lane.predecessors
                };
                let Some(src) = from.iter_mut().find(|l| Some(l.id) == original.unique()) else {
                    return Err(invalid("Missing lane at transition endpoint"));
                };
                lane.id -= lane.id.signum();
                set_link(src, front, lane.id);
            }
        }
    }
    Ok(road)
}

fn set_link(lane: &mut crate::model::AuthoredLane, start: bool, id: i32) {
    if start {
        lane.predecessors = id.into();
    } else {
        lane.successors = id.into();
    }
}

fn link(a: &mut AuthoredRoad, front: bool, b: &mut AuthoredRoad, other: bool) {
    let (a_id, b_id) = (a.id.clone(), b.id.clone());
    for (road, start, to, at_start) in [(a, front, b_id, other), (b, other, a_id, front)] {
        let target = Some(RoadLinkTarget {
            element_type: LinkElementType::Road,
            element_id: to,
            contact_point: Some(if at_start {
                ContactPoint::Start
            } else {
                ContactPoint::End
            }),
        });
        let sec = if start {
            road.predecessor = target;
            road.lane_sections.first_mut()
        } else {
            road.successor = target;
            road.lane_sections.last_mut()
        }
        .expect("validated section");
        for lane in sec.left.iter_mut().chain(&mut sec.right) {
            let id = if start == at_start { -lane.id } else { lane.id };
            set_link(lane, start, id);
        }
    }
}

/// An exact endpoint snap between two explicit roads needs persistent links.
/// Connections to automatic roads are instead resolved when they are cut.
pub(super) fn join_destination(
    layout: &mut ProjectLayout,
    road: &mut AuthoredRoad,
    front: bool,
    undo: &mut Inverse,
) -> Result<(), CoreError> {
    let s = if front { 0. } else { road.length };
    let p = road.eval_reference_line(s)?;
    let mut destination = None;
    for (i, target) in layout.roads.iter().enumerate() {
        if target.auto_junctions || target.junction_id.is_some() {
            continue;
        }
        for (other, t) in [(true, 0.), (false, target.length)] {
            let q = target.eval_reference_line(t)?;
            if (p.position.x - q.position.x).hypot(p.position.y - q.position.y) > 1e-6
                || (p.position.z - q.position.z).abs() >= 4.99
            {
                continue;
            }
            if destination.is_some()
                || target
                    .ramp_anchor
                    .as_ref()
                    .is_some_and(|a| a.merge != other)
                || if other {
                    target.predecessor.is_some()
                } else {
                    target.successor.is_some()
                }
            {
                return Err(invalid("This imported endpoint is already connected"));
            }
            let section = if other {
                0
            } else {
                target.lane_sections.len() - 1
            };
            let dest = &target.lane_sections[section];
            let source = &road.lane_sections[0];
            let mismatch =
                || invalid("Align the new road with the imported lane centres, widths and heading");
            if source.left.len() + source.right.len() != dest.left.len() + dest.right.len()
                || road.right_hand_traffic != target.right_hand_traffic
            {
                return Err(mismatch());
            }
            for l in source.left.iter().chain(&source.right) {
                let id = if front == other { -l.id } else { l.id };
                let lane = dest
                    .left
                    .iter()
                    .chain(&dest.right)
                    .find(|v| v.id == id && v.lane_type == l.lane_type)
                    .ok_or_else(mismatch)?;
                let a = road.eval_lane_center(0, l.id, s)?;
                let b = target.eval_lane_center(section, lane.id, t)?;
                let gap = (a.position.x - b.position.x)
                    .hypot(a.position.y - b.position.y)
                    .hypot(a.position.z - b.position.z);
                if gap > 0.02
                    || (a.width - b.width).abs() > 0.02
                    || (a.heading - b.heading).cos() < 0.99999
                {
                    return Err(mismatch());
                }
            }
            destination = Some((i, other));
        }
    }
    if let Some((i, other)) = destination {
        let target = &mut layout.roads[i];
        undo.push(HistoryOp::AddRoad {
            road: Box::new(target.clone()),
            index: Some(i),
        });
        undo.push(HistoryOp::RemoveRoad {
            id: target.id.clone(),
        });
        link(road, front, target, other);
    }
    Ok(())
}

#[test]
fn wide_frontage_roads_pair_explicitly_only() {
    let roads = divided(1, [-200., 0.], [200., 0.], 3, 3.5, 38., Edge::Shoulder(1.)).unwrap();
    let mut layout = ProjectLayout {
        roads,
        ..Default::default()
    };
    assert!(super::corridor::recognize(&layout).is_empty());
    layout.divided_roads.push(crate::model::DividedRoad {
        forward: "1".into(),
        reverse: "2".into(),
        median: 38.,
    });
    super::corridor::validate(&layout).unwrap();
    layout.divided_roads[0].median = f64::NAN;
    assert!(super::corridor::validate(&layout).is_err());
}

#[test]
fn urban_corridors_are_editable_crossings_with_one_undo_step() {
    let mut project = RoadProject::blank("Boulevard".to_string());
    let draw = |start, end| LayoutEdit::CreateDividedStreet {
        start,
        end,
        lanes: 3,
        width: 3.5,
        median: 12.,
        sidewalk: 3.,
        cycleway: 2.5,
    };
    let run = |p: &mut RoadProject, action| p.transact_build(p.base(), action).unwrap();
    run(
        &mut project,
        ProjectAction::Apply(vec![draw([-250., 0.], [250., 0.])]),
    );
    let build = run(
        &mut project,
        ProjectAction::Apply(vec![draw([0., -250.], [0., 250.])]),
    );
    let crossing = build.resolved(&project).unwrap();
    assert_eq!(crossing.junctions.len(), 1);
    let signal_count = |build: &SceneBuild| {
        build
            .network
            .as_ref()
            .unwrap()
            .view
            .signals
            .iter()
            .filter(|s| s.dynamic)
            .count()
    };
    assert_eq!(signal_count(&build), 4);
    assert!(project.export_xodr().unwrap().xml.contains("junction"));
    let undo = run(&mut project, ProjectAction::Undo);
    assert_eq!(signal_count(&undo), 0);
    assert_eq!(project.layout().divided_roads.len(), 1);
    let redo = run(&mut project, ProjectAction::Redo);
    assert_eq!(signal_count(&redo), 4);
    assert_eq!(
        redo.resolved(&project).unwrap().junctions[0].id,
        crossing.junctions[0].id
    );
}
