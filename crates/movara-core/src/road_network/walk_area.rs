//! Point destinations on a sampled sidewalk. The graph chooses which surface
//! to enter. On each surface the walker moves in XY, including across it.
use super::{NetworkPedestrian, OpenWorldTraffic, RoadSurface, WalkingPath};
use crate::{CoreError, Vec2, Vec3, road_layout::map_error};
use std::sync::Arc;
mod detour;
mod itinerary;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Bypass {
    // Hazards are append-only until cleared and IDs are never reused.
    obstacle: u64,
    sidewalk: usize,
    goal: Vec3,
    via: Arc<[Vec3]>,
    next: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct SurfaceRoute {
    surface: usize,
    blocked: bool,
    reanchor: bool,
    points: Arc<[Vec3]>,
    next: usize,
}

fn delta(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}
fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}
pub(super) fn projection(p: Vec2, a: Vec2, b: Vec2) -> (f64, f64) {
    let d = delta(b, a);
    let v = delta(p, a);
    let t = (v.dot(d) / d.length_squared().max(1e-20)).clamp(0., 1.);
    (t, Vec2::new(v.x - t * d.x, v.y - t * d.y).length_squared())
}

pub(super) fn segment_clearance2(a: Vec2, b: Vec2, u: Vec2, v: Vec2) -> f64 {
    let travel = delta(b, a);
    let curb = delta(v, u);
    if cross(travel, delta(u, a)) * cross(travel, delta(v, a)) < 0.
        && cross(curb, delta(a, u)) * cross(curb, delta(b, u)) < 0.
    {
        return 0.;
    }
    projection(a, u, v)
        .1
        .min(projection(b, u, v).1)
        .min(projection(u, a, b).1)
        .min(projection(v, a, b).1)
}

impl WalkingPath {
    // Stations remain useful for topological routing and subsequent commands.
    // They do not determine the physical pose of a point-targeted walker.
    pub(super) fn station_at(&self, p: Vec2) -> f64 {
        let mut best = f64::INFINITY;
        let mut station = 0.;
        for (i, w) in self.points.windows(2).enumerate() {
            let (t, d) = projection(p, w[0].xy(), w[1].xy());
            if d < best {
                best = d;
                station = self.stations[i] + (self.stations[i + 1] - self.stations[i]) * t;
            }
        }
        station
    }
}

fn triangle(p: Vec2, a: Vec3, b: Vec3, c: Vec3) -> Option<Vec3> {
    let u = delta(b.xy(), a.xy());
    let v = delta(c.xy(), a.xy());
    let w = delta(p, a.xy());
    let det = cross(u, v);
    if det.abs() < 1e-12 {
        return None;
    }
    let (s, t) = (cross(w, v) / det, cross(u, w) / det);
    (s >= -1e-8 && t >= -1e-8 && s + t <= 1. + 1e-8)
        .then(|| Vec3::new(p.x, p.y, a.z + (b.z - a.z) * s + (c.z - a.z) * t))
}

impl RoadSurface {
    pub(super) fn ground(&self, p: Vec2) -> Option<Vec3> {
        self.inner_boundary
            .windows(2)
            .zip(self.outer_boundary.windows(2))
            .find_map(|(a, b)| {
                triangle(p, a[0], a[1], b[0]).or_else(|| triangle(p, b[0], a[1], b[1]))
            })
    }

    // Distance between the whole swept segment and each curb, including
    // the inside of a bend or a short narrowing between the two endpoints.
    pub(super) fn clear_step(&self, a: Vec2, b: Vec2) -> bool {
        [&self.inner_boundary, &self.outer_boundary]
            .into_iter()
            .all(|edge| {
                edge.windows(2).all(|w| {
                    segment_clearance2(a, b, w[0].xy(), w[1].xy())
                        >= NetworkPedestrian::RADIUS.powi(2) - 1e-9
                })
            })
    }

    fn route_across(
        &self,
        path: &WalkingPath,
        from: Vec3,
        goal: Vec3,
    ) -> Result<Vec<Vec3>, CoreError> {
        let mut result = vec![from];
        if !self.clear_step(from.xy(), goal.xy()) {
            // Subdivide a blocked chord at the sampled path stations. Keep
            // long unobstructed diagonals instead of following every sample.
            let (a, b) = (path.station_at(from.xy()), path.station_at(goal.xy()));
            let mut via: Vec<_> = path
                .points
                .iter()
                .zip(&path.stations)
                .filter(|&(_, s)| *s > a.min(b) && *s < a.max(b))
                .map(|(&p, _)| p)
                .collect();
            if a > b {
                via.reverse();
            }
            fn connect(
                surface: &RoadSurface,
                result: &mut Vec<Vec3>,
                via: &[Vec3],
                goal: Vec3,
            ) -> Result<(), CoreError> {
                let a = result.last().unwrap().xy();
                if !surface.clear_step(a, goal.xy()) {
                    let mid = via.len() / 2;
                    let Some(&p) = via.get(mid) else {
                        return Err(map_error("No walkable path with enough curb clearance"));
                    };
                    connect(surface, result, &via[..mid], p)?;
                    connect(surface, result, &via[mid + 1..], goal)?;
                } else {
                    result.push(goal);
                }
                Ok(())
            }
            connect(self, &mut result, &via, goal)?;
        } else {
            result.push(goal);
        }
        Ok(result)
    }
}

impl OpenWorldTraffic {
    pub(super) fn walk_obstructed(&self, a: Vec3, b: Vec3) -> bool {
        detour::blocked(&self.hazards, a, b)
    }

    /// Keep a chosen side around a group of obstacles until the last
    /// corner is passed. For an impassable strip, wait for a geometry change.
    fn bypass_target(
        &self,
        p: &mut NetworkPedestrian,
        area: &RoadSurface,
        goal: Vec3,
    ) -> Option<Vec3> {
        let Some(obstacle) = self.hazards.last().map(|h| h.id) else {
            p.walk.bypass = None;
            return Some(goal);
        };
        let pos = p.pose.position;
        if let Some(route) = &mut p.walk.bypass
            && route.obstacle == obstacle
            && route.sidewalk == p.sidewalk_index
        {
            if route.via.is_empty() && route.goal == goal {
                return None;
            }
            while route.next < route.via.len()
                && delta(pos.xy(), route.via[route.next].xy()).length() < 1e-5
            {
                route.next += 1;
            }
            if let Some(&via) = route.via.get(route.next)
                && !detour::blocked(&self.hazards, pos, via)
                && area.clear_step(pos.xy(), via.xy())
            {
                return Some(via);
            }
        }
        p.walk.bypass = None;
        if !detour::blocked(&self.hazards, pos, goal) {
            return Some(goal);
        }
        let points = detour::plan(area, vec![pos, goal], &self.hazards).unwrap_or_default();
        let via = if points.is_empty() {
            &[][..]
        } else {
            &points[1..points.len() - 1]
        };
        p.walk.bypass = Some(Bypass {
            obstacle,
            sidewalk: p.sidewalk_index,
            goal,
            via: via.into(),
            next: 0,
        });
        via.first().copied()
    }

    // A clear tangent around the nearest obstruction provides a temporary heading.
    // Use the same side of travel for a symmetric encounter. Reserve actual
    // steps in the usual swept-body pass, including against other surfaces.
    pub(super) fn passing_target(
        &self,
        person: &mut NetworkPedestrian,
        area: &RoadSurface,
        goal: Vec3,
    ) -> Option<Vec3> {
        let goal = self.bypass_target(person, area, goal)?;
        let pos = person.pose.position.xy();
        let v = delta(goal.xy(), pos);
        let length = v.length();
        let walkers = self.pedestrians.iter().filter(|other| {
            other.id != person.id
                && other.sidewalk_index == person.sidewalk_index
                && (other.pose.position.z - person.pose.position.z).abs()
                    < NetworkPedestrian::HEIGHT
        });
        let blocker = walkers
            .filter_map(|other| {
                let center = other.pose.position;
                let q = delta(center.xy(), pos);
                let clearance = 2. * NetworkPedestrian::RADIUS + 0.12;
                let forward = v.dot(q);
                (forward > 0.
                    && forward <= length * (length + clearance)
                    && q.length_squared() < (clearance + 2.2).powi(2)
                    && cross(v, q).abs() < length * clearance)
                    .then_some((q, clearance, other))
            })
            .min_by(|(a, r, _), (b, t, _)| (a.length() - r).total_cmp(&(b.length() - t)));
        let Some((q, clearance, other)) = blocker else {
            return Some(goal);
        };
        let opposing = other.direction != person.direction;
        // At a dead end an oncoming walker may cover the turnaround point.
        // Pass them, but keep the queue in order at a shared crossing.
        let passing = opposing
            && matches!(
                other.behavior,
                crate::PedestrianBehaviorState::SidewalkWalk { .. }
            )
            && !matches!(person.walk.next_crossing, Some((_, _, true)));
        if !passing && delta(v, q).length() < clearance - 0.12 {
            return (q.length() > clearance + 0.35).then_some(goal);
        }
        // Opposing walkers can both aim at the same curb. The bearing to
        // that shared goal flips while they sidestep. Use the sidewalk
        // tangent to keep the passing side stable through the encounter.
        let side = if opposing && q.length() < 1.5 {
            let path = &self.sidewalks[person.sidewalk_index];
            let (sin, cos) = path
                .pose(person.s_along_path, person.direction)
                .ok()?
                .yaw
                .sin_cos();
            if q.y * cos - q.x * sin < -NetworkPedestrian::RADIUS {
                1.
            } else {
                -1.
            }
        } else if cross(v, q) < -1e-7 {
            1.
        } else {
            -1.
        };
        let angle = (clearance / q.length()).min(1.).asin();
        for sign in [side, -side] {
            let (sin, cos) = (q.y.atan2(q.x) + sign * angle).sin_cos();
            // A full tangent may run past the kerb. Shorten the probe on
            // the chosen side before trying the other one. Taking turns
            // reversing into the same space traps both walkers at a landing.
            let close = opposing && q.length() < 1.5;
            if close && sign != side && v.x * cos + v.y * sin < 0. {
                continue;
            }
            let scales: &[f64] = if close {
                &[1., 0.5, 0.25, 0.125, 0.0625]
            } else {
                &[1.]
            };
            for &scale in scales {
                let reach = q.length() * scale;
                let probe = Vec2::new(pos.x + cos * reach, pos.y + sin * reach);
                if let Some(target) = area.ground(probe)
                    && area.clear_step(pos, probe)
                    && area.clear_step(probe, goal.xy())
                    && !detour::blocked(&self.hazards, person.pose.position, target)
                    && !detour::blocked(&self.hazards, target, goal)
                {
                    return Some(target);
                }
            }
        }
        if opposing && q.length() < 1.5 {
            return None;
        }
        // At an end or a tight bend a full tangent can leave the surface.
        // Try a shorter step normal to the line between walkers. Its distance
        // from the other walker increases throughout the step.
        if q.length() <= clearance + 0.35 {
            for sign in [side, -side] {
                let d = sign * 0.28 / q.length().max(1e-6);
                let probe = Vec2::new(pos.x - q.y * d, pos.y + q.x * d);
                if let Some(target) = area.ground(probe)
                    && area.clear_step(pos, probe)
                    && !detour::blocked(&self.hazards, person.pose.position, target)
                {
                    return Some(target);
                }
            }
        }
        // Approach a narrow bottleneck, then wait for a gap.
        (q.length() > clearance + 0.35).then_some(goal)
    }

    pub(super) fn advance_on_surface(
        &self,
        p: &mut NetworkPedestrian,
        dt: f64,
    ) -> Result<bool, CoreError> {
        let plan = p.walk.journey.as_mut().unwrap().surface.as_mut().unwrap();
        if plan.reanchor && plan.points[0] != p.pose.position {
            let area = &self.network.road_surfaces[plan.surface];
            let sidewalk = &self.sidewalks[p.sidewalk_index];
            let goal = *plan.points.last().unwrap();
            let base = area.route_across(sidewalk, p.pose.position, goal)?;
            let revised = detour::plan(area, base, &self.hazards);
            plan.blocked = revised.is_none();
            if let Some(points) = revised {
                plan.points = points.into();
                plan.next = 1;
            }
            p.walk.bypass = None;
        }
        plan.reanchor = false;
        if plan.blocked {
            p.speed = 0.;
            return Ok(false);
        }
        let waypoint = plan.points[plan.next];
        let surface = plan.surface;
        let at_seam = self.network.road_surfaces[surface]
            .ground(p.pose.position.xy())
            .is_none();
        let goal = if at_seam {
            waypoint
        } else {
            let Some(goal) = self.passing_target(p, &self.network.road_surfaces[surface], waypoint)
            else {
                p.speed = 0.;
                return Ok(false);
            };
            goal
        };
        let pos = p.pose.position;
        let v = delta(goal.xy(), pos.xy());
        let d = v.length();
        let speed =
            self.pedestrian_model()
                .speed(p.speed, p.preferred_pace(), f64::INFINITY, 0., dt);
        let travel = speed * dt;
        let distance = d.hypot(goal.z - pos.z);
        let next = if distance <= travel {
            goal
        } else if at_seam {
            // While stepping through a seam the trailing foot can still be
            // on the previous surface. Reach the shared entrance first.
            super::geometry::blend_point(pos, goal, travel / distance)
        } else {
            let xy = Vec2::new(
                pos.x + v.x * travel / distance,
                pos.y + v.y * travel / distance,
            );
            self.network.road_surfaces[surface]
                .ground(xy)
                .ok_or_else(|| map_error("Walking step outside sidewalk"))?
        };
        let moved = delta(next.xy(), pos.xy()).length().hypot(next.z - pos.z);
        let station = self.sidewalks[p.sidewalk_index].station_at(next.xy());
        if let Some((last, remaining)) = p.walk.last_crossing {
            p.walk.last_crossing = (remaining > moved).then_some((last, remaining - moved));
        }
        if (station - p.s_along_path).abs() > 1e-8 {
            p.direction = (station - p.s_along_path).signum();
        }
        p.s_along_path = station;
        p.pose.position = next;
        if d > 1e-9 {
            p.pose.yaw = v.y.atan2(v.x);
            p.pose.pitch = (next.z - pos.z).atan2(d.min(travel));
        }
        p.speed = speed;
        if distance <= travel && goal == waypoint {
            let journey = p.walk.journey.as_mut().unwrap();
            let plan = journey.surface.as_mut().unwrap();
            if plan.next + 1 == plan.points.len() {
                return Ok(true);
            } else {
                plan.next += 1;
            }
        }
        Ok(false)
    }
}
