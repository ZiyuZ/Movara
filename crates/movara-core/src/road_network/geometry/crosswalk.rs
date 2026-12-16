//! Convert an OpenDRIVE crossing footprint into a world-space walkable area.
//! Road corners already have their own stations. Only local corners use the
//! object pose. The route is derived from the footprint, not its bounding box.
mod route;
use super::*;
use crate::Vec2;
use crate::road_layout::{ObjectOutline, OutlinePoint, PlanGeometryKind, RoadObjectSpec};

impl Crosswalk3D {
    /// Plan-view membership. Contour boundaries use even-odd fill, so refuge
    /// islands remain outside the walking surface.
    pub fn contains_xy(&self, point: Vec2) -> bool {
        if !self.contours.is_empty() {
            return contains(&self.contours, point);
        }
        if self.centerline.len() >= 2 {
            return self.centerline.windows(2).enumerate().any(|(i, w)| {
                let v = Vec2::new(w[1].x - w[0].x, w[1].y - w[0].y);
                let r = Vec2::new(point.x - w[0].x, point.y - w[0].y);
                let t = r.dot(v) / v.length_squared();
                // Round joins between successive segments, flat end caps.
                if (i == 0 && t < 0.) || (i + 2 == self.centerline.len() && t > 1.) {
                    return false;
                }
                let t = t.clamp(0., 1.);
                (r.x - t * v.x).hypot(r.y - t * v.y) <= self.width * 0.5
            });
        }
        let (s, c) = self.heading.sin_cos();
        let (x, y) = (point.x - self.center.x, point.y - self.center.y);
        (c * x + s * y).abs() <= self.length * 0.5 && (c * y - s * x).abs() <= self.width * 0.5
    }
}

fn contains(contours: &[Vec<Vec3>], point: Vec2) -> bool {
    contours.iter().fold(false, |inside, ring| {
        inside
            ^ crate::math::polygon_contains(&ring.iter().map(|p| p.xy()).collect::<Vec<_>>(), point)
    })
}

pub(super) fn compile(road: &RoadSpec, object: &RoadObjectSpec) -> Result<Crosswalk3D, CoreError> {
    let (anchor, heading) = road_marker(road, object.s, object.t, object.z_offset, object.hdg)?;
    let local = |x: f64, y: f64, z: f64| {
        let p = object.orient_local(heading, x, y, z);
        Vec3::new(anchor.x + p.x, anchor.y + p.y, anchor.z + p.z)
    };
    let mut contours = Vec::new();
    let mut islands = Vec::new();
    for outline in &object.outlines {
        let ring = contour(road, outline, local)?;
        if ring.len() < 3 || route::area(&ring).abs() < 1e-8 || outline.closed == Some(false) {
            return Err(map_error(format!(
                "Road {} crossing {} needs a closed outline with nonzero area",
                road.id, object.id
            )));
        }
        if outline.outer == Some(false) {
            islands.push(ring);
        } else {
            contours.push(ring);
        }
    }
    for hole in &islands {
        if !hole.iter().all(|p| contains(&contours, p.xy())) {
            return Err(map_error(format!(
                "Road {} crossing {} has an inner outline outside its boundary",
                road.id, object.id
            )));
        }
    }
    contours.sort_by(|a, b| route::area(b).abs().total_cmp(&route::area(a).abs()));
    contours.extend(islands);
    let route = route::through(&contours, heading);
    Ok(Crosswalk3D {
        id: object.id.clone(),
        owner: object.crossing_owner.clone(),
        signal_junction_id: None,
        signal_group: signal_group_for_direction(route.heading.cos(), route.heading.sin()),
        landings: None,
        landing_points: None,
        contours,
        centerline: route.points,
        center: route.center,
        heading: route.heading,
        length: route.length,
        width: route.width,
    })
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
                        return Err(map_error("Unbounded crosswalk curve resolution"));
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
                        return Err(map_error("Unsupported spiral in a local crosswalk outline"));
                    }
                }
            }
        }
    }
    for p in &ring {
        p.validate_finite("crosswalk outline")?;
    }
    let same = |a: &Vec3, b: &Vec3| (a.x - b.x).hypot(a.y - b.y) < 1e-7;
    ring.dedup_by(|a, b| same(a, b));
    if ring.len() > 1 && same(&ring[0], ring.last().unwrap()) {
        ring.pop();
    }
    Ok(ring)
}
