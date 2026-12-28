use super::*;

/// Along a vehicle's heading, how far before the pedestrian's directed
/// track should the bumper stop? Account for the *near edge of the paint*,
/// including the offset between opposite streams and the leading corner
/// of a skew vehicle. Keep room for the stop bar in front of the zebra.
/// For an almost parallel approach, let the curved sweep determine entry.
fn zebra_setback(crossing: &PedestrianCrossing, across: f64, half_width: f64) -> f64 {
    let oblique = (1. - across * across).max(0.).sqrt();
    let paint = crossing.half_width + crossing.offset * across.signum();
    let edge = (paint + oblique * half_width) / across.abs().max(0.5);
    CROSS_LANE_MARGIN_M + edge.max(Pedestrian::RADIUS)
}

/// Along the remaining crossing segment, first contact with the front
/// of this vehicle. Both corners matter: a long van can sweep across a
/// pedestrian before the centre line reaches the stripes.
fn bumper_entry(pose: Pose3, a: Vec3, b: Vec3, length: f64, width: f64) -> Option<f64> {
    let (s, c) = pose.yaw.sin_cos();
    let dx = a.x - pose.position.x;
    let dy = a.y - pose.position.y;
    let u = b.x - a.x;
    let v = b.y - a.y;
    let mut enter = 0_f64;
    let mut leave = 1_f64;
    // Half a metre of overlap with the previous sample covers the
    // longitudinal distance between adjacent bumper positions.
    for (origin, step, radius) in [
        (
            dx * c + dy * s - length * 0.5,
            u * c + v * s,
            Pedestrian::RADIUS + 0.25,
        ),
        (
            dy * c - dx * s,
            v * c - u * s,
            width * 0.5 + Pedestrian::RADIUS + 0.12,
        ),
    ] {
        if step.abs() < 1e-9 {
            if origin.abs() > radius {
                return None;
            }
            continue;
        }
        let lo = (-radius - origin) / step;
        let hi = (radius - origin) / step;
        enter = enter.max(lo.min(hi));
        leave = leave.min(lo.max(hi));
        if enter > leave {
            return None;
        }
    }
    Some(enter * u.hypot(v))
}

// Interpolate the first front corner entering the strip. Using the
// raw sample station would move the braking aim by half a metre on
// consecutive ticks even for a stationary pedestrian.
fn entry_distance(
    path: &[(f64, Pose3)],
    index: usize,
    a: Vec3,
    b: Vec3,
    length: f64,
    width: f64,
) -> f64 {
    if index == 0 {
        return 0.;
    }
    let (start, first) = path[index - 1];
    let (end, last) = path[index];
    let angle = normalize_angle(last.yaw - first.yaw);
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..6 {
        let u = (lo + hi) * 0.5;
        let pose = Pose3 {
            position: blend_point(first.position, last.position, u),
            yaw: first.yaw + u * angle,
            ..first
        };
        if bumper_entry(pose, a, b, length, width).is_some() {
            hi = u;
        } else {
            lo = u;
        }
    }
    start + (end - start) * hi
}

impl World {
    /// Compare occupancy intervals at the actual intersection of the two
    /// paths. A slowing vehicle must be able to stop before the crossing.
    pub(super) fn accepts_gap(
        &self,
        p: &Pedestrian,
        crossing: &PedestrianCrossing,
        near: &Neighborhood,
    ) -> bool {
        if self.pedestrian_model() != crate::simulation::PedestrianModel::MovaraNative {
            return true;
        }
        let path = crossing.path_from(p.sidewalk_index);
        for i in near.vehicles.within(
            path.points[0],
            path.length() + 80. + near.radius + Pedestrian::RADIUS,
        ) {
            let car = near.road_user_at(self, i);
            if car.speed < 0.15 {
                continue;
            }
            let (length, width, height) = car.dimensions(self.config);
            let (sin, cos) = car.pose.yaw.sin_cos();
            let braking = -(cos * car.realized_acceleration.x + sin * car.realized_acceleration.y);
            for (k, pair) in path.points.windows(2).enumerate() {
                let (a, b) = (pair[0], pair[1]);
                let side =
                    |q: Vec3| (q.y - car.pose.position.y) * cos - (q.x - car.pose.position.x) * sin;
                let (u, v) = (side(a), side(b));
                if u * v > 0.0 || (u - v).abs() < 1e-6 {
                    continue;
                }
                let t = u / (u - v);
                let point = blend_point(a, b, t);
                if are_vertically_separated(
                    point.z,
                    Pedestrian::HEIGHT,
                    car.pose.position.z,
                    height,
                ) {
                    continue;
                }
                let distance =
                    (point.x - car.pose.position.x) * cos + (point.y - car.pose.position.y) * sin;
                let front = distance - length * 0.5 - Pedestrian::RADIUS;
                if distance < -0.5 * length || front > 80.0 {
                    continue;
                }
                if braking > 0.8 && car.speed * car.speed / (2.0 * braking) + 1.0 < front {
                    continue;
                }
                let walk = path.stations[k] + t * (path.stations[k + 1] - path.stations[k]);
                let radius = width * 0.5 + Pedestrian::RADIUS;
                // The first two lanes can be reached while a driver is
                // reacting to the kerb departure. Do not enter between the
                // moment a car crosses its last comfortable braking point
                // and the moment its nose overlaps the walking line. Even
                // when a slow walker could pass behind the car, stepping
                // out in this interval invites a panic stop on the zebra.
                // Cars already yielding were handled above. On wide roads
                // retain the time-gap test for the more distant lanes.
                if walk - radius < 5.5 && car.speed > 1. {
                    let across = (u - v).abs() / (a.x - b.x).hypot(a.y - b.y);
                    let edge = (crossing.half_width + crossing.offset) / across.max(0.5);
                    let stopping = car.speed * (0.3 + car.speed / 7.);
                    if distance - length * 0.5 < edge + CROSS_LANE_MARGIN_M + stopping {
                        return false;
                    }
                }
                let enter = ((walk - radius) / p.preferred_pace()).max(0.0);
                let leave = (walk + radius) / p.preferred_pace() + 0.5;
                if front / car.speed < leave + 0.8
                    && (distance + length * 0.5) / car.speed + 0.6 > enter
                {
                    return false;
                }
            }
        }
        true
    }

    pub(super) fn crossing_threat(&self, pedestrian: &Pedestrian) -> bool {
        self.road_users().any(|vehicle| {
            let (_, width, height) = vehicle.dimensions(self.config);
            if vehicle.speed < 1.0
                || are_vertically_separated(
                    pedestrian.pose.position.z,
                    Pedestrian::HEIGHT,
                    vehicle.pose.position.z,
                    height,
                )
            {
                return false;
            }
            let (sin, cos) = vehicle.pose.yaw.sin_cos();
            let dx = pedestrian.pose.position.x - vehicle.pose.position.x;
            let dy = pedestrian.pose.position.y - vehicle.pose.position.y;
            let (walk_sin, walk_cos) = pedestrian.pose.yaw.sin_cos();
            let vx = vehicle.speed * cos - pedestrian.speed * walk_cos;
            let vy = vehicle.speed * sin - pedestrian.speed * walk_sin;
            let closing = dx * vx + dy * vy;
            let time = closing / (vx * vx + vy * vy).max(0.01);
            (0.0..=2.3).contains(&time)
                && dx.hypot(dy) <= 13.0
                && (dx - time * vx).hypot(dy - time * vy) <= width / 2.0 + 1.8
        })
    }

    pub(super) fn crosswalk_clear(&self, crosswalk_id: u32, near: &Neighborhood) -> bool {
        let crossing = self.map.pedestrian_crossings[crosswalk_id as usize]
            .as_ref()
            .expect("pedestrian crosses only connected routes");
        !near
            .vehicles
            .within(
                crossing.path.points[0],
                crossing.path.length() + 2. * Pedestrian::RADIUS + crossing.offset + near.radius,
            )
            .any(|i| {
                crossing.occupied_by(crate::simulation::lateral::Body::observed(
                    near.road_user_at(self, i),
                    self.config,
                ))
            })
    }

    /// A clear gap between vehicles is not enough to start a lateral
    /// movement. A pedestrian at the flank can resume crossing as soon as
    /// the front passes, while the rear corner still sweeps towards them.
    pub(in crate::simulation) fn pedestrian_blocks_change(
        &self,
        car: &Vehicle,
        change: crate::simulation::LaneChange,
        frame: &crate::simulation::native::Frame,
        accel: f64,
    ) -> Result<bool, CoreError> {
        let mut active = std::collections::BTreeSet::new();
        for p in &frame.pedestrians {
            match p.behavior {
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => {
                    active.insert(crosswalk_id);
                }
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id }
                    if frame.crossing_permitted.contains(&crosswalk_id) =>
                {
                    active.insert(crosswalk_id);
                }
                _ => {}
            }
        }
        if active.is_empty() {
            return Ok(false);
        }
        let mut body = crate::simulation::lateral::Body::observed(car, self.config);
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let horizon = change.signal_lead_s + change.duration_s;
        let travel = (car.speed * horizon + 0.5 * accel * horizon * horizon)
            .min(lane.length - car.s_along_lane)
            .max(0.);
        // Cover both limits of the swept strip even if the driver brakes
        // or accelerates during signalling. Include the current rear bumper.
        let samples = travel.ceil().max(1.) as usize;
        for id in active {
            let Some(crossing) = &self.map.pedestrian_crossings[id as usize] else {
                continue;
            };
            for i in 0..=samples {
                let station = car.s_along_lane + travel * i as f64 / samples as f64;
                for (index, s) in [
                    (lane.index, station),
                    (
                        change.target_lane,
                        change.target_station(&self.map.network, station),
                    ),
                ] {
                    body.pose = self.map.network.sample_lane_pose(
                        index,
                        s.min(self.map.network.driving_lanes[index].length),
                    )?;
                    if crossing.occupied_by(body) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    // A walker alongside a stopped vehicle can be blocked by the whole
    // length of the body, including on the last part of a lane change.
    // At a crawl the blend is a function of distance alone. Follow the
    // actual path across the lane boundary until the rear has cleared.
    fn clear_past_flank(&self, car: &Vehicle, p: &Pedestrian, distance: f64) -> bool {
        let network = &self.map.network;
        let start = car.s_along_lane;
        let (length, width, _) = car.dimensions(self.config);
        let mut lane = &network.driving_lanes[car.lane_index];
        let mut end = start;
        let change = car.lane_change;
        if let Some(c) = change {
            if c.signal_lead_s > 0. || c.progress < 0.5 || c.sweep() / c.duration_s < 1.5 {
                return false;
            }
            end += c.sweep() * (1. - c.progress);
            if end > lane.length {
                return false;
            }
            lane = &network.driving_lanes[c.target_lane];
        }
        let successor = car
            .motor_trip()
            .and_then(|trip| {
                trip.remaining()
                    .windows(2)
                    .find(|w| w[0] == lane.index)
                    .map(|w| w[1])
                    .filter(|i| lane.successors.contains(i))
            })
            .or_else(|| {
                car.planned_successor
                    .filter(|i| lane.successors.contains(i))
            })
            .or(match lane.successors.as_slice() {
                [n] => Some(*n),
                _ => None,
            });
        let pose_at = |travel: f64| {
            let mut s = start + travel;
            if let Some(c) = change {
                if s < end {
                    return super::super::LaneChange {
                        progress: c.progress + travel / c.sweep(),
                        ..c
                    }
                    .pose(network, s, 0., true)
                    .ok();
                }
                s = c.target_station(network, end) + (s - end);
            }
            let (index, station) = if s <= lane.length {
                (lane.index, s)
            } else {
                (successor?, s - lane.length)
            };
            if station > network.driving_lanes[index].length {
                return None;
            }
            let mut pose = network.sample_lane_pose(index, station).ok()?;
            if let Some(path) = car.lateral
                && path.active(index, station)
            {
                path.apply(&mut pose, station);
            }
            Some(pose)
        };
        let samples = (distance / 0.1).ceil().max(1.) as usize;
        let body = Footprint::Rectangle { length, width };
        let mut person = p.footprint();
        // Allow for the space between samples and the driver's tracking
        // error. At a flank we may already be closer and need to separate.
        if matches!(
            p.behavior,
            PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                | PedestrianBehaviorState::SidewalkWalk { .. }
        ) && let Footprint::Circle { radius } = &mut person
        {
            *radius += 0.12;
        }
        let mut previous = car.pose;
        let wheelbase = car.wheelbase(length);
        (0..=samples).all(|i| {
            let Some(mut pose) = pose_at(distance * i as f64 / samples as f64) else {
                return false;
            };
            pose.yaw = super::super::steering::rolling_yaw(previous, pose, wheelbase);
            previous = pose;
            !footprints_overlap(body, pose, person, p.pose)
        })
    }

    pub(in crate::simulation) fn pedestrian_yield_distance_within<'a>(
        &self,
        vehicle: &Vehicle,
        pedestrians: impl IntoIterator<Item = &'a Pedestrian>,
        range_m: f64,
        view: Option<&crate::simulation::native::Frame>,
    ) -> (f64, Option<u64>, bool) {
        let position = vehicle.pose.position;
        let (sin, cos) = vehicle.pose.yaw.sin_cos();
        let (length, width, height) = vehicle.dimensions(self.config);
        let half_length = length * 0.5;
        let half_width = width * 0.5;
        let mut nearest = (f64::INFINITY, None);
        let mut crawl = false;
        let mut consider = |d: f64, id: u64| {
            if d < nearest.0 {
                nearest = (d, Some(id));
            }
        };
        let native = view.is_some();
        let mut preview = None;
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        for pedestrian in pedestrians {
            if are_vertically_separated(
                position.z,
                height,
                pedestrian.pose.position.z,
                pedestrian.height(),
            ) {
                continue;
            }
            let dx = pedestrian.pose.position.x - position.x;
            let dy = pedestrian.pose.position.y - position.y;
            let forward = dx * cos + dy * sin;
            let lateral = dy * cos - dx * sin;
            // Once the car's nose occupies the zebra, the walker must wait
            // for its tail to clear. On a bend the *tangent* may point into
            // the waiting area, even when the body will turn clear of it.
            // Only creep when the entire swept body can pass the waiting
            // person. Someone already on the stripes still has priority.
            if native
                && vehicle.speed < 1.6
                && pedestrian.speed < 0.05
                && let PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } =
                    pedestrian.behavior
                && self.map.pedestrian_crossings[crosswalk_id as usize]
                    .as_ref()
                    .is_some_and(|crossing| {
                        crossing.occupied_by(crate::simulation::lateral::Body::observed(
                            vehicle,
                            self.config,
                        ))
                    })
                && self.clear_past_flank(
                    vehicle,
                    pedestrian,
                    (forward + half_length + Pedestrian::RADIUS + 0.5).max(0.),
                )
            {
                crawl = true;
                continue;
            }
            // If a pedestrian has stopped against the side of a vehicle already on
            // the crosswalk, keeping that vehicle stopped also blocks every step
            // of the pedestrian. Only release low-speed clearance past
            // the flank. A person in front, or a bend sweeping into them, still
            // commands braking.
            if native
                && pedestrian.speed < 0.05
                && matches!(
                    pedestrian.behavior,
                    PedestrianBehaviorState::Crossing { .. }
                )
                && forward.abs() < half_length
                && lateral.abs() >= half_width + Pedestrian::RADIUS - 1e-6
                && vehicle.speed < 1.6
                && self.clear_past_flank(
                    vehicle,
                    pedestrian,
                    forward + half_length + Pedestrian::RADIUS,
                )
            {
                crawl = true;
                continue;
            }
            let buffer = half_length + Pedestrian::RADIUS + CROSS_LANE_MARGIN_M;
            if (0.0..range_m).contains(&forward) && lateral.abs() <= half_width + 0.6 {
                // At the end of a bus's shift to the curb its tangent
                // can still point onto the platform. Only creep if the
                // observed pedestrian is stationary on the footway and
                // the entire rolling body can clear them with room.
                if native
                    && vehicle.lane_change.is_some()
                    && vehicle.speed < 1.6
                    && pedestrian.speed < 0.05
                    && pedestrian.sudden_cross.is_none()
                    && matches!(
                        pedestrian.behavior,
                        PedestrianBehaviorState::SidewalkWalk { .. }
                    )
                    && self.clear_past_flank(vehicle, pedestrian, forward + buffer)
                {
                    crawl = true;
                    continue;
                }
                consider((forward - buffer).max(0.0), pedestrian.id);
            }
            if let Some(route) = pedestrian.sudden_cross {
                let across =
                    (route.end.y - route.start.y) * cos - (route.end.x - route.start.x) * sin;
                if across.abs() > 0.35 * route.length {
                    let fraction = -lateral / across;
                    let station = forward
                        + fraction
                            * ((route.end.x - route.start.x) * cos
                                + (route.end.y - route.start.y) * sin);
                    let lookahead = if range_m == CROSS_LANE_RANGE_M {
                        range_m.max((vehicle.speed.powi(2) / 6.0 + buffer).min(48.0))
                    } else {
                        range_m
                    };
                    // Native projects the sampled walking direction, without
                    // using the scripted landing point as a future observation.
                    let approaches = if native {
                        fraction >= 0.0 && -lateral / across.signum() <= lookahead
                    } else {
                        (0.0..=1.0 - route.progress / route.length).contains(&fraction)
                    };
                    if approaches && (0.0..lookahead).contains(&station) {
                        consider((station - buffer - 0.6).max(0.0), pedestrian.id);
                    }
                }
                continue;
            }
            let (crosswalk_id, waiting) = match pedestrian.behavior {
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => (crosswalk_id, false),
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } if native => {
                    (crosswalk_id, true)
                }
                _ => continue,
            };
            let crossing = self.map.pedestrian_crossings[crosswalk_id as usize]
                .as_ref()
                .expect("pedestrian crosses only connected routes");
            let path = crossing.path_from(pedestrian.sidewalk_index);
            if waiting && view.is_none_or(|v| !v.crossing_permitted.contains(&crosswalk_id)) {
                continue;
            }
            let progress = if waiting {
                0.0
            } else {
                pedestrian.s_along_path
            };
            let range_m = if native && range_m == CROSS_LANE_RANGE_M {
                range_m.max((vehicle.speed * 1.2 + vehicle.speed.powi(2) / 5.6 + buffer).min(65.0))
            } else {
                range_m
            };
            if native && dx.hypot(dy) > range_m + buffer + 12. {
                continue;
            }
            // A straight ray from the driver's present heading often
            // misses the entire exit crossing until the final half second
            // of a right turn. Compute this arc once, only for an observed
            // crossing close enough to matter.
            let sweep = if native
                && vehicle.lane_change.is_none()
                && (lane.is_junction_lane
                    || lane.length - vehicle.s_along_lane < range_m
                    || vehicle.steering_angle.abs() > 0.04)
            {
                Some(preview.get_or_insert_with(|| self.driving_preview(vehicle, range_m, 0.5)))
            } else {
                None
            };
            for (index, pair) in path.points.windows(2).enumerate() {
                if path.stations[index + 1] <= progress {
                    continue;
                }
                let a = if path.stations[index] <= progress {
                    pedestrian.pose.position
                } else {
                    pair[0]
                };
                let b = pair[1];
                let walk_length = (b.x - a.x).hypot(b.y - a.y);
                if walk_length == 0.0 {
                    continue;
                }
                let (walk_cos, walk_sin) = ((b.x - a.x) / walk_length, (b.y - a.y) / walk_length);
                if let Some(poses) = sweep.as_deref() {
                    for (i, &(distance, pose)) in poses.iter().enumerate() {
                        let Some(walk) = bumper_entry(pose, a, b, length, width) else {
                            continue;
                        };
                        let ahead = (path.stations[index] - progress).max(0.) + walk;
                        if ahead > 9. {
                            continue;
                        }
                        let enter = ahead / pedestrian.speed.max(if waiting { 1.5 } else { 0.25 });
                        let clear =
                            (distance + length + CROSS_LANE_MARGIN_M) / vehicle.speed.max(1.);
                        let (s, c) = pose.yaw.sin_cos();
                        let across = c * walk_sin - s * walk_cos;
                        // entry_distance already accounts for the leading corner,
                        // the walker's radius and the bumper sampling overlap.
                        let setback =
                            zebra_setback(crossing, across, 0.) - Pedestrian::RADIUS - 0.25;
                        let stop = (entry_distance(poses, i, a, b, length, width)
                            - setback.max(CROSS_LANE_MARGIN_M))
                        .max(0.);
                        if (ahead <= 5.5 || enter <= clear + 2.2)
                            && (!waiting || stop >= vehicle.speed.powi(2) / 7.)
                        {
                            consider(stop, pedestrian.id);
                            break;
                        }
                    }
                }
                let across = cos * walk_sin - sin * walk_cos;
                if across.abs() <= 0.35 {
                    continue;
                }
                let (dx, dy) = (a.x - position.x, a.y - position.y);
                let lateral = dy * cos - dx * sin;
                let walk_station = -lateral / across;
                let station =
                    dx * cos + dy * sin + walk_station * (cos * walk_cos + sin * walk_sin);
                // Passing the centreline is not the same as clearing the
                // far front corner. Releasing the paint setback mid-crossing
                // makes a driver accelerate and immediately brake again.
                let still_in_front = native
                    && !waiting
                    && path.stations[index] <= progress
                    && lateral.abs() <= half_width + 0.6
                    && walk_station < 0.;
                if (0.0..range_m).contains(&station)
                    && (still_in_front || (0.0..=walk_length).contains(&walk_station))
                {
                    // Accumulate earlier legs on curved crossings. A walker at the far curb
                    // should not reserve every lane of a wide boulevard at once.
                    let ahead = (path.stations[index] - progress).max(0.) + walk_station.max(0.);
                    let to_lane =
                        (ahead - (half_width + Pedestrian::RADIUS + 0.8) / across.abs()).max(0.);
                    let enter = to_lane / pedestrian.speed.max(if waiting { 1.5 } else { 0.25 });
                    let clear = (station + buffer) / vehicle.speed.max(1.);
                    if to_lane > 5.5 && (to_lane > 9. || enter > clear + 2.2) {
                        continue;
                    }
                    // Never demand a last-instant stop from a vehicle too close
                    // to yield comfortably to someone still on the pavement.
                    let stop = if native {
                        station - half_length - zebra_setback(crossing, across, half_width)
                    } else {
                        station - buffer
                    };
                    if !waiting || stop >= vehicle.speed.powi(2) / (2.0 * 3.5) {
                        consider(stop.max(0.0), pedestrian.id);
                    }
                }
            }
        }
        (nearest.0, nearest.1, crawl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_car_stopped_across_a_zebra_in_a_bend_clears_the_waiting_curb() {
        use crate::{RoadNetwork, TrafficModelPreset, VehicleModel, WorldConfig, parse_xodr};
        let xml = include_str!("../../../tests/data/turning_pickup.xodr");
        let network = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 0.5).unwrap();
        let lane = network
            .driving_lanes
            .iter()
            .find(|a| a.key.lane_id == -2)
            .unwrap()
            .index;
        for dt in [0.025, 0.05, 0.1] {
            let mut world = World::new(
                network.clone(),
                WorldConfig {
                    target_vehicle_count: 1,
                    target_pedestrian_count: Some(1),
                    target_cyclist_count: Some(0),
                    traffic_model: TrafficModelPreset::MovaraNative,
                    ..Default::default()
                },
                32,
            )
            .unwrap();
            let at = network.driving_lanes[lane].length - 24.54;
            let pose = world.network().sample_lane_pose(lane, at).unwrap();
            let car = &mut world.traffic.vehicles[0];
            car.vehicle_model = Some(VehicleModel::Model3);
            car.vehicle_body = None;
            car.lane_index = lane;
            car.s_along_lane = at;
            car.pose = pose;
            car.speed = 0.;
            car.course = Some(pose.yaw);
            car.steering_angle = 0.223;
            car.pose.yaw = -2.04;
            let crossing = world.map.pedestrian_crossings[0].as_ref().unwrap();
            let &(side, s) = crossing
                .sidewalks
                .iter()
                .find(|(i, _)| crossing.entrance(*i).unwrap().position.x < -13.5)
                .unwrap();
            let curb = crossing.entrance(side).unwrap();
            let p = &mut world.pedestrians.walkers[0];
            p.sidewalk_index = side;
            p.s_along_path = s;
            p.pose = curb;
            p.speed = 0.;
            p.behavior = PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id: 0 };
            p.walk.target_mps = Some(1.35);
            assert!(
                crossing.occupied_by(crate::simulation::lateral::Body::observed(
                    car,
                    world.config
                ))
            );
            let mut dist = f64::INFINITY;
            let mut clear = false;
            for _ in 0..(16. / dt) as usize {
                world.step(dt).unwrap();
                assert!(world.impacts().is_empty());
                let walker = &world.pedestrians()[0];
                if let Some(v) = world.vehicles().first() {
                    let (sin, cos) = v.pose.yaw.sin_cos();
                    let p = walker.pose.position;
                    let q = v.pose.position;
                    let (dx, dy) = (p.x - q.x, p.y - q.y);
                    let front = ((dx * cos + dy * sin).abs() - 2.36).max(0.);
                    let side = ((dy * cos - dx * sin).abs() - 0.924).max(0.);
                    dist = dist.min(front.hypot(side) - Pedestrian::RADIUS);
                }
                if walker.sidewalk_index != side {
                    clear = true;
                    break;
                }
            }
            assert!(
                clear,
                "no crossing with dt={dt}, stopped at {pose:?}, curb {curb:?}"
            );
            assert!(dist > 0.12, "gap {dist}");
        }
    }
    use crate::simulation::LaneChange;

    #[test]
    fn van_yields_before_a_blind_exit_zebra_and_resumes_after_the_walker() {
        use crate::{RoadNetwork, TrafficModelPreset, VehicleBody, WorldConfig, parse_xodr};
        // Twelve metre inside radius, 3 m from the exit to the zebra.
        // At the beginning the driver's tangent misses both walkers.
        let xml = include_str!("../../../tests/data/turn_crossing.xodr");
        let network = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 0.5).unwrap();
        let lane = network
            .driving_lanes
            .iter()
            .find(|a| a.key.lane_id == -1)
            .unwrap()
            .index;
        for dt in [0.025, 0.05, 0.1] {
            let mut world = World::new(
                network.clone(),
                WorldConfig {
                    target_vehicle_count: 1,
                    target_pedestrian_count: Some(2),
                    target_cyclist_count: Some(0),
                    traffic_model: TrafficModelPreset::MovaraNative,
                    ..Default::default()
                },
                32,
            )
            .unwrap();
            let pose = world.network().sample_lane_pose(lane, 9.).unwrap();
            let v = &mut world.traffic.vehicles[0];
            v.vehicle_model = None;
            v.vehicle_body = Some(VehicleBody::DeliveryVan);
            v.lane_index = lane;
            v.s_along_lane = 9.;
            v.pose = pose;
            v.speed = 5.4;
            v.course = Some(pose.yaw);
            v.steering_angle = -0.30;
            v.pose.yaw += 0.15;

            let crossing = world.map.pedestrian_crossings[0].as_ref().unwrap();
            let &(side, _) = crossing
                .sidewalks
                .iter()
                .find(|(i, _)| crossing.entrance(*i).unwrap().position.x > 14.)
                .unwrap();
            let path = crossing.path_from(side);
            for (p, s) in world.pedestrians.walkers.iter_mut().zip([3.6, 2.]) {
                p.sidewalk_index = side;
                p.s_along_path = s;
                p.pose = path.pose(s, 1.).unwrap();
                p.speed = 1.35;
                p.walk.target_mps = Some(1.35);
                p.behavior = PedestrianBehaviorState::Crossing {
                    crosswalk_id: 0,
                    target: path.points.last().unwrap().xy(),
                };
            }
            let gap = world
                .pedestrian_yield_distance_within(
                    &world.traffic.vehicles[0],
                    world.pedestrians(),
                    CROSS_LANE_RANGE_M,
                    Some(&Default::default()),
                )
                .0;
            assert!((5.0..10.5).contains(&gap), "predicted gap {gap}");
            let mut slowed = false;
            let mut previous = 5.4;
            let mut cleared = false;
            for _ in 0..(18. / dt) as usize {
                world.step(dt).unwrap();
                assert!(world.impacts().is_empty(), "dt={dt} {:?}", world.impacts());
                let v = &world.vehicles()[0];
                let deceleration = (previous - v.speed) / dt;
                assert!(
                    deceleration < 3.0,
                    "late braking {deceleration:.2} m/s² at dt={dt}"
                );
                previous = v.speed;
                if v.s_along_lane < 19. {
                    slowed |= v.speed < 1.;
                }
                if v.s_along_lane > 26. {
                    assert!(world.pedestrians().iter().all(|p| p.pose.position.x < 11.));
                    cleared = true;
                    break;
                }
            }
            assert!(
                slowed && cleared,
                "dt={dt}, slowed={slowed}, cleared={cleared}"
            );
        }
    }

    #[test]
    fn a_bus_straightens_at_a_platform_but_stops_for_a_step_towards_the_lane() {
        let (world, curb) = crate::simulation::two_lane_test_world();
        let change = LaneChange {
            source_lane: world.network().driving_lanes[curb]
                .left_adjacent_lane
                .unwrap(),
            target_lane: curb,
            progress: 0.932,
            duration_s: 3.15,
            signal_lead_s: 0.,
            sweep_m: 21.407,
            steering_bias: 0.,
        };
        let mut car = world.vehicles()[0].clone();
        car.vehicle_model = Some(crate::VehicleModel::HigerA10);
        car.speed = 0.;
        car.s_along_lane = 40.;
        car.lane_index = change.source_lane;
        car.lane_change = Some(change);
        car.pose = change.pose(world.network(), 40., 0., true).unwrap();
        car.pose.yaw = -0.111;
        let mut walker = world.pedestrians()[0].clone();
        walker.pose.position = Vec3::new(47.151, -7.85, 0.);
        walker.speed = 0.;
        let frame = crate::simulation::native::Frame::default();
        let check =
            |p: &Pedestrian| world.pedestrian_yield_distance_within(&car, [p], 20., Some(&frame));
        assert_eq!(check(&walker), (f64::INFINITY, None, true));
        walker.speed = 0.54;
        assert_eq!(check(&walker).1, Some(walker.id));
        walker.speed = 0.;
        walker.pose.position.y = -6.41;
        assert_eq!(check(&walker).1, Some(walker.id));
    }

    #[test]
    fn a_late_merge_may_creep_past_a_flank_but_not_across_a_person() {
        let (world, source) = crate::simulation::two_lane_test_world();
        let change = LaneChange {
            source_lane: source,
            target_lane: world.network().driving_lanes[source]
                .left_adjacent_lane
                .unwrap(),
            progress: 0.93,
            duration_s: 3.6,
            signal_lead_s: 0.,
            sweep_m: 9.,
            steering_bias: 0.,
        };
        let mut car = world.vehicles()[0].clone();
        car.speed = 0.;
        car.s_along_lane = 40.;
        car.lane_index = change.source_lane;
        car.lane_change = Some(change);
        car.pose = change.pose(world.network(), 40., 0., true).unwrap();
        let mut walker = world.pedestrians()[0].clone();
        walker.pose.position = Vec3::new(41., -0.20, 0.);
        assert!(world.clear_past_flank(&car, &walker, 4.));
        walker.pose.position = Vec3::new(43., -1.75, 0.);
        assert!(!world.clear_past_flank(&car, &walker, 6.));
        car.lane_change.as_mut().unwrap().progress = 0.25;
        walker.pose.position = Vec3::new(41., -0.20, 0.);
        assert!(!world.clear_past_flank(&car, &walker, 4.));
    }
}
