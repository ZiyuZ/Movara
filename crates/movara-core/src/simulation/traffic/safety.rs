use super::*;
pub(super) struct SweptObbSafetyFilter<'a> {
    pub(super) scenery: Option<&'a crate::scenery::StaticIndex>,
    pub(super) footprint: Footprint,
    pub(super) clearance: Footprint,
    pub(super) height: f64,
    pub(super) vehicles: &'a BTreeMap<u64, (Pose3, Footprint, f64)>,
    pub(super) external_ego: Option<u64>,
    pub(super) pedestrians: &'a [Pedestrian],
    pub(super) hazards: &'a [RoadHazard],
}

impl SweptObbSafetyFilter<'_> {
    fn body_pose(&self, vehicle: &Vehicle, mut point: Pose3) -> Pose3 {
        if !vehicle.is_cyclist()
            && let Footprint::Rectangle { length, .. } = self.footprint
        {
            point.yaw = crate::simulation::steering::rolling_yaw(
                vehicle.pose,
                point,
                vehicle.wheelbase(length),
            );
        }
        point
    }
    fn blocks(&self, vehicle: &Vehicle, pose: Pose3) -> bool {
        if self
            .scenery
            .is_some_and(|s| s.overlap(pose, self.footprint, self.height).is_some())
        {
            return true;
        }
        let hits = |other: Pose3, footprint, height, clearance| {
            if are_vertically_separated(pose.position.z, self.height, other.position.z, height) {
                return false;
            }
            let radius = match footprint {
                Footprint::Rectangle { length, width } => length.hypot(width) * 0.5,
                Footprint::Circle { radius } => radius,
            };
            let Footprint::Rectangle { length, width } = self.clearance else {
                unreachable!()
            };
            let reach = length.hypot(width) * 0.5 + radius;
            if (pose.position.x - other.position.x).abs() > reach
                || (pose.position.y - other.position.y).abs() > reach
            {
                return false;
            }
            // Existing proximity within the skin may occur when an external body
            // moves into it. Continue to enforce the actual footprint.
            let within_skin = clearance
                && !are_vertically_separated(
                    vehicle.pose.position.z,
                    self.height,
                    other.position.z,
                    height,
                )
                && footprints_overlap(self.clearance, vehicle.pose, footprint, other);
            let shape = if clearance && !within_skin {
                self.clearance
            } else {
                self.footprint
            };
            footprints_overlap(shape, pose, footprint, other)
        };
        self.vehicles
            .iter()
            .any(|(&id, &(other, footprint, height))| {
                id != vehicle.id && hits(other, footprint, height, self.external_ego != Some(id))
            })
            || self.pedestrians.iter().any(|other| {
                (other.is_sidewalk_cyclist()
                    || matches!(
                        other.behavior,
                        PedestrianBehaviorState::Crossing { .. }
                            | PedestrianBehaviorState::SuddenCross { .. }
                    ))
                    && hits(other.pose, other.footprint(), other.height(), true)
            })
            || self.hazards.iter().any(|hazard| {
                hazard.kind.is_blocking()
                    && hits(hazard.pose, hazard.footprint(), hazard.height, true)
            })
    }

    /// Sweep the combined longitudinal and lateral motion, including a stopped
    /// vehicle moving across the lane. Return the last safe fraction of the tick.
    pub(super) fn clip_lane_change(
        &self,
        vehicle: &Vehicle,
        travel: f64,
        lateral_progress: f64,
        pose_at: impl Fn(f64) -> Result<Pose3, CoreError>,
    ) -> Result<(f64, Pose3), CoreError> {
        let samples = (travel / 0.25)
            .ceil()
            .max((lateral_progress * 64.0).ceil())
            .max(2.0) as usize;
        let mut safe: f64 = 0.0;
        let mut pose = vehicle.pose;
        for step in 1..=samples {
            let fraction = step as f64 / samples as f64;
            let candidate = pose_at(fraction)?;
            if self.blocks(vehicle, self.body_pose(vehicle, candidate)) {
                let mut blocked = fraction;
                for _ in 0..8 {
                    let mid = safe.midpoint(blocked);
                    let candidate = pose_at(mid)?;
                    if self.blocks(vehicle, self.body_pose(vehicle, candidate)) {
                        blocked = mid;
                    } else {
                        safe = mid;
                        pose = candidate;
                    }
                }
                return Ok((safe, pose));
            }
            safe = fraction;
            pose = candidate;
        }
        Ok((safe, pose))
    }

    /// Sweep each traversed lane in order and refine the first blocked station.
    pub(super) fn clip(
        &self,
        network: &RoadNetwork,
        vehicle: &Vehicle,
        path: &[(usize, f64, f64)],
    ) -> Result<Option<(usize, f64, f64)>, CoreError> {
        let pose_at = |lane: usize, s: f64, d: f64| -> Result<Pose3, CoreError> {
            let mut pose = network.sample_lane_pose(lane, s)?;
            if let Some(r) = vehicle.rider {
                r.advance(d, &network.driving_lanes[lane], s)
                    .apply(&mut pose);
            }
            Ok(self.body_pose(vehicle, pose))
        };
        let mut traveled = 0.0;
        let mut previous = (vehicle.lane_index, vehicle.s_along_lane);
        for &(lane, start, end) in path {
            let length = end - start;
            if lane != previous.0 {
                let before = pose_at(previous.0, previous.1, traveled)?;
                let after = pose_at(lane, start, traveled)?;
                let midpoint = Pose3 {
                    position: blend_point(before.position, after.position, 0.5),
                    yaw: normalize_angle(
                        before.yaw + 0.5 * normalize_angle(after.yaw - before.yaw),
                    ),
                    ..before
                };
                if self.blocks(vehicle, midpoint) || self.blocks(vehicle, after) {
                    return Ok(Some((previous.0, previous.1, traveled)));
                }
            }
            if length <= 0.0 {
                continue;
            }
            let samples = (length / 0.5).ceil().max(2.0) as usize;
            let mut safe = start;
            for step in 1..=samples {
                let s = start + length * (step as f64 / samples as f64);
                if self.blocks(vehicle, pose_at(lane, s, traveled + s - start)?) {
                    let mut blocked = s;
                    for _ in 0..6 {
                        let mid = safe.midpoint(blocked);
                        if self.blocks(vehicle, pose_at(lane, mid, traveled + mid - start)?) {
                            blocked = mid;
                        } else {
                            safe = mid;
                        }
                    }
                    return Ok(Some((lane, safe, traveled + safe - start)));
                }
                safe = s;
            }
            previous = (lane, end);
            traveled += length;
        }
        Ok(None)
    }
}

impl World {
    pub(in crate::simulation) fn automatic_takeover_pose(
        &self,
    ) -> Result<(usize, f64, Pose3), CoreError> {
        let ego = self
            .external_ego()
            .ok_or_else(|| crate::simulation::ego_transition_error("no ego vehicle"))?;
        let (_, footprint, height) = body(ego, self.config);
        let occupied = self
            .traffic
            .vehicles
            .iter()
            .chain(&self.traffic.cyclists)
            .filter(|car| car.id != ego.id)
            .map(|car| (car.id, body(car, self.config)))
            .collect();
        let safety = SweptObbSafetyFilter {
            scenery: Some(&self.map.scenery),
            footprint,
            clearance: footprint,
            height,
            vehicles: &occupied,
            external_ego: None,
            pedestrians: &[],
            hazards: &self.environment.hazards,
        };
        let point = ego.pose.position;
        let mut best = None;
        let mut best_score = f64::INFINITY;
        for candidate in self.map.nearby_lanes(point) {
            let lane = &self.map.network.driving_lanes[candidate.lane];
            let station = candidate.station;
            let distance = candidate.distance_squared.sqrt();
            if !lane.can_traverse_as(station, ego.is_cyclist())
                || (ego.is_cyclist() && (lane.merge_into.is_some() || lane.taper_lane.is_some()))
            {
                continue;
            }
            let pose = self.map.network.sample_lane_pose(lane.index, station)?;
            let turn = normalize_angle(pose.yaw - ego.pose.yaw);
            let alignment = turn.cos();
            let score = distance.hypot(candidate.height_delta) + 1.5 * (1.0 - alignment);
            if alignment < 0.8
                || distance > candidate.width * 0.5 + 0.25
                || !self.map.lane_permissions.can_spawn(lane.index, station)
                || score >= best_score
            {
                continue;
            }
            if (0..=16).any(|sample| {
                let t = f64::from(sample) / 16.0;
                let sample_pose = Pose3 {
                    position: blend_point(point, pose.position, t),
                    yaw: normalize_angle(ego.pose.yaw + turn * t),
                    ..pose
                };
                safety.blocks(ego, sample_pose)
                    || self.pedestrians.walkers.iter().any(|p| {
                        !are_vertically_separated(
                            sample_pose.position.z,
                            height,
                            p.pose.position.z,
                            p.height(),
                        ) && footprints_overlap(footprint, sample_pose, p.footprint(), p.pose)
                    })
            }) {
                continue;
            }
            best_score = score;
            best = Some((lane.index, station, pose));
        }
        best.ok_or_else(|| {
            crate::simulation::ego_transition_error("no clear lane near the ego vehicle")
        })
    }
}
