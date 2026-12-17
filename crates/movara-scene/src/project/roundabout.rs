//! An anticlockwise one-way street with a seam between two approaches.
use super::*;
use movara_core::{PlanGeometry, PlanGeometryKind};
use std::f64::consts::{FRAC_PI_2, PI};

fn circle([x, y]: [f64; 2], radius: f64, angle: f64) -> Vec<PlanGeometry> {
    let length = radius * FRAC_PI_2;
    (0..4)
        .map(|i| {
            let theta = angle + f64::from(i) * FRAC_PI_2;
            PlanGeometry {
                s: f64::from(i) * length,
                x: x + radius * theta.cos(),
                y: y + radius * theta.sin(),
                hdg: theta + FRAC_PI_2,
                length,
                kind: PlanGeometryKind::Arc {
                    curvature: radius.recip(),
                },
            }
        })
        .collect()
}

fn dimensions(radius: f64, width: Option<f64>) -> Result<(), CoreError> {
    if !(10.0..=500.).contains(&radius) || width.is_some_and(|w| !(2.5..=8.).contains(&w)) {
        return Err(invalid(
            "Use an island radius of 10–500 m and a lane width of 2.5–8 m",
        ));
    }
    Ok(())
}

// A pasted count expands into lane records, sampled surfaces and junction
// movements. Bound that allocation before constructing the section.
pub(super) fn check_counts([forward, reverse]: [usize; 2]) -> Result<(), CoreError> {
    if forward == 0 || reverse != 0 {
        return Err(invalid(
            "A circular road needs at least one circulating lane and no opposing lanes",
        ));
    }
    if forward > 256 {
        return Err(invalid(
            "Too many lanes to generate a circular road in one operation",
        ));
    }
    Ok(())
}

pub(crate) fn validate(r: &RoadSpec) -> Result<(), CoreError> {
    check_counts(section::counts(r))?;
    if r.geometries.len() != 4
        || !r.control_points.is_empty()
        || r.junction_crosswalk_width.is_some()
        || !r.objects.is_empty()
        || r.lane_sections[0]
            .right
            .iter()
            .filter(|l| l.lane_type == "driving")
            .any(|l| l.widths.len() != 1 || !(2.5..=8.).contains(&l.widths[0].a))
        || section::has_taper(r)
        || r.elevations
            .iter()
            .any(|p| p.a != 0. || p.b != 0. || p.c != 0. || p.d != 0.)
    {
        return Err(invalid(
            "Keep the circular road level with continuous lanes and place crossings on the approaches",
        ));
    }
    let radius = r.length / (2. * PI);
    dimensions(radius, None)?;
    if !r.geometries.iter().all(|g|matches!(g.kind,PlanGeometryKind::Arc{curvature} if (curvature*radius-1.).abs()<1e-9 && (g.length/radius-FRAC_PI_2).abs()<1e-9)){
        return Err(invalid("Use the island radius to edit the roundabout"));
    }
    Ok(())
}

pub(super) fn circular_road(
    first: i64,
    center: [f64; 2],
    radius: f64,
    width: f64,
    lanes: usize,
    start: f64,
) -> Result<RoadSpec, CoreError> {
    dimensions(radius, Some(width))?;
    check_counts([lanes, 0])?;
    let mut ring = crate::straight_street(first, [0., 0.], [10., 0.], false)?;
    ring.roundabout = true;
    ring.name = format!("Circular road {first}");
    ring.geometries = circle(center, radius, start);
    ring.length = 2. * PI * radius;
    section::initialise(&mut ring, [vec![width; lanes], vec![]]);
    Ok(ring)
}

// Rebase piecewise lane rules without moving their changes around the circle.
// The active step at the new seam continues from station zero.
fn rotate_steps<T: Clone + PartialEq>(
    values: &mut Vec<T>,
    at: fn(&mut T) -> &mut f64,
    shift: f64,
    length: f64,
) {
    if values.is_empty() {
        return;
    }
    let pivot = values
        .iter_mut()
        .position(|v| *at(v) >= shift - 1e-7)
        .unwrap_or(0);
    values.rotate_left(pivot);
    for value in values.iter_mut() {
        let s = at(value);
        *s = (*s - shift).rem_euclid(length);
        if *s < 1e-7 || length - *s < 1e-7 {
            *s = 0.;
        }
    }
    if *at(&mut values[0]) > 0. {
        let mut active = values.last().unwrap().clone();
        *at(&mut active) = 0.;
        values.insert(0, active);
    }
    values.dedup_by(|next, prev| {
        let mut copy = next.clone();
        *at(&mut copy) = *at(prev);
        copy == *prev
    });
}

fn rebase(ring: &mut RoadSpec, shift: f64) {
    let length = ring.length;
    rotate_steps(&mut ring.types, |t| &mut t.s, shift, length);
    for section in &mut ring.lane_sections {
        for l in section
            .center
            .iter_mut()
            .chain(&mut section.left)
            .chain(&mut section.right)
        {
            rotate_steps(&mut l.speeds, |s| &mut s.s_offset, shift, length);
            rotate_steps(&mut l.road_marks, |s| &mut s.s_offset, shift, length);
            rotate_steps(&mut l.properties.access, |s| &mut s.s_offset, shift, length);
            rotate_steps(&mut l.properties.rules, |s| &mut s.s_offset, shift, length);
            rotate_steps(
                &mut l.properties.materials,
                |s| &mut s.s_offset,
                shift,
                length,
            );
        }
    }
}

/// Share the available arc between neighbouring returns. Explicit settings
/// bypass this fit and are checked against the same geometric limits.
pub(crate) fn clearance(
    length: f64,
    entries: &[f64],
    station: f64,
    side: i32,
    angle: f64,
    edge: f64,
    requested: f64,
) -> f64 {
    let radius = length / (2. * PI);
    let gap = entries
        .iter()
        .filter(|&&s| s != station)
        .map(|&s| ((s - station) * f64::from(side)).rem_euclid(length))
        .fold(length, f64::min);
    let limit = (gap * 0.5 - 1.).min(radius * angle * 0.4 - 1e-5);
    requested.min(((limit - edge) * (angle * 0.5).tan()).max(2.))
}

// A circle has no physical ends. Keep its station origin in a clear gap
// between branches so an attachment can also use the original seam.
pub(super) fn clear_seams(
    layout: &mut RoadLayout,
    undo: &mut Vec<LayoutEdit>,
) -> Result<(), CoreError> {
    if !layout.roads.iter().any(|r| r.roundabout) {
        return Ok(());
    }
    let mut ends = Vec::new();
    for road in layout
        .roads
        .iter()
        .filter(|r| r.auto_junctions && !r.roundabout)
    {
        for s in [0., road.length] {
            ends.push(road.eval_reference_line(s)?.position);
        }
    }
    for (index, ring) in layout
        .roads
        .iter_mut()
        .enumerate()
        .filter(|(_, r)| r.roundabout)
    {
        let Some(g) = ring.geometries.first() else {
            return Err(invalid("Select a roundabout"));
        };
        let radius = ring.length / (2. * PI);
        let center = [g.x - radius * g.hdg.sin(), g.y + radius * g.hdg.cos()];
        let start = g.hdg - FRAC_PI_2;
        let mut angles = ends
            .iter()
            .filter_map(|p| {
                let (x, y) = (p.x - center[0], p.y - center[1]);
                ((x.hypot(y) - radius).abs() < 1e-5 && p.z.abs() < 1e-5)
                    .then(|| (y.atan2(x) - start).rem_euclid(2. * PI))
            })
            .collect::<Vec<_>>();
        if angles.is_empty() {
            continue;
        }
        angles.sort_by(f64::total_cmp);
        let nearest = angles[0].min(2. * PI - angles[angles.len() - 1]);
        // The junction solver bounds the angular sweep of a corner to
        // 40% of the crossing angle (at most a right angle).
        if nearest * radius >= FRAC_PI_2 * 0.4 * radius + 1. {
            continue;
        }
        angles.push(angles[0] + 2. * PI);
        let gap = angles
            .windows(2)
            .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
            .unwrap();
        if nearest >= (gap[1] - gap[0]) * 0.5 - 1e-7 {
            continue;
        }
        undo.push(LayoutEdit::AddRoad {
            road: Box::new(ring.clone()),
            index: Some(index),
        });
        undo.push(LayoutEdit::RemoveRoad {
            id: ring.id.clone(),
        });
        let turn = ((gap[0] + gap[1]) * 0.5).rem_euclid(2. * PI);
        rebase(ring, turn * radius);
        ring.geometries = circle(center, radius, (start + turn).rem_euclid(2. * PI));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn create(
    first: i64,
    center: [f64; 2],
    radius: f64,
    width: f64,
    arms: usize,
    lanes: usize,
    rotation: f64,
    length: f64,
    crossing: bool,
) -> Result<Vec<RoadSpec>, CoreError> {
    if !(3..=6).contains(&arms) || !rotation.is_finite() || length <= 0. {
        return Err(invalid(
            "Choose 3–6 approaches with a positive length and a finite angle",
        ));
    }
    let half = PI / arms as f64;
    let start = rotation.to_radians().rem_euclid(2. * PI);
    let ring = circular_road(first, center, radius, width, lanes, start - half)?;
    let mut roads = vec![ring];
    for i in 0..arms {
        let a = start + 2. * half * i as f64;
        let at = |d: f64| [center[0] + d * a.cos(), center[1] + d * a.sin()];
        let id = first
            .checked_add(i as i64 + 1)
            .ok_or_else(|| invalid("No available road ID"))?;
        let mut arm = crate::straight_street(id, at(radius + length), at(radius), crossing)?;
        // Approach streets have their own cross section and independent lane counts.
        section::resize(&mut arm, [lanes.min(4); 2]);
        roads.push(arm);
    }
    Ok(roads)
}

pub(super) fn resize(
    layout: &RoadLayout,
    id: &str,
    radius: f64,
    width: Option<f64>,
) -> Result<Vec<LayoutEdit>, CoreError> {
    let ring = layout
        .roads
        .iter()
        .find(|r| r.id == id && r.roundabout)
        .ok_or_else(|| invalid("Select a roundabout"))?;
    dimensions(radius, width)?;
    let g = ring.geometries[0];
    let old = ring.length / (2. * PI);
    let center = [g.x - old * g.hdg.sin(), g.y + old * g.hdg.cos()];
    let mut edits = Vec::new();
    if let Some(width) = width {
        for i in 1..=section::counts(ring)[0] as i32 {
            edits.push(LayoutEdit::LaneWidths {
                road: id.into(),
                lane: -i,
                points: vec![[0., width]],
            });
        }
    }
    if (radius - old).abs() < 1e-9 {
        return Ok(edits);
    }
    edits.push(LayoutEdit::StreetGeometry {
        elevations: None,
        id: id.into(),
        points: vec![],
        radii: vec![],
        tangents: vec![],
        geometries: circle(center, radius, g.hdg - FRAC_PI_2),
        auto_width: None,
    });
    for r in layout
        .roads
        .iter()
        .filter(|r| r.auto_junctions && !r.roundabout)
    {
        let shifted = |at: f64| -> Result<Option<[f64; 2]>, CoreError> {
            let p = r.eval_reference_line(at)?.position;
            let (dx, dy) = (p.x - center[0], p.y - center[1]);
            Ok(((dx.hypot(dy) - old).abs() < 1e-6 && p.z.abs() < 1e-6)
                .then_some([center[0] + dx * radius / old, center[1] + dy * radius / old]))
        };
        let (start, end) = (shifted(0.)?, shifted(r.length)?);
        if start.is_some() || end.is_some() {
            edits.push(streets::move_ends(r, start, end)?);
        }
    }
    Ok(edits)
}
