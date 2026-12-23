use super::*;
impl World {
    /// Start one unsolicited crossing across a drivable lane.
    pub fn trigger_sudden_cross(&mut self) -> bool {
        self.trigger_crossing_for(None)
    }
    pub(crate) fn trigger_crossing_for(&mut self, pedestrian: Option<u64>) -> bool {
        let Some(ego) = self.ego_vehicle() else {
            return false;
        };
        if self
            .pedestrians
            .walkers
            .iter()
            .chain(&self.pedestrians.sidewalk_cyclists)
            .any(|user| user.sudden_cross.is_some())
        {
            return false;
        }
        let selected = self
            .pedestrians
            .walkers
            .iter()
            .chain(&self.pedestrians.sidewalk_cyclists)
            .filter(|user| pedestrian.is_none_or(|id| id == user.id && !user.cyclist))
            .filter(|user| {
                matches!(
                    user.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                        | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                        | PedestrianBehaviorState::SidewalkRide { .. }
                )
            })
            .filter(|user| (user.pose.position.z - ego.pose.position.z).abs() <= 1.0)
            .filter_map(|user| {
                let route = self.sudden_cross_route(user)?;
                let (preferred, distance) = sudden_cross_priority(ego.pose, user.pose.position);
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
        let user = self
            .pedestrians
            .walkers
            .iter_mut()
            .chain(&mut self.pedestrians.sidewalk_cyclists)
            .find(|user| user.id == id)
            .expect("selected sidewalk user exists");
        let mut rng = DeterministicRng::from_seed_and_entity(0xc2055, id);
        let speed = if user.cyclist {
            rng.next_range_f64(4.0, 5.2)
        } else {
            rng.next_range_f64(2.8, 3.5)
        };
        user.behavior = PedestrianBehaviorState::SuddenCross {
            target: route.end.xy(),
            speed,
        };
        user.sudden_cross = Some(route);
        user.walk.journey = None;
        user.running = !user.cyclist;
        true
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
                    start_yaw: user.pose.yaw,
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
        let path = &self.map.sidewalks[route.sidewalk];
        let direction = if route.station < path.length() * 0.5 {
            1.0
        } else {
            -1.0
        };
        let landing = path.pose(route.station, direction)?;
        let ease = |distance: f64| {
            let t = (distance / (route.length * 0.25).min(1.0)).min(1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let travel = (speed * dt).min(route.length - route.progress);
        let samples = (travel / 0.15).ceil().max(1.0) as usize;
        let before = route.progress;
        for step in 1..=samples {
            let next = (before + travel * (step as f64 / samples as f64)).min(route.length);
            let mut pose = sample_segment_pose(&[route.start, route.end], 0, next / route.length)
                .expect("crossing has distinct endpoints");
            let landed = next == route.length;
            if landed {
                pose = landing;
            } else {
                pose.yaw = normalize_angle(
                    pose.yaw
                        + (1.0 - ease(next)) * normalize_angle(route.start_yaw - pose.yaw)
                        + (1.0 - ease(route.length - next))
                            * normalize_angle(landing.yaw - pose.yaw),
                );
            }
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
        self.road_users()
            .any(|vehicle| user.overlaps_vehicle(pose, vehicle, self.config))
            || self.environment.hazards.iter().any(|hazard| {
                hazard.kind.is_blocking() && hazard.overlaps(pose, user.footprint(), user.height())
            })
    }
}
