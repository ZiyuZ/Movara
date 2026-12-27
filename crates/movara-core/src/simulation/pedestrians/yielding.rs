use super::*;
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

    pub(in crate::simulation) fn pedestrian_yield_distance_within<'a>(
        &self,
        vehicle: &Vehicle,
        pedestrians: impl IntoIterator<Item = &'a Pedestrian>,
        range_m: f64,
        view: Option<&crate::simulation::native::Frame>,
    ) -> (f64, Option<u64>) {
        let position = vehicle.pose.position;
        let (sin, cos) = vehicle.pose.yaw.sin_cos();
        let (length, width, height) = vehicle.dimensions(self.config);
        let half_length = length * 0.5;
        let half_width = width * 0.5;
        let mut nearest = (f64::INFINITY, None);
        let mut consider = |d: f64, id: u64| {
            if d < nearest.0 {
                nearest = (d, Some(id));
            }
        };
        let native = view.is_some();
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
            // If a pedestrian has stopped against the side of a vehicle already on
            // the crosswalk, keeping that vehicle stopped also blocks every step
            // of the pedestrian. Only release straight, low-speed clearance past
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
                && vehicle.lane_change.is_none()
                && vehicle.speed < 1.6
            {
                let lane = &self.map.network.driving_lanes[vehicle.lane_index];
                let distance = (forward + half_length + Pedestrian::RADIUS).max(0.);
                // The distance to the flank depends on the walker's stopping
                // horizon. Check the whole sweep until the rear has passed.
                let samples = (distance / 0.15).ceil().max(1.);
                if (1..=samples as usize).all(|i| {
                    let s = vehicle.s_along_lane + distance * i as f64 / samples;
                    let (index, station) = if s <= lane.length {
                        (lane.index, s)
                    } else if let Some(next) =
                        vehicle
                            .planned_successor
                            .or(match lane.successors.as_slice() {
                                [n] => Some(*n),
                                _ => None,
                            })
                    {
                        (next, s - lane.length)
                    } else {
                        return false;
                    };
                    self.map
                        .network
                        .sample_lane_pose(index, station)
                        .is_ok_and(|mut pose| {
                            if let Some(path) = vehicle.lateral
                                && path.active(index, station)
                            {
                                path.apply(&mut pose, station);
                            }
                            !footprints_overlap(
                                Footprint::Rectangle { length, width },
                                pose,
                                pedestrian.footprint(),
                                pedestrian.pose,
                            )
                        })
                }) {
                    continue;
                }
            }
            let buffer = half_length + Pedestrian::RADIUS + CROSS_LANE_MARGIN_M;
            if (0.0..range_m).contains(&forward) && lateral.abs() <= half_width + 0.6 {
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
                let across = cos * walk_sin - sin * walk_cos;
                if across.abs() <= 0.35 {
                    continue;
                }
                let (dx, dy) = (a.x - position.x, a.y - position.y);
                let lateral = dy * cos - dx * sin;
                let walk_station = -lateral / across;
                let station =
                    dx * cos + dy * sin + walk_station * (cos * walk_cos + sin * walk_sin);
                if (0.0..range_m).contains(&station) && (0.0..=walk_length).contains(&walk_station)
                {
                    // Accumulate earlier legs on curved crossings. A walker at the far curb
                    // should not reserve every lane of a wide boulevard at once.
                    let ahead = (path.stations[index] - progress).max(0.) + walk_station;
                    let to_lane =
                        (ahead - (half_width + Pedestrian::RADIUS + 0.8) / across.abs()).max(0.);
                    let enter = to_lane / pedestrian.speed.max(if waiting { 1.5 } else { 0.25 });
                    let clear = (station + buffer) / vehicle.speed.max(1.);
                    if to_lane > 5.5 && (to_lane > 9. || enter > clear + 2.2) {
                        continue;
                    }
                    // Never demand a last-instant stop from a vehicle too close
                    // to yield comfortably to someone still on the pavement.
                    if !waiting || station - buffer >= vehicle.speed.powi(2) / (2.0 * 3.5) {
                        consider((station - buffer).max(0.0), pedestrian.id);
                    }
                }
            }
        }
        nearest
    }
}
