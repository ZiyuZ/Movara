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

fn dimensions(radius: f64, width: f64) -> Result<(), CoreError> {
    if !(10.0..=500.).contains(&radius) || !(2.5..=8.).contains(&width) {
        return Err(invalid(
            "Use an island radius of 10–500 m and a lane width of 2.5–8 m",
        ));
    }
    Ok(())
}

pub(crate) fn validate(r: &RoadSpec) -> Result<(), CoreError> {
    if section::counts(r) != [1, 0]
        || r.geometries.len() != 4
        || !r.control_points.is_empty()
        || r.junction_crosswalk_width.is_some()
        || !r.objects.is_empty()
        || r.lane_sections[0].right[0].widths.len() != 1
        || r.elevations
            .iter()
            .any(|p| p.a != 0. || p.b != 0. || p.c != 0. || p.d != 0.)
    {
        return Err(invalid(
            "Keep the roundabout level with one continuous lane and place crossings on the approaches",
        ));
    }
    let radius = r.length / (2. * PI);
    dimensions(radius, r.lane_sections[0].right[0].widths[0].a)?;
    if !r.geometries.iter().all(|g|matches!(g.kind,PlanGeometryKind::Arc{curvature} if (curvature*radius-1.).abs()<1e-9 && (g.length/radius-FRAC_PI_2).abs()<1e-9)){
        return Err(invalid("Use the island radius to edit the roundabout"));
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
    rotation: f64,
    length: f64,
    crossing: bool,
) -> Result<Vec<RoadSpec>, CoreError> {
    dimensions(radius, width)?;
    if !(3..=6).contains(&arms) || !rotation.is_finite() || length <= 0. {
        return Err(invalid(
            "Choose 3–6 approaches with a positive length and a finite angle",
        ));
    }
    let mut ring = crate::straight_street(first, [0., 0.], [10., 0.], false)?;
    ring.roundabout = true;
    ring.name = format!("Roundabout {first}");
    let half = PI / arms as f64;
    let start = rotation.to_radians().rem_euclid(2. * PI);
    ring.geometries = circle(center, radius, start - half);
    ring.length = 2. * PI * radius;
    section::initialise(&mut ring, [vec![width], vec![]]);
    let mut roads = vec![ring];
    for i in 0..arms {
        let a = start + 2. * half * i as f64;
        let at = |d: f64| [center[0] + d * a.cos(), center[1] + d * a.sin()];
        let id = first
            .checked_add(i as i64 + 1)
            .ok_or_else(|| invalid("No available road ID"))?;
        roads.push(crate::straight_street(
            id,
            at(radius + length),
            at(radius),
            crossing,
        )?);
    }
    Ok(roads)
}

pub(super) fn resize(
    layout: &RoadLayout,
    id: &str,
    radius: f64,
    width: f64,
) -> Result<Vec<LayoutEdit>, CoreError> {
    dimensions(radius, width)?;
    let ring = layout
        .roads
        .iter()
        .find(|r| r.id == id && r.roundabout)
        .ok_or_else(|| invalid("Select a roundabout"))?;
    let g = ring.geometries[0];
    let old = ring.length / (2. * PI);
    let center = [g.x - old * g.hdg.sin(), g.y + old * g.hdg.cos()];
    let mut edits = vec![LayoutEdit::LaneWidths {
        road: id.into(),
        lane: -1,
        points: vec![[0., width]],
    }];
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
        let mut points = r.control_points.clone();
        if points.is_empty() {
            for s in [0., r.length] {
                let p = r.eval_reference_line(s)?.position;
                points.push([p.x, p.y]);
            }
        }
        let mut changed = false;
        for i in [0, points.len() - 1] {
            let dx = points[i][0] - center[0];
            let dy = points[i][1] - center[1];
            if (dx.hypot(dy) - old).abs() < 1e-6
                && crate::road_project::profile::sample(r, if i == 0 { 0. } else { r.length })[1]
                    .abs()
                    < 1e-6
            {
                points[i] = [center[0] + dx * radius / old, center[1] + dy * radius / old];
                changed = true;
            }
        }
        if changed {
            if r.control_points.is_empty()
                && !matches!(
                    r.geometries.as_slice(),
                    [PlanGeometry {
                        kind: PlanGeometryKind::Line,
                        ..
                    }]
                )
            {
                return Err(invalid(
                    "Adjust the curved approach before resizing the island",
                ));
            }
            edits.push(LayoutEdit::StreetPath {
                id: r.id.clone(),
                points,
                radii: r.corner_radii.clone(),
                tangents: r.tangents.clone(),
            });
        }
    }
    Ok(edits)
}
