//! Continuous lateral motion and the swept body used by contact prediction.
use super::{
    CoreError, LaneChange, MERGE_BUFFER_M, MIN_SWEEP_M, Pose3, RoadNetwork, Vehicle, World,
};
use crate::math::normalize_angle;
use crate::simulation::geometry::blend_point;

impl LaneChange {
    /// At low speed the rear axle rolls behind the centre path. On a
    /// short opening the outside front corner can sweep across a median
    /// even if both lane centres have ample clearance. Check that envelope
    /// before signalling. Prefer the symmetric path whenever it fits.
    pub(super) fn plan_steering(
        &mut self,
        world: &World,
        car: &Vehicle,
        runout: f64,
        yielding: Option<crate::simulation::lateral::Body>,
    ) -> Result<bool, CoreError> {
        let (length, width, height) = car.dimensions(world.config);
        let footprint = crate::Footprint::Rectangle {
            length: length + 0.10,
            width: width + 0.10,
        };
        let start = car.s_along_lane + car.speed * self.signal_lead_s;
        let road = world.network();
        let room = (road.driving_lanes[self.source_lane].length - start).min(runout);
        let first = self.sweep();
        if room + 1e-7 < first {
            return Ok(false);
        }
        let wheelbase = car.wheelbase(length);
        // A compact weave may be infeasible for a long body even with
        // early steering. Use spare travel before the next solid line or
        // route deadline. Never start the least bad colliding trajectory.
        let mut previous = 0.;
        for scale in [1., 1.25, 1.6] {
            let sweep = (first * scale).min(room);
            if sweep <= previous + 1e-7 {
                break;
            }
            previous = sweep;
            let steps = (sweep / 0.5).ceil().max(20.) as usize;
            'profile: for bias in [0., 0.45, 0.62] {
                let mut prev = car.pose;
                let mut candidate = Self {
                    steering_bias: bias,
                    sweep_m: sweep,
                    ..*self
                };
                for i in 0..=steps {
                    candidate.progress = i as f64 / steps as f64;
                    let station = start + sweep * candidate.progress;
                    let mut pose = candidate.pose(road, station, 0., true)?;
                    pose.yaw = crate::simulation::steering::rolling_yaw(prev, pose, wheelbase);
                    if world.map.static_overlap(pose, footprint, height).is_some()
                        || yielding.is_some_and(|body| {
                            // Include a lateral margin even at the instant
                            // the front corner first enters the other lane.
                            crate::contact::footprints_overlap(
                                footprint,
                                pose,
                                crate::Footprint::Rectangle {
                                    length: body.length + 0.8,
                                    width: body.width + 0.5,
                                },
                                body.pose,
                            )
                        })
                    {
                        continue 'profile;
                    }
                    prev = pose;
                }
                self.steering_bias = bias;
                self.sweep_m = sweep;
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Progress is bounded by both time and distance. Accelerating faster
    // than this on a short approach can spend all remaining distance
    // before the lateral motion has finished. Leave a braking margin
    // without reducing the speed to zero while a crawl is still possible.
    pub(in crate::simulation) fn completion_speed(self, space: f64) -> f64 {
        let remaining = self.signal_lead_s + self.duration_s * (1. - self.progress);
        ((space - MERGE_BUFFER_M) / remaining.max(1e-6)).max(self.sweep() / self.duration_s)
    }

    pub(in crate::simulation) fn sweep(self) -> f64 {
        self.sweep_m.max(MIN_SWEEP_M)
    }

    // Integration and continuous contact detection must use exactly the
    // same progress, including partial steps at signal release or a stop.
    pub(in crate::simulation) fn at(
        self,
        motion: crate::simulation::braking::Motion,
        t: f64,
        travel: f64,
    ) -> Self {
        let lead = self.signal_lead_s.min(t);
        let run = if lead > 0. {
            travel - motion.at(lead).travel_m
        } else {
            travel
        };
        let sweep = self.sweep();
        let advance = motion
            .capped_travel(lead, t, sweep / self.duration_s)
            .min(run)
            .max(0.)
            / sweep;
        Self {
            progress: (self.progress + advance).min(1.),
            signal_lead_s: self.signal_lead_s - lead,
            ..self
        }
    }

    pub(in crate::simulation) fn target_station(self, network: &RoadNetwork, station: f64) -> f64 {
        network.driving_lanes[self.source_lane]
            .parallel_station(&network.driving_lanes[self.target_lane], station)
    }

    // At a crawl the path is determined by longitudinal travel alone.
    // After emergency braking, a straight projection may still point at
    // the obstruction even when the remaining lateral path is clear.
    pub(in crate::simulation) fn clear_at_crawl(
        self,
        world: &World,
        car: &Vehicle,
        frame: &crate::simulation::native::Frame,
    ) -> Result<bool, CoreError> {
        let network = &world.map.network;
        let start = car.s_along_lane;
        let run = (1. - self.progress) * self.sweep();
        if self.signal_lead_s > 0. || start + run > network.driving_lanes[self.source_lane].length {
            return Ok(false);
        }
        let (length, width, height) = car.dimensions(world.config);
        let footprint = crate::Footprint::Rectangle {
            length: length + 0.4,
            width: width + 0.4,
        };
        let steps = (run / 0.15).ceil().max(1.) as usize;
        for i in 0..=steps {
            let d = run * i as f64 / steps as f64;
            let pose = Self {
                progress: (self.progress + d / self.sweep()).min(1.),
                ..self
            }
            .pose(network, start + d, 0., true)?;
            if frame
                .hazards
                .iter()
                .any(|h| h.overlaps(pose, footprint, height))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(in crate::simulation) fn pose(
        self,
        network: &RoadNetwork,
        station: f64,
        speed: f64,
        native: bool,
    ) -> Result<Pose3, CoreError> {
        let source = network.sample_lane_pose(self.source_lane, station)?;
        let target =
            network.sample_lane_pose(self.target_lane, self.target_station(network, station))?;
        // Blend with zero lateral velocity and acceleration at both lane boundaries.
        // Reparameterise the quintic without losing the zero speed and
        // acceleration at either end. The cubic remains strictly increasing
        // over [0,1] for every bias used by plan_steering.
        let u = self.progress;
        let b = self.steering_bias;
        let progress = u + b * u * (1. - u) * (2.25 - 2.5 * u);
        let rate = 1. + b * (2.25 - 9.5 * u + 7.5 * u * u);
        let weight = progress.powi(3) * (10.0 + progress * (6.0 * progress - 15.0));
        let slope = 30.0 * rate * (progress * (1.0 - progress)).powi(2);
        let (sin, cos) = source.yaw.sin_cos();
        let lateral = (target.position.y - source.position.y) * cos
            - (target.position.x - source.position.x) * sin;
        // d(offset)/ds stays finite through a stop and preserves the
        // vehicle's heading until it actually moves forward again.
        let heading = if native {
            (lateral * slope).atan2((speed * self.duration_s).max(self.sweep()))
        } else {
            (lateral * slope / self.duration_s).atan2(speed.max(3.))
        };
        Ok(Pose3 {
            position: blend_point(source.position, target.position, weight),
            yaw: normalize_angle(
                source.yaw + weight * normalize_angle(target.yaw - source.yaw) + heading,
            ),
            pitch: source.pitch + (target.pitch - source.pitch) * weight,
            roll: source.roll + (target.roll - source.roll) * weight,
        })
    }
}

impl World {
    /// Reserve runout for the winning candidate, then check the swept body
    /// and nearby pedestrian paths before committing either driver.
    pub(super) fn prepare_change(
        &self,
        vehicle: &Vehicle,
        target_lane: usize,
        timing: super::Timing,
        yielding: Option<crate::simulation::lateral::Body>,
        view: Option<&crate::simulation::native::Frame>,
    ) -> Result<Option<LaneChange>, CoreError> {
        let lane = &self.network().driving_lanes[vehicle.lane_index];
        let station = vehicle.s_along_lane;
        let speed = vehicle.speed;
        let params = super::driver_parameters(self.traffic_model_params(), vehicle.driver_profile);
        let duration = timing.duration;
        let signal_lead_s = timing.signal;
        // On a slow start, allow the rear axle to follow a shallow
        // arc so the outside corners stay clear of roadside objects.
        let length = vehicle.dimensions(self.config).0;
        let (sweep_m, runout) = if view.is_some() {
            let permissions = &self.map.lane_permissions;
            let end = permissions
                .openings(lane.index, target_lane)
                .find(|w| w.first_start <= station && station < w.end)
                .map_or(lane.length, |w| w.end)
                .min(self.change_limit(lane, &self.map.network.driving_lanes[target_lane], length));
            let end = vehicle
                .motor_trip()
                .and_then(|trip| {
                    permissions.deadline(
                        &self.map.network,
                        trip.remaining(),
                        vehicle.merge_target(),
                    )
                })
                .map_or(end, |w| w.end.min(end));
            let lead = speed * signal_lead_s + 0.5 * params.max_accel * signal_lead_s.powi(2);
            // During a rolling start the time limit binds first. Any
            // travel above sweep / duration in that phase cannot count
            // towards the distance-limited part after braking. Account
            // for the surplus before extending a compact manoeuvre.
            let room = end - station - lead - MERGE_BUFFER_M;
            let preferred = (length * 3.5).min(room);
            let surplus =
                (speed - preferred / duration).max(0.).powi(2) / (2. * params.comfort_decel);
            let available = (room - surplus).max(MIN_SWEEP_M);
            (preferred.min(available).max(MIN_SWEEP_M), available)
        } else {
            (MIN_SWEEP_M, MIN_SWEEP_M)
        };
        let mut change = LaneChange {
            source_lane: lane.index,
            target_lane,
            progress: 0.0,
            duration_s: duration,
            signal_lead_s,
            sweep_m,
            steering_bias: 0.,
        };
        if let Some(frame) = view
            && (!change.plan_steering(self, vehicle, runout, yielding)?
                || self.pedestrian_blocks_change(vehicle, change, frame, params.max_accel)?)
        {
            return Ok(None);
        }

        Ok(Some(change))
    }
}
