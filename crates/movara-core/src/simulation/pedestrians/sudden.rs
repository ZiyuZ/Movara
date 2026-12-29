use super::*;
impl World {
    /// Start one unsolicited crossing across a drivable lane.
    pub fn trigger_sudden_cross(&mut self) -> bool {
        self.trigger_crossing_for(None)
    }
    pub(crate) fn trigger_crossing_for(&mut self, pedestrian: Option<u64>) -> bool {
        let Some(ego) = self.ego_pose() else {
            return false;
        };
        let riders: Vec<_> = self.path_riders().collect();
        if self
            .pedestrians
            .walkers
            .iter()
            .chain(&riders)
            .any(|user| user.sudden_cross.is_some())
        {
            return false;
        }
        let selected = self
            .pedestrians
            .walkers
            .iter()
            .chain(&riders)
            .filter(|user| !self.ego.drives(user.id))
            .filter(|user| pedestrian.is_none_or(|id| id == user.id && !user.cyclist))
            .filter(|user| {
                matches!(
                    user.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                        | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                        | PedestrianBehaviorState::SidewalkRide { .. }
                )
            })
            .filter(|user| (user.pose.position.z - ego.position.z).abs() <= 1.0)
            .filter_map(|user| {
                let route = self.sudden_cross_route(user)?;
                let (preferred, distance) = sudden_cross_priority(ego, user.pose.position);
                Some((preferred, distance, user.id, route))
            })
            .min_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| a.1.total_cmp(&b.1))
                    .then(a.2.cmp(&b.2))
            });
        let Some((_, _, id, route)) = selected else {
            return false;
        };
        self.begin_crossing(
            id,
            route,
            None,
            &mut DeterministicRng::from_seed_and_entity(0xc2055, id),
        )
        .is_some()
    }

    pub(in crate::simulation) fn sudden_cross_route(
        &self,
        user: &Pedestrian,
    ) -> Option<SuddenCrossing> {
        let start = user.pose.position;
        let (sin, cos) = user.pose.yaw.sin_cos();
        // Intersect the road-normal line with sampled polylines.
        let intersect = |a: Vec3, b: Vec3| {
            let forward = |point: Vec3| (point.x - start.x) * cos + (point.y - start.y) * sin;
            let (fa, fb) = (forward(a), forward(b));
            let t = -fa / (fb - fa);
            if !(0.0..=1.0).contains(&t) {
                return None;
            }
            let point = blend_point(a, b, t);
            let across = (point.y - start.y) * cos - (point.x - start.x) * sin;
            ((point.z - start.z).abs() <= 1.0).then_some((t, point, across))
        };
        let mut road = [f64::INFINITY; 2];
        for lane in self
            .map
            .network
            .driving_lanes
            .iter()
            .filter(|lane| !lane.bicycle_only && !lane.is_junction_lane)
        {
            for pair in lane.polyline.windows(2) {
                if let Some((_, _, across)) = intersect(pair[0], pair[1])
                    && across.abs() >= 0.7
                {
                    let side = usize::from(across > 0.0);
                    road[side] = road[side].min(across.abs());
                }
            }
        }
        let mut best = None;
        let mut best_width = 24.0;
        for (sidewalk, path) in self
            .map
            .sidewalks
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != user.sidewalk_index)
        {
            for (i, pair) in path.points.windows(2).enumerate() {
                let Some((t, end, across)) = intersect(pair[0], pair[1]) else {
                    continue;
                };
                let width = across.abs();
                let dx = pair[1].x - pair[0].x;
                let dy = pair[1].y - pair[0].y;
                if width >= best_width
                    || width <= road[usize::from(across > 0.0)] + 0.7
                    || (dx * cos + dy * sin).abs() < 0.8 * dx.hypot(dy)
                {
                    continue;
                }
                let station = path.stations[i] + t * (path.stations[i + 1] - path.stations[i]);
                if station < 1.0 || path.length() - station < 1.0 {
                    continue;
                }
                best_width = width;
                best = Some(SuddenCrossing {
                    start,
                    end,
                    sidewalk,
                    station,
                    length: width.hypot(end.z - start.z),
                    progress: 0.0,
                });
            }
        }
        best
    }

    // During a change of direction on a shared path, a rider can put
    // a foot down and pivot. Check intermediate corners of the bicycle
    // even when there is no translation during this step.
    pub(in crate::simulation) fn turn_path_user<'a>(
        &self,
        user: &mut Pedestrian,
        target: f64,
        dt: f64,
        others: impl Iterator<Item = &'a Pedestrian> + Clone,
    ) {
        let limit = if user.cyclist { 2. } else { 3.2 } * dt;
        let start = user.pose.yaw;
        let angle = normalize_angle(target - start).clamp(-limit, limit);
        let count = (angle.abs() / 0.1).ceil().max(1.) as usize;
        for i in 1..=count {
            let pose = Pose3 {
                yaw: normalize_angle(start + angle * i as f64 / count as f64),
                ..user.pose
            };
            if self.crossing_body_blocked(user, pose)
                || others
                    .clone()
                    .any(|other| other.id != user.id && user.overlaps_user(pose, other))
            {
                break;
            }
            user.pose = pose;
        }
        user.speed = 0.;
        user.walk.motion = None;
    }

    pub(in crate::simulation) fn advance_sudden_cross(
        &self,
        user: &mut Pedestrian,
        other_users: &[Pedestrian],
        dt: f64,
    ) -> Result<(), CoreError> {
        let PedestrianBehaviorState::SuddenCross { speed, .. } = user.behavior else {
            unreachable!("crossing user has a crossing state");
        };
        let mut route = user.sudden_cross.expect("crossing user has a route");
        if normalize_angle(route.heading() - user.pose.yaw).abs() > 1e-6 {
            self.turn_path_user(user, route.heading(), dt, other_users.iter());
            return Ok(());
        }
        let path = &self.map.sidewalks[route.sidewalk];
        let direction = if route.station < path.length() * 0.5 {
            1.0
        } else {
            -1.0
        };
        let landing = path.pose(route.station, direction)?;
        // Keep the requested speed through the conflict, then slow
        // before the far sidewalk instead of rotating at running speed.
        let remaining = route.length - route.progress;
        let decel = if user.cyclist {
            2.5
        } else {
            Pedestrian::GAIT_ACCEL
        };
        let bdt = decel * dt;
        let safe = (bdt * bdt + 2. * decel * remaining).sqrt() - bdt;
        let travel = (speed.min(safe.max(0.1)) * dt).min(remaining);
        let samples = (travel / 0.15).ceil().max(1.0) as usize;
        let before = route.progress;
        for step in 1..=samples {
            let next = (before + travel * (step as f64 / samples as f64)).min(route.length);
            let pose = sample_segment_pose(&[route.start, route.end], 0, next / route.length)
                .expect("crossing has distinct endpoints");
            let landed = next == route.length;
            if self.crossing_body_blocked(user, pose)
                || other_users
                    .iter()
                    .any(|other| other.id != user.id && user.overlaps_user(pose, other))
            {
                break;
            }
            user.pose = pose;
            route.progress = next;
            if landed {
                user.sidewalk_index = route.sidewalk;
                user.s_along_path = route.station;
                user.direction = direction;
                user.walk.turn_s = normalize_angle(landing.yaw - pose.yaw).abs() / 3.2;
                user.running = false;
                user.behavior = if user.cyclist {
                    PedestrianBehaviorState::SidewalkRide {
                        waypoint_index: route.sidewalk,
                    }
                } else {
                    PedestrianBehaviorState::SidewalkWalk {
                        waypoint_index: route.sidewalk,
                    }
                };
                user.sudden_cross = None;
                break;
            }
        }
        user.speed = (route.progress - before) / dt;
        if user.sudden_cross.is_some() {
            user.sudden_cross = Some(route);
        }
        Ok(())
    }

    pub(in crate::simulation) fn crossing_body_blocked(
        &self,
        user: &Pedestrian,
        pose: Pose3,
    ) -> bool {
        self.map
            .static_overlap(pose, user.footprint(), user.height())
            .is_some()
            || self
                .road_users()
                .any(|vehicle| user.overlaps_vehicle(pose, vehicle, self.config))
            || self.environment.hazards.iter().any(|hazard| {
                hazard.kind.is_blocking() && hazard.overlaps(pose, user.footprint(), user.height())
            })
    }
}
