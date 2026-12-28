//! Short-horizon foot placement inside the walkable crossing strip.
use super::*;

/// Locally observed motion only. When the front of a turning car has passed,
/// a pedestrian still needs to clear its outside rear corner.
struct PassingBody {
    pos: Vec3,
    sin: f64,
    cos: f64,
    half_length: f64,
    half_width: f64,
    speed: f64,
    braking: f64,
    curvature: f64,
}

impl PassingBody {
    fn new(car: &Vehicle, length: f64, width: f64) -> Self {
        let (sin, cos) = car.pose.yaw.sin_cos();
        let a = car.realized_acceleration;
        let braking = -(cos * a.x + sin * a.y).min(0.);
        // At walking speeds the lateral acceleration is very small. Bound the
        // estimated curvature to a feasible turn and ignore numerical jitter.
        let curvature = ((cos * a.y - sin * a.x) / car.speed.powi(2).max(0.25))
            .clamp(-1. / length, 1. / length);
        Self {
            pos: car.pose.position,
            sin,
            cos,
            half_length: length / 2.,
            half_width: width / 2.,
            speed: car.speed,
            braking,
            curvature,
        }
    }

    fn turning(&self) -> bool {
        self.curvature.abs() * self.speed > 0.025
    }

    fn clearance(&self, q: Vec3, t: f64) -> f64 {
        let elapsed = t.min(self.speed / self.braking.max(1e-6));
        let travel = (self.speed - 0.5 * self.braking * elapsed) * elapsed;
        let x = q.x - self.pos.x;
        let y = q.y - self.pos.y;
        let along = x * self.cos + y * self.sin;
        let across = y * self.cos - x * self.sin;
        // Integrate along a short circular arc, then express the walker in
        // the new body frame. Limit extrapolation to the approaching stride.
        let (u, v) = if self.turning() {
            let theta = self.curvature * travel;
            let (s, c) = theta.sin_cos();
            (
                along * c + across * s - s / self.curvature,
                across * c - along * s + (1. - c) / self.curvature,
            )
        } else {
            (along - travel, across)
        };
        let dx = (u.abs() - self.half_length).max(0.);
        let dy = (v.abs() - self.half_width).max(0.);
        dx.hypot(dy) - Pedestrian::RADIUS
    }
}

pub(super) fn shifted(path: &WalkingPath, s: f64, shift: f64) -> Result<Pose3, CoreError> {
    let mut pose = path.pose(s, 1.)?;
    let (sin, cos) = pose.yaw.sin_cos();
    pose.position.x -= shift * sin;
    pose.position.y += shift * cos;
    Ok(pose)
}

pub(super) fn curb_step(a: Vec3, goal: Vec3, b: Vec3) -> Option<Vec3> {
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    let d = dx.hypot(dy);
    let tangent = (dx * (goal.y - a.y) - dy * (goal.x - a.x)) / d.max(1e-6);
    let length = (goal.x - a.x).hypot(goal.y - a.y);
    if d <= 0. || length > 2. * Pedestrian::RADIUS || tangent.abs() <= 1e-6 {
        return None;
    }
    let step = tangent.clamp(-0.1, 0.1) / d;
    Some(Vec3::new(a.x - dy * step, a.y + dx * step, a.z))
}

impl World {
    /// Follow a visible chord within the sidewalk, keeping the graph station
    /// for route choice and speed control. A blocked chord uses a shorter goal.
    pub(super) fn steer_sidewalk(
        &self,
        p: &mut Pedestrian,
        near: &Neighborhood,
        from: f64,
        stop: f64,
        entrance: Option<Pose3>,
        travel: f64,
    ) -> Result<(), CoreError> {
        let path = &self.map.sidewalks[p.sidewalk_index];
        let dir = p.direction;
        let station = p.s_along_path;
        let pos = p.pose.position;
        // A lane-section seam is an intermediate waypoint, not a
        // destination. A signal post can occupy the preferred walking
        // band on either side of it. Route through the free part of
        // the join rather than asking the detour planner to reach a post.
        let waypoint = |at: f64| -> Result<Pose3, CoreError> {
            let preferred = path.walk_pose(at, dir)?;
            if at.min(path.length() - at) > 0.65 {
                return Ok(preferred);
            }
            let free = |p: Vec3| {
                !self
                    .map
                    .scenery
                    .walk_blocked(p, p, Pedestrian::RADIUS + 0.07, Pedestrian::HEIGHT)
            };
            if free(preferred.position) {
                return Ok(preferred);
            }
            let mid = path.pose(at, dir)?;
            for fraction in [0.5, 1., 1.5, 2.] {
                let position = blend_point(preferred.position, mid.position, fraction);
                if free(position) {
                    return Ok(Pose3 { position, ..mid });
                }
            }
            Ok(preferred)
        };
        let mut next = waypoint(station)?;
        let distance = (stop - from).abs();
        let area = path
            .surface
            .map(|i| &self.map.network.view.road_surfaces[i]);
        if let Some(area) = area {
            // With obstacles look past their far edge; a short target can
            // fall inside the obstacle and make a passable route look blocked.
            let reach = 2.5;
            let mut look = distance.min(reach);
            let mut goal = waypoint(from + dir * look)?.position;
            if let Some(entry) = entrance.filter(|_| distance <= reach) {
                goal = entry.position
            }
            if distance > reach && (p.walk.bypass.is_some() || self.walk_obstructed(pos, goal)) {
                for extra in [8., 6., 4.] {
                    let ahead = distance.min(extra);
                    let far = match entrance {
                        Some(entry) if ahead == distance => entry.position,
                        _ => waypoint(from + dir * ahead)?.position,
                    };
                    // A nearer obstacle can obscure a second one (e.g. a
                    // cycle light just before a pedestrian signal). Do not
                    // cache a failed route to an intermediate goal inside it.
                    if area.clear_step(pos.xy(), far.xy())
                        && area.ground(far.xy()).is_some()
                        && !self.walk_obstructed(far, far)
                    {
                        goal = far;
                        look = ahead;
                        break;
                    }
                }
            }
            // Cutting the inside of a bend can put the walker ahead of
            // the path station. When the lookahead leaves this surface,
            // resume on the strip ahead rather than walking back to it.
            let clear = area.clear_step(pos.xy(), goal.xy()) && area.ground(goal.xy()).is_some();
            if !clear {
                let ahead = path.station_at(pos.xy());
                if (ahead - station) * dir > 0. && (stop - ahead) * dir >= 0. {
                    p.s_along_path = (ahead + dir * travel).clamp(from.min(stop), from.max(stop));
                    next = waypoint(p.s_along_path)?;
                }
            } else if let Some(target) = self.passing_target(p, area, goal, near) {
                let d = (target.x - pos.x)
                    .hypot(target.y - pos.y)
                    .hypot(target.z - pos.z);
                let step = if target == goal && look < reach {
                    ((station - from).abs() / look.max(1e-9)).min(1.)
                } else {
                    1.
                };
                next.position = blend_point(pos, target, step.min(travel / d.max(1e-9)));
                if target != goal {
                    let projected = path.station_at(next.position.xy());
                    p.s_along_path = projected.clamp(from.min(station), from.max(station));
                }
            } else {
                p.s_along_path = from;
                p.speed = 0.;
                return Ok(());
            }
        } else if let Some(entry) = entrance.filter(|_| distance <= 2.5) {
            let t = ((station - from).abs() / distance.max(1e-9)).min(1.);
            next.position = blend_point(pos, entry.position, t);
        }
        let dx = next.position.x - pos.x;
        let dy = next.position.y - pos.y;
        if dx.hypot(dy) > 1e-7 {
            next.yaw = dy.atan2(dx);
            // Face a sharply different tangent before taking a stride.
            // The caller limits the turn rate even while standing still.
            if area.is_some()
                && normalize_angle(next.yaw - p.pose.yaw).abs() > std::f64::consts::FRAC_PI_3
            {
                p.s_along_path = from;
                p.speed = 0.;
                p.pose.yaw = next.yaw;
                return Ok(());
            }
        }
        p.pose = next;
        Ok(())
    }

    /// Compare velocities in the pedestrian's own path coordinates. Re-evaluate
    /// each tick so that a passing car opens up space without a timeout.
    pub(super) fn crossing_velocity(
        &self,
        p: &Pedestrian,
        crossing: &PedestrianCrossing,
        pace: f64,
        dt: f64,
        near: &Neighborhood,
    ) -> Result<(f64, f64), CoreError> {
        if self.pedestrian_model() != super::super::PedestrianModel::MovaraNative || pace <= 0. {
            return Ok((pace, 0.));
        }
        let path = crossing.path_from(p.sidewalk_index);
        let shift = p.walk.crossing_shift;
        let remaining = path.length() - p.s_along_path;
        let radius = Pedestrian::RADIUS;
        let room = (crossing.half_width - radius - 0.03).max(crossing.offset);
        let min = crossing.offset - room;
        let max = crossing.offset + room;
        let horizon: f64 = 1.2;
        let nearby = near
            .vehicles
            .ordered(
                p.pose.position,
                (pace + near.vehicle_speed) * horizon + near.radius + radius,
            )
            .into_iter()
            .filter_map(|i| {
                let car = near.road_user_at(self, i);
                let pos = car.pose.position;
                let (length, width, height) = car.dimensions(self.config);
                let dx = pos.x - p.pose.position.x;
                let dy = pos.y - p.pose.position.y;
                if dx * dx + dy * dy > ((pace + car.speed) * horizon + length + radius).powi(2)
                    || are_vertically_separated(pos.z, height, p.pose.position.z, p.height())
                {
                    return None;
                }
                Some(PassingBody::new(car, length, width))
            })
            .collect::<Vec<_>>();
        let walkers = near
            .walkers
            .ordered(
                p.pose.position,
                2. * radius + 0.4 + (pace.max(1.4) + near.walk_speed) * horizon,
            )
            .into_iter()
            .filter_map(|i| {
                let other = self.pedestrians.walkers.get(i)?;
                let pos = other.pose.position;
                if other.id == p.id
                    || are_vertically_separated(
                        pos.z,
                        other.height(),
                        p.pose.position.z,
                        p.height(),
                    )
                    || (pos.x - p.pose.position.x).hypot(pos.y - p.pose.position.y)
                        > 2. * radius + 0.4 + (pace.max(1.4) + other.speed) * horizon
                {
                    return None;
                }
                let (sin, cos) = other.pose.yaw.sin_cos();
                Some((other.pose, cos * other.speed, sin * other.speed))
            })
            .collect::<Vec<_>>();
        if walkers.is_empty() && nearby.is_empty() && shift == 0. {
            return Ok((pace, 0.));
        }
        let exit = crossing.sidewalks[usize::from(crossing.sidewalks[0].0 == p.sidewalk_index)].0;
        let landing = self.map.sidewalks[exit]
            .surface
            .map(|i| &self.map.network.view.road_surfaces[i]);
        let mut best = (f64::INFINITY, (0., 0.));
        // Evaluate a full stride even at rest, then execute only the speed
        // reachable this tick. A stationary walker can see past a bumper.
        let stride = pace.max(p.preferred_pace().min(1.4));
        let return_speed = (-shift / 0.55).clamp(-stride * 0.6, stride * 0.6);
        let straight = std::iter::once((stride, return_speed, true))
            .chain([(stride, 0., false)])
            .chain([-0.45, 0.45, -0.8, 0.8, -1., 1.].map(|factor| (stride, stride * factor, false)))
            .chain([(stride * 0.45, 0., false), (0., 0., false)]);
        // A bumper can block every straight stride while there is still
        // room to pass. Evaluate a short sidestep followed by a forward
        // stride, executing only the first part before observing again.
        let bumper = nearby.iter().any(|car| car.speed < 0.15);
        let turning = nearby.iter().any(PassingBody::turning);
        let touching = walkers.iter().any(|(q, _, _)| {
            (q.position.x - p.pose.position.x).hypot(q.position.y - p.pose.position.y)
                < 2. * radius + stride * dt
        });
        let crowded_landing = remaining < stride * horizon && !walkers.is_empty();
        // A bicycle stopped across a zebra crossing is longer than one
        // sidestep. Look far enough to clear a wheel before resuming the
        // forward stride. Do not use this longer detour into moving traffic.
        let wheel = nearby
            .iter()
            .any(|body| body.speed < 0.01 && body.half_width < 0.5 && body.half_length < 1.3);
        let sidesteps = [-0.3, 0.3, -0.6, 0.6, -0.9, 0.9]
            .into_iter()
            .chain(
                [-1.2, 1.2, -1.5, 1.5, -1.8, 1.8]
                    .into_iter()
                    .filter(|_| wheel),
            )
            .filter(|_| bumper || crowded_landing || touching)
            .filter_map(|offset| {
                let delta = (shift + offset).clamp(min, max) - shift;
                let duration = delta.abs() / stride;
                (duration > 0.02 && duration < horizon * if wheel { 0.98 } else { 0.8 })
                    .then_some((stride, stride * delta.signum(), false, duration))
            });
        let candidates = straight.map(|(v, s, r)| (v, s, r, 0.)).chain(sidesteps);
        for (speed, side, returning, sidestep) in candidates {
            // Keep a clear diagonal stride when approaching a busy landing.
            if sidestep > 0. && !bumper && best.0 < 1. {
                break;
            }
            let side = if sidestep > 0. {
                side
            } else {
                side.clamp(
                    (min - shift) / horizon.max(dt),
                    (max - shift) / horizon.max(dt),
                )
            };
            let forward = if sidestep > 0. {
                stride
            } else {
                (speed * speed - side * side).max(0.).sqrt()
            };
            if touching {
                // The stride samples look beyond the first simulation step.
                // Reject a first step that would be rolled back every tick.
                let advance = if sidestep > 0. { 0. } else { forward * dt };
                let first = shifted(
                    path,
                    (p.s_along_path + advance).min(path.length()),
                    shift + side * dt,
                )?;
                if walkers
                    .iter()
                    .any(|&(q, _, _)| super::swept_walk_overlap(p.pose, first, q))
                {
                    continue;
                }
            }
            let mut cost = if sidestep > 0. {
                // For a stationary two-wheeler a short lateral stride
                // alone can unblock both users. Clearance still has to
                // hold for every sample over the full horizon.
                0.25 + sidestep / horizon * if wheel { 0.38 } else { 1.0 }
            } else {
                (stride - forward) / stride + 0.25 * side.abs() / stride
            };
            // Prefer continuing a sidestep over reversing it at running speed.
            // Normalize by stride speed so waiting remains an option.
            cost += (-p.walk.crossing_side_mps * side).max(0.) / stride.powi(2);
            let mut parked_cost = 0_f64;
            // A rear corner can sweep past between two 200 ms samples.
            // Resolve the next footfall more finely beside a turning vehicle.
            let instants = [0.05, 0.10, 0.15]
                .into_iter()
                .filter(|_| turning)
                .chain((1..=6).map(|k| horizon * f64::from(k) / 6.));
            for instant in instants {
                let t = instant.min(sidestep + remaining / forward.max(1e-9));
                let advance = forward * (t - sidestep).max(0.);
                let lateral = if sidestep > 0. {
                    shift + side * t.min(sidestep)
                } else if returning && (side * t).abs() > shift.abs() {
                    0.
                } else {
                    shift + side * t
                };
                if lateral < min - 1e-6 || lateral > max + 1e-6 {
                    cost += 5.;
                    break;
                }
                let q =
                    shifted(path, (p.s_along_path + advance).min(path.length()), lateral)?.position;
                // Do not force all arrivals back through one point when
                // a clear, walkable landing is available to the side.
                let arrived = remaining - advance <= 1e-8;
                if arrived
                    && lateral.abs() > 0.08
                    && !landing.is_some_and(|area| {
                        area.ground(q.xy()).is_some() && area.clear_step(q.xy(), q.xy())
                    })
                {
                    cost += 5.;
                    break;
                }
                cost += 0.05 * lateral.abs();
                for car in &nearby {
                    let gap = car.clearance(q, t);
                    cost += if gap < 0. {
                        30. / t
                    } else if car.speed < 0.01 && walkers.is_empty() && p.speed < 0.1 {
                        // A clear path alongside one stationary bumper is one
                        // close pass, regardless of the number of samples.
                        parked_cost = parked_cost.max((0.32 - gap).max(0.) * 1.2);
                        0.
                    } else {
                        (0.32 - gap).max(0.) * 1.2
                    };
                }
                for &(pose, vx, vy) in &walkers {
                    let pos = pose.position;
                    let gap = (q.x - pos.x - vx * t).hypot(q.y - pos.y - vy * t) - 2. * radius;
                    cost += if gap < 0. {
                        10. / t
                    } else {
                        (0.2 - gap).max(0.) * 1.6
                    };
                }
                if arrived || cost >= best.0 {
                    break;
                }
            }
            cost += parked_cost;
            if cost < best.0 {
                let scale = (pace / speed.max(1e-9)).min(1.);
                let velocity = if sidestep > 0. {
                    (0., side * scale * (sidestep / dt).min(1.))
                } else {
                    (forward * scale, side * scale)
                };
                best = (cost, velocity);
            }
            if cost == 0. {
                break;
            }
        }
        // A sharp reversal can be the only safe choice. Start the new
        // stride from rest without redirecting the walker into a blocked gap.
        let (forward, side) = best.1;
        let lateral = p.walk.crossing_side_mps;
        let along = (p.speed.powi(2) - lateral.powi(2)).max(0.).sqrt();
        let speed = forward.hypot(side);
        if along * forward + lateral * side < -0.5 * p.speed * speed {
            let scale = (Pedestrian::GAIT_ACCEL * dt / speed).min(1.);
            return Ok((forward * scale, side * scale));
        }
        Ok(best.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rear_corner_swings_over_crossing_before_clearing() {
        // A walker 1.45 m from the centre line starts behind a car turning left.
        let mut car = PassingBody {
            pos: Vec3::ZERO,
            sin: 0.,
            cos: 1.,
            half_length: 2.47,
            half_width: 0.92,
            speed: 3.,
            braking: 0.,
            curvature: 0.,
        };
        let foot = Vec3::new(-1.86, -1.45, 0.);
        assert!(car.clearance(foot, 0.2) > 0.15);
        car.curvature = 0.18;
        assert!(car.clearance(foot, 0.2) < 0.);
        assert!(car.clearance(foot, 0.5) > 0.3);
        car.curvature *= -1.;
        assert!(car.clearance(foot, 0.2) > 0.15);
    }
}
