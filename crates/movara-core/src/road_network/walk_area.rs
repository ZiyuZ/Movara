//! Point destinations on a sampled sidewalk. The graph chooses which surface
//! to enter. On the final surface the walker moves in XY, including across it.
use super::{
    NetworkPedestrian, OpenWorldTraffic, RoadSurface, SidewalkPosition, WalkRoute, WalkingPath,
};
use crate::{
    CoreError, Vec2, Vec3,
    road_layout::{map_error, parameter_error},
};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct SurfaceRoute {
    surface: usize,
    points: Arc<[Vec3]>,
    next: usize,
}

fn delta(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}
fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}
fn projection(p: Vec2, a: Vec2, b: Vec2) -> (f64, f64) {
    let d = delta(b, a);
    let v = delta(p, a);
    let t = (v.dot(d) / d.length_squared().max(1e-20)).clamp(0., 1.);
    (t, Vec2::new(v.x - t * d.x, v.y - t * d.y).length_squared())
}

impl WalkingPath {
    // Stations remain useful for topological routing and subsequent commands.
    // They do not determine the physical pose of a point-targeted walker.
    fn station_at(&self, p: Vec2) -> f64 {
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
    fn ground(&self, p: Vec2) -> Option<Vec3> {
        self.inner_boundary
            .windows(2)
            .zip(self.outer_boundary.windows(2))
            .find_map(|(a, b)| {
                triangle(p, a[0], a[1], b[0]).or_else(|| triangle(p, b[0], a[1], b[1]))
            })
    }

    // Distance between the whole swept segment and each curb, including
    // the inside of a bend or a short narrowing between the two endpoints.
    fn clear_step(&self, a: Vec2, b: Vec2) -> bool {
        let travel = delta(b, a);
        let radius2 = NetworkPedestrian::RADIUS.powi(2) - 1e-9;
        [&self.inner_boundary, &self.outer_boundary]
            .into_iter()
            .all(|edge| {
                edge.windows(2).all(|w| {
                    let (u, v) = (w[0].xy(), w[1].xy());
                    let curb = delta(v, u);
                    let crosses = cross(travel, delta(u, a)) * cross(travel, delta(v, a)) < 0.
                        && cross(curb, delta(a, u)) * cross(curb, delta(b, u)) < 0.;
                    !crosses
                        && projection(a, u, v).1 >= radius2
                        && projection(b, u, v).1 >= radius2
                        && projection(u, a, b).1 >= radius2
                        && projection(v, a, b).1 >= radius2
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

impl NetworkPedestrian {
    /// Exact physical destination, when the task specifies a surface point.
    pub fn destination_point(&self) -> Option<Vec3> {
        self.walk
            .journey
            .as_ref()?
            .surface
            .as_ref()?
            .points
            .last()
            .copied()
    }
}

impl OpenWorldTraffic {
    /// Assign a world-space point on a specific sidewalk. Invalid targets
    /// leave the previous task intact. The returned preview includes crossings.
    pub fn set_pedestrian_point(
        &mut self,
        id: u64,
        sidewalk: usize,
        point: Vec2,
    ) -> Result<(WalkRoute, Vec<Vec3>), CoreError> {
        point.validate_finite("destination")?;
        let (index, from) = self.walk_start(id)?;
        let key = self
            .network
            .sidewalk_keys
            .get(sidewalk)
            .ok_or_else(|| parameter_error("sidewalk", "Unknown sidewalk"))?;
        let (surface, area) = self
            .network
            .road_surfaces
            .iter()
            .enumerate()
            .find(|(_, s)| s.key == *key && s.kind == "sidewalk")
            .ok_or_else(|| map_error("Missing sidewalk surface"))?;
        let goal = area
            .ground(point)
            .ok_or_else(|| parameter_error("destination", "Choose a point inside the sidewalk"))?;
        let pose = crate::Pose3 {
            position: goal,
            ..crate::Pose3::planar(point.x, point.y, 0.)
        };
        if self.hazards.iter().any(|h| {
            h.overlaps(
                pose,
                self.pedestrians[index].footprint(),
                NetworkPedestrian::HEIGHT,
            )
        }) {
            return Err(parameter_error(
                "destination",
                "Destination is blocked by an obstacle",
            ));
        }
        if !area.clear_step(point, point) {
            return Err(parameter_error(
                "destination",
                "Keep at least 0.35 m from the curb",
            ));
        }
        let path = &self.sidewalks[sidewalk];
        let to = SidewalkPosition {
            sidewalk,
            s: path.station_at(point),
        };
        let mut route = self.pedestrian_route(from, to)?;
        let (last, prior) = route.legs.split_last().unwrap();
        let start = if prior.is_empty() {
            self.pedestrians[index].pose.position
        } else {
            path.pose(last.from.s, 1.)?.position
        };
        let points = area.route_across(path, start, goal)?;
        route.distance_m -= (last.to_s - last.from.s).abs();
        route.distance_m += points
            .windows(2)
            .map(|w| delta(w[0].xy(), w[1].xy()).length().hypot(w[1].z - w[0].z))
            .sum::<f64>();
        let mut line = self.walking_line(prior)?;
        line.extend_from_slice(&points);
        line.dedup();
        self.assign_walk(
            index,
            Some(route.clone()),
            Some(SurfaceRoute {
                surface,
                points: points.into(),
                next: usize::from(prior.is_empty()),
            }),
        );
        Ok((route, line))
    }

    // A clear tangent around the nearest obstruction provides a temporary heading.
    // Use the same side of travel for a symmetric encounter. Reserve actual
    // steps in the usual swept-body pass, including against other surfaces.
    fn passing_target(
        &self,
        person: &NetworkPedestrian,
        area: &RoadSurface,
        goal: Vec3,
    ) -> Option<Vec3> {
        let pos = person.pose.position.xy();
        let v = delta(goal.xy(), pos);
        let length = v.length();
        let walkers = self
            .pedestrians
            .iter()
            .filter(|other| {
                other.id != person.id
                    && other.sidewalk_index == person.sidewalk_index
                    && (other.pose.position.z - person.pose.position.z).abs()
                        < NetworkPedestrian::HEIGHT
            })
            .map(|other| (other.pose.position, NetworkPedestrian::RADIUS));
        // Use a circumscribed circle to steer around rotated obstacles. The
        // final contact test still uses their actual rectangular footprint.
        let hazards = self
            .hazards
            .iter()
            .filter(|h| {
                h.kind.is_blocking()
                    && !super::are_vertically_separated(
                        person.pose.position.z,
                        NetworkPedestrian::HEIGHT,
                        h.pose.position.z,
                        h.height,
                    )
            })
            .map(|h| (h.pose.position, 0.5 * h.width.hypot(h.length)));
        let blocker = walkers
            .chain(hazards)
            .filter_map(|(center, radius)| {
                let q = delta(center.xy(), pos);
                let clearance = radius + NetworkPedestrian::RADIUS + 0.12;
                let forward = v.dot(q);
                (forward > 0.
                    && forward <= length * (length + clearance)
                    && q.length_squared() < (clearance + 2.2).powi(2)
                    && cross(v, q).abs() < length * clearance)
                    .then_some((q, clearance))
            })
            .min_by(|(a, r), (b, t)| (a.length() - r).total_cmp(&(b.length() - t)));
        let Some((q, clearance)) = blocker else {
            return Some(goal);
        };
        if delta(v, q).length() < clearance - 0.12 {
            return (q.length() > clearance + 0.35).then_some(goal);
        }
        let side = if cross(v, q) < -1e-7 { 1. } else { -1. };
        let angle = (clearance / q.length()).min(1.).asin();
        for sign in [side, -side] {
            let (sin, cos) = (q.y.atan2(q.x) + sign * angle).sin_cos();
            let probe = Vec2::new(pos.x + cos * q.length(), pos.y + sin * q.length());
            if let Some(target) = area.ground(probe)
                && area.clear_step(pos, probe)
                && area.clear_step(probe, goal.xy())
            {
                return Some(target);
            }
        }
        // Approach a narrow bottleneck, then wait for a gap.
        (q.length() > clearance + 0.35).then_some(goal)
    }

    pub(super) fn advance_on_surface(
        &self,
        p: &mut NetworkPedestrian,
        dt: f64,
    ) -> Result<(), CoreError> {
        let plan = p.walk.journey.as_ref().unwrap().surface.as_ref().unwrap();
        let waypoint = plan.points[plan.next];
        let goal = if plan.next == 0 {
            waypoint
        } else {
            let Some(goal) =
                self.passing_target(p, &self.network.road_surfaces[plan.surface], waypoint)
            else {
                p.speed = 0.;
                return Ok(());
            };
            goal
        };
        let pos = p.pose.position;
        let v = delta(goal.xy(), pos.xy());
        let d = v.length();
        let speed = self
            .pedestrian_model()
            .speed(p.speed, p.walk.pace, f64::INFINITY, 0., dt);
        let travel = speed * dt;
        let distance = d.hypot(goal.z - pos.z);
        let next = if distance <= travel {
            goal
        } else if plan.next == 0 {
            // While stepping through a seam the trailing foot can still be
            // on the previous surface. Reach the shared entrance first.
            super::geometry::blend_point(pos, goal, travel / distance)
        } else {
            let xy = Vec2::new(
                pos.x + v.x * travel / distance,
                pos.y + v.y * travel / distance,
            );
            self.network.road_surfaces[plan.surface]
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
                p.speed = 0.;
                journey.arrived = true;
            } else {
                plan.next += 1;
            }
        }
        Ok(())
    }
}
