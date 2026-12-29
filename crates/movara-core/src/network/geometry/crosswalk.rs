//! Convert an OpenDRIVE crossing footprint into a world-space walkable area.
//! Road corners already have their own stations. Only local corners use the
//! object pose. The route is derived from the footprint, not its bounding box.
mod route;

use super::*;
use crate::Vec2;
use crate::road_layout::RoadObjectSpec;

/// For an unlabelled transverse zebra at a road end, its actual junction link
/// is stronger evidence than proximity to a junction's centre. Never transfer
/// this hint to another road by object name or across an ambiguous short link.
pub(super) fn adjacent_junction<'a>(
    road: &'a RoadSpec,
    object: &RoadObjectSpec,
) -> Option<&'a str> {
    if object.crossing_owner.is_some() || !object.outlines.is_empty() {
        return None;
    }
    let (sin, cos) = object.hdg.sin_cos();
    if sin.abs() <= cos.abs() {
        return None;
    }
    // Allow at most half a stripe band's width beyond the footprint.
    let reach = (object.length * cos.abs() + object.width * (1. + sin.abs())) * 0.5;
    let link = match (object.s <= reach, road.length - object.s <= reach) {
        (true, false) => road.predecessor.as_ref(),
        (false, true) => road.successor.as_ref(),
        _ => None,
    }?;
    (link.element_type == LinkElementType::Junction).then_some(link.element_id.as_str())
}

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

pub(crate) fn compile(road: &RoadSpec, object: &RoadObjectSpec) -> Result<Crosswalk3D, CoreError> {
    let (_, heading) = road_marker(road, object.s, object.t, object.z_offset, object.hdg)?;
    let mut contours = Vec::new();
    let mut islands = Vec::new();
    for (outline, ring) in object
        .outlines
        .iter()
        .zip(super::outlines::project(road, object)?)
    {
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
