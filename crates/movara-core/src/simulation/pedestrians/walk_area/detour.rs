//! Replan within one walkable surface when the obstacle set changes.
use super::{Pedestrian, RoadSurface, Vec2, Vec3, World, delta, segment_clearance2};
use crate::{environment::RoadHazard, network::are_vertically_separated};

fn corners(h: &RoadHazard, margin: f64) -> [Vec2; 4] {
    let (sin, cos) = h.pose.yaw.sin_cos();
    let x = h.length * 0.5 + margin;
    let y = h.width * 0.5 + margin;
    let p = h.pose.position;
    [(x, y), (-x, y), (-x, -y), (x, -y)]
        .map(|(u, v)| Vec2::new(p.x + u * cos - v * sin, p.y + u * sin + v * cos))
}

fn obstructs(h: &RoadHazard, a: Vec3, b: Vec3) -> bool {
    let d = delta(b.xy(), a.xy());
    let t =
        (delta(h.pose.position.xy(), a.xy()).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
    let z = a.z + (b.z - a.z) * t;
    if !h.kind.is_blocking()
        || are_vertically_separated(z, Pedestrian::HEIGHT, h.pose.position.z, h.height)
    {
        return false;
    }
    let (sin, cos) = h.pose.yaw.sin_cos();
    let v = delta(a.xy(), h.pose.position.xy());
    if (v.x * cos + v.y * sin).abs() <= h.length * 0.5
        && (v.y * cos - v.x * sin).abs() <= h.width * 0.5
    {
        return true;
    }
    let c = corners(h, 0.);
    (0..4).any(|i| {
        segment_clearance2(a.xy(), b.xy(), c[i], c[(i + 1) % 4]) < Pedestrian::RADIUS.powi(2)
    })
}

pub(super) fn blocked(hazards: &[RoadHazard], a: Vec3, b: Vec3) -> bool {
    hazards.iter().any(|h| obstructs(h, a, b))
}

/// The unobstructed route supplies vertices around bends. Add alternative
/// vertices on both sides of *every* obstacle, then find the shortest visible
/// polyline. No graph is constructed on an unobstructed walk.
pub(super) fn plan(area: &RoadSurface, base: Vec<Vec3>, world: &World) -> Option<Vec<Vec3>> {
    if !base.windows(2).any(|p| world.walk_obstructed(p[0], p[1])) {
        return Some(base);
    }
    let corners_near =
        world
            .map
            .scenery
            .walking_corners(&base, Pedestrian::RADIUS, Pedestrian::HEIGHT);
    let goal = base.len() - 1;
    let mut nodes = base;
    for point in corners_near {
        if let Some(p) = area.ground(point)
            && area.clear_step(point, point)
            && !world.walk_obstructed(p, p)
        {
            nodes.push(p);
        }
    }
    for h in world
        .environment
        .hazards
        .iter()
        .filter(|h| h.kind.is_blocking())
    {
        for point in corners(h, Pedestrian::RADIUS + 0.06) {
            if let Some(p) = area.ground(point)
                && !are_vertically_separated(p.z, Pedestrian::HEIGHT, h.pose.position.z, h.height)
                && area.clear_step(point, point)
                && !world.walk_obstructed(p, p)
            {
                nodes.push(p);
            }
        }
    }
    let mut cost = vec![f64::INFINITY; nodes.len()];
    let mut prev = vec![0; nodes.len()];
    let mut closed = vec![false; nodes.len()];
    cost[0] = 0.;
    loop {
        let i = (0..nodes.len())
            .filter(|&i| !closed[i] && cost[i].is_finite())
            .min_by(|&i, &j| cost[i].total_cmp(&cost[j]))?;
        if i == goal {
            break;
        }
        closed[i] = true;
        let a = nodes[i];
        for (j, &b) in nodes.iter().enumerate() {
            if closed[j] {
                continue;
            }
            let next = cost[i] + delta(b.xy(), a.xy()).length().hypot(b.z - a.z);
            if next < cost[j] && area.clear_step(a.xy(), b.xy()) && !world.walk_obstructed(a, b) {
                cost[j] = next;
                prev[j] = i;
            }
        }
    }
    let mut route = vec![nodes[goal]];
    let mut i = goal;
    while i != 0 {
        i = prev[i];
        route.push(nodes[i]);
    }
    route.reverse();
    Some(round_corners(area, &route, world))
}

// Round only where the walker's entire footprint still clears the curb
// and all obstacles. A narrow bend can require the original corner.
fn round_corners(area: &RoadSurface, route: &[Vec3], world: &World) -> Vec<Vec3> {
    use crate::network::geometry::blend_point;
    let mut out = vec![route[0]];
    for w in route.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let ab = delta(a.xy(), b.xy()).length();
        let bc = delta(c.xy(), b.xy()).length();
        let mut rounded = false;
        for cut in [0.8_f64, 0.4, 0.2] {
            let left = blend_point(b, a, (cut / ab).min(0.4));
            let right = blend_point(b, c, (cut / bc).min(0.4));
            let arc = (0..=6)
                .map(|i| {
                    let t = f64::from(i) / 6.;
                    area.ground(
                        blend_point(blend_point(left, b, t), blend_point(b, right, t), t).xy(),
                    )
                })
                .collect::<Option<Vec<_>>>();
            if let Some(arc) = arc
                && arc.windows(2).all(|p| {
                    area.clear_step(p[0].xy(), p[1].xy()) && !world.walk_obstructed(p[0], p[1])
                })
            {
                out.extend(arc);
                rounded = true;
                break;
            }
        }
        if !rounded {
            out.push(b);
        }
    }
    out.push(*route.last().unwrap());
    out
}
