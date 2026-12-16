//! Operations on editable street axes. A geometric edit and any changes to
//! related roads or junction rules share the parent project transaction.
use super::*;
use crate::road_project::{path_geometry, resolve, segment};
use movara_core::PlanGeometryKind;
type Point = [f64; 2];
mod merge;
pub(super) use merge::merge;

fn open(r: &RoadSpec) -> bool {
    r.auto_junctions
        && !r.roundabout
        && (r.control_points.is_empty() || r.control_points.first() != r.control_points.last())
}
fn point(r: &RoadSpec, s: f64) -> Result<[f64; 2], CoreError> {
    let p = r.eval_reference_line(s)?.position;
    Ok([p.x, p.y])
}
pub(super) fn linked_endpoints(
    edit: &LayoutEdit,
    layout: &RoadLayout,
) -> Result<Vec<LayoutEdit>, CoreError> {
    // Reuse the requested coordinates exactly. Sampling the new line or arc
    // would introduce roundoff into the neighbour's stored control points.
    if let LayoutEdit::StreetProfile { id, points } = edit {
        return linked_profiles(layout, id, points);
    }
    let (id, start, end, count) = match edit {
        LayoutEdit::Street {
            id,
            start,
            end,
            extensions,
            ..
        } => (
            id,
            *start,
            *extensions.last().unwrap_or(end),
            extensions.len() + 2,
        ),
        LayoutEdit::StreetPath { id, points, .. }
            if points.len() >= 2 && points.first() != points.last() =>
        {
            (id, points[0], points[points.len() - 1], points.len())
        }
        _ => return Ok(vec![]),
    };
    let Some(before) = layout.roads.iter().find(|r| &r.id == id && open(r)) else {
        return Ok(vec![]);
    };
    let old_count = if before.control_points.is_empty() {
        before.geometries.len() + 1
    } else {
        before.control_points.len()
    };
    if count != old_count {
        return Ok(vec![]);
    }
    let mut moves = Vec::new();
    for (s, new) in [(0., start), (before.length, end)] {
        let old = point(before, s)?;
        if !near(old, new) {
            moves.push((old, new));
        }
    }
    if moves.is_empty() {
        return Ok(vec![]);
    }
    let mut edits = Vec::new();
    for r in layout.roads.iter().filter(|r| r.id != before.id && open(r)) {
        let moved = |p| {
            moves
                .iter()
                .find(|(old, _)| near(p, *old))
                .map(|&(_, new)| new)
        };
        let start = moved(point(r, 0.)?);
        let end = moved(point(r, r.length)?);
        if start.is_none() && end.is_none() {
            continue;
        }
        edits.push(move_ends(r, start, end)?);
    }
    Ok(edits)
}

// A grade belongs to the reference direction, so reverse its sign for
// head-to-head and tail-to-tail joins. Only move ends already at this level.
fn linked_profiles(
    layout: &RoadLayout,
    id: &str,
    points: &[[f64; 3]],
) -> Result<Vec<LayoutEdit>, CoreError> {
    use crate::road_project::profile;
    let Some(source) = layout.roads.iter().find(|r| r.id == id && open(r)) else {
        return Ok(vec![]);
    };
    let mut updated = source.clone();
    profile::set(&mut updated, points.to_vec())?;
    let mut result = Vec::new();
    for r in layout.roads.iter().filter(|r| r.id != id && open(r)) {
        let mut controls = crate::vertical_profile(r);
        let mut changed = false;
        for s in [0., source.length] {
            let [_, z, g] = profile::sample(source, s);
            let [_, h, k] = profile::sample(&updated, s);
            if (h - z).abs() < 1e-9 && (k - g).abs() < 1e-9 {
                continue;
            }
            for i in [0, controls.len() - 1] {
                let [t, height, _] = controls[i];
                if (height - z).abs() < 1e-6 && near(point(source, s)?, point(r, t)?) {
                    controls[i] = [t, h, if (s == 0.) == (t == 0.) { -k } else { k }];
                    changed = true;
                }
            }
        }
        if changed {
            result.push(LayoutEdit::StreetProfile {
                id: r.id.clone(),
                points: controls,
            });
        }
    }
    Ok(result)
}

pub(super) fn move_ends(
    r: &RoadSpec,
    start: Option<Point>,
    end: Option<Point>,
) -> Result<LayoutEdit, CoreError> {
    let id = r.id.clone();
    if !r.control_points.is_empty() {
        let mut points = r.control_points.clone();
        if let Some(p) = start {
            points[0] = p;
        }
        if let Some(p) = end {
            *points.last_mut().unwrap() = p;
        }
        Ok(LayoutEdit::StreetPath {
            id,
            points,
            radii: r.corner_radii.clone(),
            tangents: r.tangents.clone(),
        })
    } else {
        let first = r.geometries[0];
        let through = if matches!(first.kind, movara_core::PlanGeometryKind::Arc { .. }) {
            Some(point(r, first.length / 2.)?)
        } else {
            None
        };
        let mut ends = r
            .geometries
            .iter()
            .map(|g| point(r, g.s + g.length))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(p) = end {
            *ends.last_mut().unwrap() = p;
        }
        Ok(LayoutEdit::Street {
            id,
            start: start.unwrap_or(point(r, 0.)?),
            through,
            end: ends.remove(0),
            extensions: ends,
            crossing: r.junction_crosswalk_width.is_some(),
        })
    }
}

fn near(a: Point, b: Point) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
}

pub(super) fn detach(
    layout: &RoadLayout,
    road: &RoadSpec,
    start: bool,
    to: Point,
) -> Result<LayoutEdit, CoreError> {
    let from = point(road, if start { 0. } else { road.length })?;
    if !open(road) || near(from, to) {
        return Err(invalid("Move the endpoint away from the join"));
    }
    for other in layout.roads.iter().filter(|r| r.id != road.id && open(r)) {
        if near(from, point(other, 0.)?) || near(from, point(other, other.length)?) {
            return move_ends(road, start.then_some(to), (!start).then_some(to));
        }
    }
    Err(invalid("Select a shared endpoint on two drawn streets"))
}

mod connection;
mod transitions;
pub(super) use transitions::change_count;
mod cross_section;
use cross_section::check_counts;
pub(super) use cross_section::{reconcile_turns, resize, sidewalks};

fn guided(r: &RoadSpec) -> bool {
    !r.control_points.is_empty()
        || matches!(r.geometries.as_slice(),[g] if matches!(g.kind,PlanGeometryKind::Line))
}

fn vertices(r: &RoadSpec) -> Result<Vec<Point>, CoreError> {
    if r.control_points.is_empty() {
        Ok(vec![point(r, 0.)?, point(r, r.length)?])
    } else {
        Ok(r.control_points.clone())
    }
}

// One line per control polygon edge, with optional fillets between lines.
// A new point on a line must not shrink either neighbouring automatic fillet.
struct Cut {
    points: Vec<Point>,
    radii: Vec<Option<f64>>,
    index: usize,
}
fn inserted(r: &RoadSpec, s: f64) -> Result<Cut, CoreError> {
    let mut points = vertices(r)?;
    let looped = points.first() == points.last();
    let first = usize::from(!looped);
    let n = points.len() - 1;
    let (i, g) = r
        .geometries
        .iter()
        .enumerate()
        .find(|(_, g)| {
            matches!(g.kind, PlanGeometryKind::Line)
                && s >= g.s + 0.05 - 1e-8
                && s <= g.s + g.length - 0.05 + 1e-8
        })
        .ok_or_else(|| {
            invalid("Choose a straight section away from existing controls and curves")
        })?;
    let edge = r.geometries[..i]
        .iter()
        .filter(|p| matches!(p.kind, PlanGeometryKind::Line))
        .count();
    let mut radii = r.corner_radii.clone();
    radii.resize(n - first, None);
    let p = point(r, s)?;
    for (vertex, arc, remaining) in [
        (
            edge,
            if i > 0 {
                r.geometries.get(i - 1)
            } else if looped {
                r.geometries.last()
            } else {
                None
            },
            s - g.s,
        ),
        ((edge + 1) % n, r.geometries.get(i + 1), g.s + g.length - s),
    ] {
        if let Some(g) = arc
            && let PlanGeometryKind::Arc { curvature } = g.kind
        {
            let radius = curvature.abs().recip().max(6.);
            let cut = (curvature.abs() * g.length / 2.).tan() * radius;
            if cut > 0.45 * (cut + remaining) + 1e-9 {
                radii[vertex - first].get_or_insert(radius);
            }
        }
    }
    points.insert(edge + 1, p);
    radii.insert(edge + 1 - first, None);
    Ok(Cut {
        points,
        radii,
        index: edge + 1,
    })
}

pub(super) fn insert_point(r: &RoadSpec, s: f64) -> Result<LayoutEdit, CoreError> {
    if !r.auto_junctions || !guided(r) {
        return Err(invalid(
            "Choose a straight section of a control-point street",
        ));
    }
    if !r.tangents.is_empty() {
        return crate::road_project::insert_smooth(r, s);
    }
    let Cut { points, radii, .. } = inserted(r, s)?;
    Ok(LayoutEdit::StreetPath {
        id: r.id.clone(),
        tangents: vec![],
        points,
        radii,
    })
}

fn set_path(road: &mut RoadSpec, points: &[Point], radii: &[Option<f64>]) -> Result<(), CoreError> {
    road.geometries = path_geometry(points, radii)?;
    road.length = road.geometries.iter().map(|g| g.length).sum();
    road.control_points = if points.len() > 2 {
        points.to_vec()
    } else {
        vec![]
    };
    road.corner_radii = if radii.iter().any(Option::is_some) {
        radii.to_vec()
    } else {
        vec![]
    };
    Ok(())
}

// A flat narrow piece with no remaining transition owns one fewer lane.
// Move its curb paint and renumber its sidewalk exactly as in compilation.
fn split_transitions(part: &mut RoadSpec, start: f64, end: f64) -> Result<(), CoreError> {
    let cross = &mut part.lane_sections[0];
    for side in [&mut cross.left, &mut cross.right] {
        let n = side.len() - usize::from(section::has_walk(side));
        for i in (1..n).rev() {
            let lane = &mut side[i];
            let narrow = section::width_factor(lane, (start + end) / 2.) == 0.;
            for t in &lane.tapers {
                let (a, b) = (t.tip.min(t.wide), t.tip.max(t.wide));
                if a < end && b > start && (a < start || b > end) {
                    return Err(invalid(
                        "Split on a constant section outside the lane transition",
                    ));
                }
            }
            lane.tapers.retain_mut(|t| {
                if t.tip.max(t.wide) <= start || t.tip.min(t.wide) >= end {
                    return false;
                }
                t.wide -= start;
                t.tip -= start;
                true
            });
            if narrow && lane.tapers.is_empty() {
                section::remove_outer(side, i);
            }
        }
    }
    Ok(())
}

pub(super) fn split(r: &RoadSpec, s: f64, id: String) -> Result<[RoadSpec; 2], CoreError> {
    if !open(r) || !s.is_finite() || s < 1. - 1e-7 || s > r.length - 1. + 1e-7 {
        return Err(invalid(
            "Split an open drawn street at least 1 m from each end",
        ));
    }
    if !matches!(id.parse::<i64>(),Ok(v) if v>0 && v.to_string()==id) {
        return Err(invalid("Use a positive integer for the new street ID"));
    }
    if r.lane_sections[0]
        .left
        .iter()
        .chain(&r.lane_sections[0].right)
        .any(|l| {
            let w = &l.widths[l.widths.partition_point(|w| w.s0 <= s).saturating_sub(1)];
            w.c != 0. || w.d != 0.
        })
    {
        return Err(invalid("Split where all lanes have constant widths"));
    }
    let mut a = segment(r, 0, 0., s)?;
    let mut b = segment(r, 0, s, r.length)?;
    split_transitions(&mut a, 0., s)?;
    split_transitions(&mut b, s, r.length)?;
    b.id = id;
    if b.name == format!("Road {}", r.id) {
        b.name = format!("Road {}", b.id);
    }
    for part in [&mut a, &mut b] {
        part.auto_junctions = true;
        let walks = part
            .objects
            .iter()
            .map(|o| [o.s, o.width])
            .collect::<Vec<_>>();
        section::set_crossings(part, r.junction_crosswalk_width, &walks)?;
    }
    if !r.tangents.is_empty() {
        crate::road_project::bezier::split_smooth(r, s, &mut a, &mut b)?;
    } else if guided(r) {
        // A split can also promote an existing collinear point to two ends.
        let at = r.geometries.windows(2).position(|pair| {
            matches!(pair[0].kind, PlanGeometryKind::Line)
                && matches!(pair[1].kind, PlanGeometryKind::Line)
                && (pair[1].s - s).abs() < 1e-7
        });
        let Cut {
            points,
            radii,
            index: k,
        } = if let Some(i) = at {
            let points = vertices(r)?;
            let mut radii = r.corner_radii.clone();
            radii.resize(points.len() - 2, None);
            Cut {
                points,
                radii,
                index: r.geometries[..=i]
                    .iter()
                    .filter(|g| matches!(g.kind, PlanGeometryKind::Line))
                    .count(),
            }
        } else {
            inserted(r, s)?
        };
        set_path(&mut a, &points[..=k], &radii[..k - 1])?;
        set_path(&mut b, &points[k..], &radii[k..])?;
    }
    Ok([a, b])
}

// A split or merge can change both road IDs and the ordinal of a crossing.
// Identify movements by their two physical contacts, including self-crossings.
struct Movement {
    link: StreetLink,
    junction: String,
    id: String,
    from: Point,
    to: Point,
}
fn movements(layout: &RoadLayout) -> Result<Vec<Movement>, CoreError> {
    automatic_movements(layout, &BTreeMap::new())
}

fn automatic_movements(
    layout: &RoadLayout,
    settings: &BTreeMap<String, JunctionSettings>,
) -> Result<Vec<Movement>, CoreError> {
    // Keep the actual junction geometry, including per-approach clearances.
    let mut automatic = settings.clone();
    for s in automatic.values_mut() {
        s.links.clear();
        s.prohibited.clear();
    }
    let resolved = resolve(layout, &automatic)?;
    let roads: BTreeMap<_, _> = resolved.roads.iter().map(|r| (&r.id, r)).collect();
    let mut result = vec![];
    for j in &resolved.junctions[layout.junctions.len()..] {
        for c in &j.connections {
            let r = roads[&c.connecting_road];
            let lane = &r.lane_sections[0].right[0];
            let axis = |id: &str| id.split('@').next().unwrap().to_owned();
            result.push(Movement {
                link: StreetLink {
                    visits: c.visits,
                    from: axis(&c.incoming_road),
                    lane: lane.predecessor_id.unwrap(),
                    to: axis(&r.successor.as_ref().unwrap().element_id),
                    target: lane.successor_id.unwrap(),
                },
                junction: j.id.clone(),
                id: c.id.clone(),
                from: point(r, 0.)?,
                to: point(r, r.length)?,
            });
        }
    }
    Ok(result)
}

pub(super) fn replace<const N: usize>(
    layout: &mut RoadLayout,
    controls: &mut BTreeMap<String, JunctionSettings>,
    undo: &mut Vec<LayoutEdit>,
    indices: &[usize],
    roads: [RoadSpec; N],
) -> Result<(), CoreError> {
    let before = if controls.is_empty() {
        vec![]
    } else {
        movements(layout)?
    };
    let at = indices[0] - indices.iter().filter(|&&i| i < indices[0]).count();
    let ids: Vec<_> = indices
        .iter()
        .map(|&i| layout.roads[i].id.clone())
        .collect();
    for id in ids {
        LayoutEdit::RemoveRoad { id }.apply(layout, controls, undo)?;
    }
    for (n, r) in roads.into_iter().enumerate() {
        LayoutEdit::AddRoad {
            road: Box::new(r),
            index: Some(at + n),
        }
        .apply(layout, controls, undo)?;
    }
    if controls.is_empty() {
        return Ok(());
    }
    let after = movements(layout)?;
    let mut mapped = BTreeMap::new();
    let conflict = || invalid("Cannot preserve junction settings here. Choose a different point");
    for (key, settings) in controls.iter() {
        if layout.junctions.iter().any(|j| &j.id == key) {
            mapped.insert(key.clone(), settings.clone());
            continue;
        }
        let mut target = None;
        let mut prohibited = BTreeSet::new();
        // A hand-drawn link can have a different path from every automatic
        // movement. Remap its two lane ends independently across a split.
        let mut links = BTreeSet::new();
        let mut endpoints = BTreeMap::new();
        let mut yielding_road = None;
        let mut inlets = BTreeMap::new();
        for old in before.iter().filter(|m| &m.junction == key) {
            let new = after
                .iter()
                .find(|m| near(m.from, old.from) && near(m.to, old.to))
                .ok_or_else(conflict)?;
            if target
                .replace(&new.junction)
                .is_some_and(|j| j != &new.junction)
            {
                return Err(conflict());
            }
            inlets.insert(
                (&old.link.from, old.link.visits[0], old.link.lane.signum()),
                (&new.link.from, new.link.visits[0], new.link.lane.signum()),
            );
            if let Some(JunctionControl::Yield { road }) = &settings.control
                && &old.link.from == road
                && yielding_road
                    .replace(&new.link.from)
                    .is_some_and(|r| r != &new.link.from)
            {
                return Err(conflict());
            }
            if !settings.links.is_empty() {
                for (src, i, dst, j, end) in [
                    (
                        &old.link.from,
                        old.link.lane,
                        &new.link.from,
                        new.link.lane,
                        0,
                    ),
                    (
                        &old.link.to,
                        old.link.target,
                        &new.link.to,
                        new.link.target,
                        1,
                    ),
                ] {
                    endpoints.insert(
                        (src, i, end, old.link.visits[end]),
                        (dst, j, new.link.visits[end]),
                    );
                }
            }
            if settings.prohibited.contains(&old.id) {
                prohibited.insert(new.id.clone());
            }
        }
        for l in &settings.links {
            let &(from, lane, a) = endpoints
                .get(&(&l.from, l.lane, 0, l.visits[0]))
                .ok_or_else(conflict)?;
            let &(to, target, b) = endpoints
                .get(&(&l.to, l.target, 1, l.visits[1]))
                .ok_or_else(conflict)?;
            links.insert(StreetLink {
                visits: [a, b],
                from: from.clone(),
                lane,
                to: to.clone(),
                target,
            });
        }
        let id = target.ok_or_else(conflict)?.clone();
        if prohibited.len() != settings.prohibited.len()
            || mapped
                .insert(
                    id,
                    JunctionSettings {
                        control: match &settings.control {
                            Some(JunctionControl::Yield { .. }) => Some(JunctionControl::Yield {
                                road: yielding_road.ok_or_else(conflict)?.clone(),
                            }),
                            Some(JunctionControl::Approaches { signs }) => {
                                Some(JunctionControl::Approaches {
                                    signs: signs
                                        .iter()
                                        .map(|s| {
                                            let &(road, visit, side) = inlets
                                                .get(&(&s.road, s.visit, s.side))
                                                .ok_or_else(conflict)?;
                                            Ok(ApproachSign {
                                                road: road.clone(),
                                                visit,
                                                side,
                                                sign: s.sign.clone(),
                                            })
                                        })
                                        .collect::<Result<_, CoreError>>()?,
                                })
                            }
                            other => other.clone(),
                        },
                        approaches: settings
                            .approaches
                            .iter()
                            .map(|arm| {
                                let &(road, visit, side) = inlets
                                    .get(&(&arm.road, arm.visit, arm.side))
                                    .ok_or_else(conflict)?;
                                Ok(ApproachLayout {
                                    road: road.clone(),
                                    visit,
                                    side,
                                    ..arm.clone()
                                })
                            })
                            .collect::<Result<_, CoreError>>()?,
                        geometry: settings.geometry,
                        prohibited,
                        links,
                    },
                )
                .is_some()
        {
            return Err(conflict());
        }
    }
    let keys = controls
        .keys()
        .chain(mapped.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    for id in keys {
        let old = controls.get(&id).cloned().unwrap_or_default();
        let next = mapped.remove(&id).unwrap_or_default();
        if old.control != next.control {
            LayoutEdit::JunctionControl {
                id: id.clone(),
                control: next.control,
            }
            .apply(layout, controls, undo)?;
        }
        if old.approaches != next.approaches {
            LayoutEdit::JunctionApproaches {
                id: id.clone(),
                approaches: next.approaches,
            }
            .apply(layout, controls, undo)?;
        }
        if old.geometry != next.geometry {
            LayoutEdit::JunctionGeometry {
                id: id.clone(),
                geometry: next.geometry,
            }
            .apply(layout, controls, undo)?;
        }
        if old.links != next.links {
            LayoutEdit::JunctionLinks {
                id: id.clone(),
                links: next.links,
            }
            .apply(layout, controls, undo)?;
        }
        if old.prohibited != next.prohibited {
            LayoutEdit::JunctionTurns {
                id,
                prohibited: next.prohibited,
            }
            .apply(layout, controls, undo)?;
        }
    }
    Ok(())
}
