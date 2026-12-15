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

fn move_ends(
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

// Return true for a join that reverses the road's reference direction.
fn reversed_join(ends: [Point; 2], other: &RoadSpec) -> Result<Option<bool>, CoreError> {
    let a = point(other, 0.)?;
    let b = point(other, other.length)?;
    Ok(if near(a, ends[0]) || near(b, ends[1]) {
        Some(true)
    } else if near(a, ends[1]) || near(b, ends[0]) {
        Some(false)
    } else {
        None
    })
}

impl RoadProject {
    /// Start with [forward, reverse] lane counts. At an adjoining end,
    /// inherit the existing cross section in the new road's direction.
    /// A second, incompatible connection is rejected when compiling the edit.
    pub fn draw_street(
        &self,
        start: Point,
        through: Option<Point>,
        end: Point,
        crossing: bool,
        counts: [usize; 2],
    ) -> Result<LayoutEdit, CoreError> {
        check_counts(counts)?;
        let id = self
            .layout
            .roads
            .iter()
            .filter_map(|r| r.id.parse::<i64>().ok())
            .max()
            .unwrap_or(0)
            .max(0)
            .checked_add(1)
            .ok_or_else(|| invalid("No available road ID"))?;
        let mut road = match through {
            Some(p) => crate::curved_street(id, start, p, end, crossing)?,
            None => crate::straight_street(id, start, end, crossing)?,
        };
        section::resize(&mut road, counts);
        for other in self.layout.roads.iter().filter(|r| open(r)) {
            if let Some(flip) = reversed_join([start, end], other)? {
                crate::road_project::validate_axis(other)?;
                let p = point(other, 0.)?;
                let at = if near(start, p) || near(end, p) {
                    0.
                } else {
                    other.length
                };
                let mut widths = section::profile(other, at);
                if flip {
                    widths.reverse();
                }
                section::initialise(&mut road, widths);
                break;
            }
        }
        Ok(LayoutEdit::AddRoad {
            road: Box::new(road),
            index: None,
        })
    }
}

fn check_counts(counts: [usize; 2]) -> Result<(), CoreError> {
    if counts.iter().any(|n| !(1..=4).contains(n)) {
        return Err(invalid("Choose 1 to 4 driving lanes in each direction"));
    }
    Ok(())
}

// A shared end has a one-to-one correspondence of lanes. Follow only
// these ends, never intersecting axes, and swap directions at a reversed join.
pub(super) fn resize(
    layout: &mut RoadLayout,
    controls: &mut BTreeMap<String, JunctionSettings>,
    undo: &mut Vec<LayoutEdit>,
    start: usize,
    counts: [usize; 2],
) -> Result<(), CoreError> {
    check_counts(counts)?;
    if !layout.roads[start].auto_junctions {
        return Err(invalid("Choose a drawn street to change lane counts"));
    }
    let mut pending = vec![(start, counts)];
    let mut visited = BTreeSet::new();
    while let Some((i, next)) = pending.pop() {
        if !visited.insert(i) {
            continue;
        }
        let r = &layout.roads[i];
        if open(r) {
            let ends = [point(r, 0.)?, point(r, r.length)?];
            for (j, other) in layout
                .roads
                .iter()
                .enumerate()
                .filter(|(j, o)| !visited.contains(j) && open(o))
            {
                if let Some(flip) = reversed_join(ends, other)? {
                    pending.push((j, if flip { [next[1], next[0]] } else { next }));
                }
            }
        }
        let old = section::counts(r);
        if old == next {
            continue;
        }
        let road = &mut layout.roads[i];
        if section::has_taper(road) {
            return Err(invalid(
                "Remove the lane transition before resizing the full street",
            ));
        }
        let id = road.id.clone();
        undo.push(LayoutEdit::AddRoad {
            road: Box::new(road.clone()),
            index: Some(i),
        });
        undo.push(LayoutEdit::RemoveRoad { id: id.clone() });
        section::resize(road, next);

        // A no-right-turn rule belongs on the new curb lane.
        for (junction, settings) in controls.iter_mut() {
            let before = settings.prohibited.clone();
            let mut updated = BTreeSet::new();
            for key in &before {
                let fields: Vec<_> = key.split(':').collect();
                let mut movement = key.clone();
                if fields.len() >= 4 && fields[0] == id {
                    let lane = fields[2].parse::<i32>().map_err(invalid)?;
                    let side = usize::from(lane > 0);
                    if fields.last() == Some(&"Right") && lane.unsigned_abs() as usize == old[side]
                    {
                        let src = lane.signum() * next[side] as i32;
                        movement = format!("{}:{}:{src}:{}", id, fields[1], fields[3..].join(":"));
                    }
                }
                updated.insert(movement);
            }
            if updated != before {
                undo.push(LayoutEdit::JunctionTurns {
                    id: junction.clone(),
                    prohibited: before,
                });
                settings.prohibited = updated;
            }
        }
    }
    Ok(())
}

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

pub(super) fn split(r: &RoadSpec, s: f64, id: String) -> Result<[RoadSpec; 2], CoreError> {
    if section::has_taper(r) {
        return Err(invalid(
            "Remove the lane transition before splitting the street",
        ));
    }
    if !r.tangents.is_empty() {
        return Err(invalid("Convert smooth points to corners before splitting"));
    }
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
        .filter(|l| l.lane_type == "driving")
        .any(|l| {
            let w = &l.widths[l.widths.partition_point(|w| w.s0 <= s).saturating_sub(1)];
            w.c != 0. || w.d != 0.
        })
    {
        return Err(invalid("Split where all lanes have constant widths"));
    }
    let mut a = segment(r, 0, 0., s)?;
    let mut b = segment(r, 0, s, r.length)?;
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
    if guided(r) {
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
    junction: String,
    id: String,
    from: Point,
    to: Point,
}
fn movements(layout: &RoadLayout) -> Result<Vec<Movement>, CoreError> {
    let resolved = resolve(layout, &BTreeMap::new())?;
    let roads: BTreeMap<_, _> = resolved.roads.iter().map(|r| (&r.id, r)).collect();
    let mut result = vec![];
    for j in &resolved.junctions[layout.junctions.len()..] {
        for c in &j.connections {
            let r = roads[&c.connecting_road];
            result.push(Movement {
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
        let mut target = None;
        let mut prohibited = BTreeSet::new();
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
            if settings.prohibited.contains(&old.id) {
                prohibited.insert(new.id.clone());
            }
        }
        let id = target.ok_or_else(conflict)?.clone();
        if prohibited.len() != settings.prohibited.len()
            || mapped
                .insert(
                    id,
                    JunctionSettings {
                        control: settings.control,
                        prohibited,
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
