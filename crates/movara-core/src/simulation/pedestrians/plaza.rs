//! A plaza guide has no kerbs. People can go around one another in the
//! available strip, including where two guides cross, overlap or diverge.
use super::*;
use crate::Vec2;

const HORIZON_S: f64 = 1.4;
const WALK_GAP_M: f64 = 0.14;

#[derive(Clone, Copy)]
struct Encounter {
    delta: Vec2,
    velocity: Vec2,
    clearance: f64,
}

impl Encounter {
    // Predicted closest approach along two candidate strides. A neighbour
    // already inside the comfort radius may still move out of it.
    fn cost(self, motion: Vec2) -> f64 {
        let v = Vec2::new(motion.x - self.velocity.x, motion.y - self.velocity.y);
        let closing = self.delta.dot(v);
        if closing <= 0. {
            return 0.;
        }
        let time = (closing / v.length_squared().max(1e-8)).min(HORIZON_S);
        let miss = Vec2::new(self.delta.x - v.x * time, self.delta.y - v.y * time);
        let range = self.clearance + WALK_GAP_M;
        if miss.length_squared() >= range * range {
            return 0.;
        }
        let depth = ((range - miss.length()) / WALK_GAP_M).min(2.);
        depth * depth * (2. - time / HORIZON_S)
    }
}

fn stride(heading: f64, speed: f64) -> Vec2 {
    let (sin, cos) = heading.sin_cos();
    Vec2::new(speed * cos, speed * sin)
}

/// Two stopped neighbours may each prefer waiting to a large deviation
/// from their route. Look for a single step which increases their
/// separation without leaving the guide. Keep this target long enough
/// to complete the step, then rejoin the normal flow.
fn make_room(p: &Pedestrian, path: &WalkingPath, desired: f64, near: &[Encounter]) -> Option<Vec2> {
    let pos = p.pose.position;
    let mut best = f64::NEG_INFINITY;
    let mut choice = None;
    for i in -12..12 {
        let angle = f64::from(i) * std::f64::consts::PI / 12.;
        let step = stride(desired + angle, 0.68);
        let point = Vec2::new(pos.x + step.x, pos.y + step.y);
        let center = path.pose(path.station_at(point), 1.).ok()?.position;
        if (point.x - center.x).hypot(point.y - center.y) > path.half_width {
            continue;
        }
        let mut room = 1.;
        for e in near {
            let t = (e.delta.dot(step) / step.length_squared()).clamp(0., 1.);
            let miss = (e.delta.x - t * step.x).hypot(e.delta.y - t * step.y);
            if miss < e.clearance {
                room = -1.;
                break;
            }
            let gap = (e.delta.x - step.x).hypot(e.delta.y - step.y) - e.clearance;
            room = f64::min(room, gap);
        }
        let score = room + 0.21 * angle.cos() - 0.04 * angle.sin();
        if room > 0.1 && score > best {
            choice = Some(point);
            best = score;
        }
    }
    choice
}

impl World {
    pub(super) fn advance_plaza(
        &self,
        p: &mut Pedestrian,
        stop: f64,
        dt: f64,
        near: &Neighborhood,
    ) -> Result<bool, CoreError> {
        let path = &self.map.sidewalks[p.sidewalk_index];
        // A narrow refuge has a physical kerb on both sides. Queue in
        // single file and include the body radius in its lateral limit.
        let single_file = path.half_width < 2. * Pedestrian::RADIUS;
        let limit = if single_file {
            (path.half_width - Pedestrian::RADIUS).max(0.)
        } else {
            path.half_width
        };
        let pos = p.pose.position;
        let from = p.s_along_path;
        let pace = p.preferred_pace();
        // An unassigned walker turns around at the end of a promenade.
        // Do not make opposing streams touch the same mathematical point.
        let turning = p.walk.journey.is_none();
        let runway = (stop - from).abs() - 2. * Pedestrian::RADIUS;
        if turning && runway < 1e-5 {
            return Ok(true);
        }
        let mut at =
            (from + p.direction * (pace * 1.1).clamp(1., 2.)).clamp(from.min(stop), from.max(stop));
        if single_file {
            // Turn at the bend on a narrow landing. A chord across it
            // can aim straight into the kerb or a passenger queue.
            if p.direction > 0. {
                let i = path.stations.partition_point(|s| *s <= from + 0.04);
                if let Some(&next) = path.stations.get(i) {
                    at = at.min(next);
                }
            } else {
                let i = path.stations.partition_point(|s| *s < from - 0.04);
                if i > 0 {
                    at = at.max(path.stations[i - 1]);
                }
            }
        }
        let goal = path.walk_pose(at, p.direction)?;
        let dx = goal.position.x - pos.x;
        let dy = goal.position.y - pos.y;
        let remaining = dx.hypot(dy);
        if remaining < 1e-7 && at == stop {
            p.s_along_path = stop;
            return Ok(true);
        }
        let desired = dy.atan2(dx);
        let mut speed = pace;
        if turning {
            speed = speed.min((2. * 1.8 * runway).sqrt());
        } else if at == stop {
            speed = speed.min((2. * 1.8 * remaining).sqrt());
        }
        let mut heading = desired;
        let mut encounters = Vec::new();
        // A common gate is a queue, not a collision course extending
        // past the end of the guide. The person nearest the target
        // finishes the last stride while followers leave a body length.
        let gate = p
            .walk
            .journey
            .as_ref()
            .is_some_and(|j| j.current().exit == crate::simulation::WalkExit::Destination)
            && (stop - from).abs() < 3.5;
        let end = if gate {
            Some(path.walk_pose(stop, p.direction)?.position)
        } else {
            None
        };
        for i in near.walkers.within(pos, 4.) {
            let q = &near.people[i];
            let other = q.pose.position;
            if p.id == q.id || are_vertically_separated(pos.z, p.height(), other.z, q.height()) {
                continue;
            }
            let delta = Vec2::new(other.x - pos.x, other.y - pos.y);
            if let Some(end) = end
                && q.sidewalk_index == p.sidewalk_index
                && q.direction == p.direction
                && q.walk.journey.as_ref().is_some_and(|j| {
                    let leg = j.current();
                    leg.exit == crate::simulation::WalkExit::Destination
                        && (leg.to_s - stop).abs() < 0.1
                })
            {
                let own = (end.x - pos.x).hypot(end.y - pos.y);
                let ahead = (end.x - other.x).hypot(end.y - other.y);
                if (ahead, q.id) < (own, p.id) {
                    let gap = (own - ahead - 2. * Pedestrian::RADIUS - WALK_GAP_M).max(0.);
                    speed = speed.min((2. * 1.8 * gap).sqrt()).min(gap / dt);
                    continue;
                }
                // On a curved approach two arrivals at nearly the same
                // radius can stand shoulder to shoulder. Yielding in
                // radial order alone then points the leader through a
                // waiting neighbour. Retain that neighbour for the
                // sidestep solver while their shoulders are close.
                if delta.length_squared() > (2. * Pedestrian::RADIUS + WALK_GAP_M).powi(2) {
                    continue;
                }
            }
            let clearance = if q.cyclist {
                rider_pivot_radius()
            } else {
                Pedestrian::RADIUS * 2.
            };
            encounters.push(Encounter {
                delta,
                velocity: q
                    .walk
                    .motion
                    .map_or_else(|| stride(q.pose.yaw, q.speed), |m| m.velocity.xy()),
                clearance,
            });
        }
        let forward = stride(heading, speed);
        // At the closed end of a promenade the first person needs space
        // to turn around. The next walker can turn short of the queue;
        // assigned journeys must still reach the specified destination.
        if turning
            && runway < 1.9
            && encounters.iter().any(|e| {
                e.delta.length_squared() < 1.5 * 1.5
                    && e.delta.dot(forward) > 0.
                    && e.velocity.length_squared() < 0.25
            })
        {
            return Ok(true);
        }
        if !single_file
            && p.walk.blocked_s > 1.2 + 0.08 * (p.id % 11) as f64
            && encounters
                .iter()
                .any(|e| e.delta.length() < e.clearance + 0.5)
        {
            p.walk.sidestep = make_room(p, path, desired, &encounters);
            p.walk.blocked_s = 0.;
        }
        if let Some(point) = p.walk.sidestep
            && (point.x - pos.x).hypot(point.y - pos.y) > 0.12
            && !self.walk_obstructed(pos, Vec3::new(point.x, point.y, pos.z))
        {
            heading = (point.y - pos.y).atan2(point.x - pos.x);
            speed = speed.min(0.8);
        } else if encounters.iter().any(|e| e.cost(forward) > 0.)
            || self.walk_obstructed(pos, goal.position)
        {
            p.walk.sidestep = None;
            let mut best = f64::INFINITY;
            let center = path.pose(from, p.direction)?;
            let (sin, cos) = center.yaw.sin_cos();
            let offset = (pos.y - center.position.y) * cos - (pos.x - center.position.x) * sin;
            let base_speed = speed;
            // Prefer to keep moving, pass on the right when the options
            // are equivalent, and avoid repeatedly swapping sides.
            let tangent = normalize_angle(center.yaw - desired);
            for angle in [
                0., tangent, -0.2, 0.2, -0.42, 0.42, -0.69, 0.69, -1., 1., -1.35, 1.35, -1.7, 1.7,
            ] {
                let course = desired + angle;
                let steer = normalize_angle(course - p.pose.yaw);
                let turn = 0.63 * angle * angle
                    + 0.26 * steer * steer
                    + if angle > 0. { 0.035 } else { 0. };
                if turn >= best {
                    continue;
                }
                for scale in [1., 0.68, 0.34, 0.] {
                    let velocity = stride(course, base_speed * scale);
                    let lateral = velocity.y * cos - velocity.x * sin;
                    if (offset + lateral * dt).abs() > limit + 1e-8 && offset * lateral > 0. {
                        continue;
                    }
                    // A sidestep to pass a neighbour can take us off the
                    // surveyed strip and next to a column. Check the new
                    // heading before committing to it, while still able
                    // to go around the near side.
                    let horizon = (remaining / base_speed.max(0.1)).min(0.7);
                    let ahead = Vec3::new(
                        pos.x + velocity.x * horizon,
                        pos.y + velocity.y * horizon,
                        pos.z,
                    );
                    if scale > 0. && self.walk_obstructed(pos, ahead) {
                        continue;
                    }
                    let outside = ((offset + 0.65 * lateral).abs() - limit).max(0.);
                    let cost = turn
                        + 2.25 * (1. - scale).powi(2)
                        + 4. * outside * outside
                        + encounters.iter().map(|e| e.cost(velocity)).sum::<f64>();
                    if cost < best {
                        best = cost;
                        speed = base_speed * scale;
                        heading = course;
                    }
                }
            }
        } else {
            p.walk.sidestep = None;
        }
        let yaw = turn_toward(p.pose.yaw, heading, dt);
        let foot = if single_file || remaining < 0.4 || p.speed < 0.15 {
            heading
        } else {
            yaw
        };
        if normalize_angle(heading - yaw).abs() > std::f64::consts::FRAC_PI_3 {
            speed = 0.;
        }
        let accel = if pace > 1.45 { 3.5 } else { 1.7 };
        let next = p.speed + (speed - p.speed).clamp(-2.6 * dt, accel * dt);
        let distance = (next * dt).min(remaining);
        let step = stride(foot, distance);
        let mut x = pos.x + step.x;
        let mut y = pos.y + step.y;
        p.pose.yaw = yaw;
        p.speed = distance / dt;
        if at == stop
            && distance >= remaining
            && (x - goal.position.x).hypot(y - goal.position.y) < 1e-5
        {
            p.pose.position = goal.position;
            p.s_along_path = stop;
            return Ok(true);
        }
        let mut s = path.station_at(Vec2::new(x, y));
        let center = path.pose(s, p.direction)?.position;
        let width = (x - center.x).hypot(y - center.y);
        if width > limit {
            // On an inside corner even a chord between two points on
            // the path can briefly leave the strip. Keep the tangential
            // component instead of rejecting every subsequent stride.
            let scale = limit / width;
            x = center.x + (x - center.x) * scale;
            y = center.y + (y - center.y) * scale;
            let d = (x - pos.x).hypot(y - pos.y);
            if d > distance + 1e-8 {
                // An avoidance step at the end of a crossing may
                // already be outside the nominal walking band. Recover
                // at walking speed without jumping to the nearest point.
                x = pos.x + (x - pos.x) * distance / d;
                y = pos.y + (y - pos.y) * distance / d;
                s = path.station_at(Vec2::new(x, y));
            }
            p.speed = d.min(distance) / dt;
            p.walk.sidestep = None;
        }
        p.pose.position = Vec3::new(x, y, center.z);
        p.s_along_path = s.clamp(from.min(stop), from.max(stop));
        Ok(false)
    }
}
