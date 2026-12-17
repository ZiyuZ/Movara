//! Project road-relative corners and object-local curves using the same surface frame.
use super::*;
use crate::road_layout::{ObjectOutline, OutlinePoint, PlanGeometryKind, RoadObjectSpec};
pub(super) fn project(
    road: &RoadSpec,
    object: &RoadObjectSpec,
) -> Result<Vec<Vec<Vec3>>, CoreError> {
    let (anchor, heading) = road_marker(road, object.s, object.t, object.z_offset, object.hdg)?;
    let local = |x: f64, y: f64, z: f64| {
        let p = object.orient_local(heading, x, y, z);
        Vec3::new(anchor.x + p.x, anchor.y + p.y, anchor.z + p.z)
    };
    object
        .outlines
        .iter()
        .map(|outline| contour(road, outline, local))
        .collect()
}

fn contour(
    road: &RoadSpec,
    outline: &ObjectOutline,
    local: impl Fn(f64, f64, f64) -> Vec3,
) -> Result<Vec<Vec3>, CoreError> {
    let mut ring = Vec::new();
    for p in &outline.points {
        match *p {
            OutlinePoint::Local { u, v, z, .. } => ring.push(local(u, v, z)),
            OutlinePoint::Road { s, t, dz, .. } => ring.push(road_marker(road, s, t, dz, 0.)?.0),
            OutlinePoint::CurveLocal {
                u,
                v,
                z,
                hdg,
                length,
                kind,
                ..
            } => {
                let (sin, cos) = hdg.sin_cos();
                let point = |x, y| local(u + cos * x - sin * y, v + sin * x + cos * y, z);
                // Bound linear interpolation error by max |f''| / (8 n²) on
                // the normalized interval. This also catches cubic S bends
                // whose midpoint lies exactly on the chord.
                let steps = |bound: f64| -> Result<usize, CoreError> {
                    let n = (bound / (8. * 0.002)).sqrt().ceil();
                    if !n.is_finite() || n > 65536. {
                        return Err(map_error("Unbounded outline curve resolution"));
                    }
                    Ok((n as usize).max(1))
                };
                match kind {
                    PlanGeometryKind::Line => ring.extend([point(0., 0.), point(length, 0.)]),
                    PlanGeometryKind::Arc { curvature: k } => {
                        let n = steps(k.abs() * length * length)?;
                        for i in 0..=n {
                            let s = length * (i as f64 / n as f64);
                            let angle = k * s * 0.5;
                            let chord = if angle == 0. {
                                s
                            } else {
                                angle.sin() * s / angle
                            };
                            ring.push(point(chord * angle.cos(), chord * angle.sin()));
                        }
                    }
                    PlanGeometryKind::ParamPoly3 {
                        a_u,
                        b_u,
                        c_u,
                        d_u,
                        a_v,
                        b_v,
                        c_v,
                        d_v,
                        arc_length_range,
                    } => {
                        let range = if arc_length_range { length } else { 1. };
                        let bound = |p: f64| {
                            (2. * c_u + 6. * p * d_u).hypot(2. * c_v + 6. * p * d_v) * range * range
                        };
                        let n = steps(bound(0.).max(bound(range)))?;
                        for i in 0..=n {
                            let p = range * (i as f64 / n as f64);
                            ring.push(point(
                                a_u + p * (b_u + p * (c_u + p * d_u)),
                                a_v + p * (b_v + p * (c_v + p * d_v)),
                            ));
                        }
                    }
                    PlanGeometryKind::Spiral { .. } => {
                        return Err(map_error("Unsupported spiral in a local object outline"));
                    }
                }
            }
        }
    }
    for p in &ring {
        p.validate_finite("object outline")?;
    }
    let same = |a: &Vec3, b: &Vec3| (a.x - b.x).hypot(a.y - b.y) < 1e-7;
    ring.dedup_by(|a, b| same(a, b));
    if ring.len() > 1 && same(&ring[0], ring.last().unwrap()) {
        ring.pop();
    }
    Ok(ring)
}
