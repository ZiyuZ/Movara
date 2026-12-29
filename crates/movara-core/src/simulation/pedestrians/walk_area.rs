//! Point destinations on a sampled sidewalk. The graph chooses which surface
//! to enter. On each surface the walker moves in XY, including across it.
mod detour;
mod itinerary;

use crate::simulation::{Pedestrian, RoadSurface, World};
use crate::{CoreError, Vec2, Vec3, road_layout::map_error};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub(in crate::simulation) struct Bypass {
    // Hazards are append-only until cleared and IDs are never reused.
    obstacle: Option<u64>,
    sidewalk: usize,
    goal: Vec3,
    via: Arc<[Vec3]>,
    next: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::simulation) struct SurfaceRoute {
    surface: usize,
    blocked: bool,
    reanchor: bool,
    points: Arc<[Vec3]>,
    next: usize,
}

pub(crate) use crate::network::walk::{cross, delta, projection, segment_clearance2};
impl World {
    pub(in crate::simulation) fn walk_obstructed(&self, a: Vec3, b: Vec3) -> bool {
        detour::blocked(&self.environment.hazards, a, b)
            || self
                .map
                .scenery
                .walk_blocked(a, b, Pedestrian::RADIUS, Pedestrian::HEIGHT)
    }

    /// Keep a chosen side around a group of obstacles until the last
    /// corner is passed. For an impassable strip, wait for a geometry change.
    fn bypass_target(&self, p: &mut Pedestrian, area: &RoadSurface, goal: Vec3) -> Option<Vec3> {
        let obstacle = self.environment.hazards.last().map(|h| h.id);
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
                && !self.walk_obstructed(pos, via)
                && area.clear_step(pos.xy(), via.xy())
            {
                return Some(via);
            }
        }
        p.walk.bypass = None;
        if !self.walk_obstructed(pos, goal) {
            return Some(goal);
        }
        let points = detour::plan(area, vec![pos, goal], self).unwrap_or_default();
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
    pub(in crate::simulation) fn passing_target(
        &self,
        person: &mut Pedestrian,
        area: &RoadSurface,
        goal: Vec3,
        near: &super::Neighborhood,
    ) -> Option<Vec3> {
        let goal = self.bypass_target(person, area, goal)?;
        let pos = person.pose.position.xy();
        let v = delta(goal.xy(), pos);
        let length = v.length();
        let walkers = near
            .walkers
            .within(person.pose.position, 4.)
            .map(|i| &near.people[i])
            .filter(|other| {
                other.id != person.id
                    // The last metres to a door span both the plaza and
                    // the sidewalk. A passenger keeps their original path
                    // index even while standing in the through stream.
                    && (other.sidewalk_index == person.sidewalk_index
                        || other.in_curb_transfer())
                    && (!other.cyclist || other.sudden_cross.is_none())
                    && (other.pose.position.z - person.pose.position.z).abs() < Pedestrian::HEIGHT
            });
        let blocker = walkers
            .filter_map(|other| {
                let center = other.pose.position;
                let q = delta(center.xy(), pos);
                let clearance = if other.cyclist {
                    if other.speed < 0.2 {
                        super::rider_pivot_radius() + 0.06
                    } else {
                        crate::entity::CYCLIST_WIDTH / 2. + Pedestrian::RADIUS + 0.15
                    }
                } else {
                    2. * Pedestrian::RADIUS + 0.12
                };
                let forward = v.dot(q);
                (forward > 0.
                    && forward <= length * (length + clearance)
                    && q.length_squared() < (clearance + 2.2).powi(2)
                    && cross(v, q).abs() < length * clearance)
                    .then_some((q, clearance, other))
            })
            .min_by(|(a, r, x), (b, t, y)| {
                (a.length() - r)
                    .total_cmp(&(b.length() - t))
                    .then(x.id.cmp(&y.id))
            });
        let Some((q, clearance, other)) = blocker else {
            return Some(goal);
        };
        let opposing =
            other.cyclist || other.direction != person.direction || other.in_curb_transfer();
        // At a dead end an oncoming walker may cover the turnaround point.
        // Pass them, but keep the queue in order at a shared crossing.
        let passing = opposing
            && matches!(
                other.behavior,
                crate::PedestrianBehaviorState::SidewalkWalk { .. }
                    | crate::PedestrianBehaviorState::SidewalkRide { .. }
            )
            && !matches!(person.walk.next_crossing, Some((_, _, true)));
        if !passing && delta(v, q).length() < clearance - 0.12 {
            return (q.length() > clearance + 0.35).then_some(goal);
        }
        // Opposing walkers can both aim at the same curb. The bearing to
        // that shared goal flips while they sidestep. Use the sidewalk
        // tangent to keep the passing side stable through the encounter.
        let side = if opposing && q.length() < 1.5 {
            let path = &self.map.sidewalks[person.sidewalk_index];
            let (sin, cos) = path
                .pose(person.s_along_path, person.direction)
                .ok()?
                .yaw
                .sin_cos();
            if q.y * cos - q.x * sin < -Pedestrian::RADIUS {
                1.
            } else {
                -1.
            }
        } else if cross(v, q) < -1e-7 {
            1.
        } else {
            -1.
        };
        // A narrow boarding strip sometimes fits two bodies but not
        // their preferred social distance. Keep the physical envelopes
        // and the full curb clearance even when edging past a passenger.
        let tight = (other.in_curb_transfer() && other.speed < 0.2)
            .then_some(2. * Pedestrian::RADIUS + 0.001);
        for radius in std::iter::once(clearance).chain(tight) {
            let angle = (radius / q.length()).min(1.).asin();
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
                        && !self.walk_obstructed(person.pose.position, target)
                        && !self.walk_obstructed(target, goal)
                    {
                        return Some(target);
                    }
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
                    && !self.walk_obstructed(person.pose.position, target)
                {
                    return Some(target);
                }
            }
        }
        // Approach a narrow bottleneck, then wait for a gap.
        (q.length() > clearance + 0.35).then_some(goal)
    }

    pub(in crate::simulation) fn advance_on_surface(
        &self,
        p: &mut Pedestrian,
        dt: f64,
        near: &super::Neighborhood,
    ) -> Result<bool, CoreError> {
        let plan = p.walk.journey.as_mut().unwrap().surface.as_mut().unwrap();
        if plan.reanchor && plan.points[0] != p.pose.position {
            let area = &self.map.network.view.road_surfaces[plan.surface];
            let sidewalk = &self.map.sidewalks[p.sidewalk_index];
            let goal = *plan.points.last().unwrap();
            let base = area.route_across(sidewalk, p.pose.position, goal)?;
            let revised = detour::plan(area, base, self);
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
        let at_seam = self.map.network.view.road_surfaces[surface]
            .ground(p.pose.position.xy())
            .is_none();
        let goal = if at_seam {
            waypoint
        } else {
            let Some(goal) = self.passing_target(
                p,
                &self.map.network.view.road_surfaces[surface],
                waypoint,
                near,
            ) else {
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
            crate::network::geometry::blend_point(pos, goal, travel / distance)
        } else {
            let xy = Vec2::new(
                pos.x + v.x * travel / distance,
                pos.y + v.y * travel / distance,
            );
            self.map.network.view.road_surfaces[surface]
                .ground(xy)
                .ok_or_else(|| map_error("Walking step outside sidewalk"))?
        };
        let moved = delta(next.xy(), pos.xy()).length().hypot(next.z - pos.z);
        let station = self.map.sidewalks[p.sidewalk_index].station_at(next.xy());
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
