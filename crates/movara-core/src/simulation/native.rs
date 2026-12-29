//! Driver-specific observations and actuation for Movara Native.
use super::traffic::{Occupant, red_or_yellow};
use super::{
    BrakeConfig, DirectedLane, LongitudinalStep, Pedestrian, PerceptionConfig, StopReason,
    TrafficModelParams, Vehicle, World, braking,
};
use crate::road_layout::parameter_error;
use crate::{CoreError, RoadHazard};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NativeDriverConfig {
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub braking: BrakeConfig,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub perception: PerceptionConfig,
}

impl NativeDriverConfig {
    pub fn validate(self) -> Result<(), CoreError> {
        self.braking.validate()?;
        self.perception.validate()
    }
}

/// Geometric visibility at the last step start and availability to the driver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct NativeDriverObservation {
    pub id: u64,
    pub first_visible_s: Option<f64>,
    pub first_detected_s: Option<f64>,
    pub visible: bool,
    pub available: bool,
    pub occluder_id: Option<u64>,
    pub remembered: bool,
}

/// Absolute simulation times, positive magnitudes for deceleration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct NativeDriverStep {
    pub physical_limit_mps2: f64,
    pub required_decel_mps2: Option<f64>,
    /// Remaining observed distance after reserving the policy margin.
    pub available_distance_m: Option<f64>,
    pub requested_decel_mps2: f64,
    pub peak_decel_mps2: f64,
    pub applied_decel_mps2: f64,
    pub brake_fraction: f64,
    pub stop_time_s: Option<f64>,
    pub observation_time_s: Option<f64>,
    /// Current braking maneuver, local to this driver. None when idle.
    pub brake_episode_id: Option<u64>,
    pub brake_target_id: Option<u64>,
    pub holding_stop: bool,
    /// Starting now, at this step's surface grip. No perception delay.
    pub estimated_stop_distance_m: Option<f64>,
    pub first_brake_request_s: Option<f64>,
    pub brake_start_s: Option<f64>,
    pub crossed_stop_line: bool,
    pub travel_m: f64,
}

impl Vehicle {
    /// Contact that first immobilized this vehicle, even after later impacts.
    pub fn accident_contact_id(&self) -> Option<crate::ContactId> {
        self.accident.map(|(id, _)| id)
    }

    pub(super) fn apply_brake_sample(&mut self, sample: braking::Sample, start: f64) {
        self.brake_fraction = sample.brake_fraction;
        if let Some(step) = self
            .longitudinal_step
            .as_mut()
            .and_then(|s| s.native_driver.as_mut())
        {
            step.brake_fraction = sample.brake_fraction;
            step.peak_decel_mps2 = sample.peak_decel;
            step.applied_decel_mps2 = sample.decel_mps2;
            if !step.holding_stop || step.stop_time_s.is_none() {
                step.stop_time_s = sample.stop_time_s.filter(|t| *t > 0.0).map(|s| start + s);
            }
            step.travel_m = sample.travel_m;
            if sample.peak_decel > 0.0 {
                step.brake_start_s.get_or_insert(start);
            } else if step.brake_start_s == Some(start) {
                // CCD can replace a whole-step sample by an impact at t=0.
                step.brake_start_s = None;
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Frame {
    pub time: Option<f64>,
    cars: Vec<(usize, Occupant)>,
    pub merge_requests: Vec<super::lane_change::MergeRequest>,
    pub turning_merge: Option<(usize, f64, u64)>,
    pub pedestrians: Vec<Arc<Pedestrian>>,
    pub hazards: Vec<RoadHazard>,
    pub crashes: Vec<u64>,
    pub ego: Option<Vehicle>,
    // Last sighting, not the time of the most recent inference.
    red: BTreeMap<usize, f64>,
    // Absolute times observed at visible countdown displays. Delayed
    // drivers receive the same readings through their normal sensor queue.
    green_until: BTreeMap<usize, f64>,
    pub nearby: Vec<super::lateral::Body>,
    pub lane_views: Vec<super::lane_change::LaneView>,
    /// Last real sample for temporarily obscured actors, in sensor time.
    pub(super) remembered: BTreeMap<u64, f64>,
    pub crossing_permitted: BTreeSet<u32>,
}

impl Frame {
    pub(super) fn follower(&self, index: usize, station: f64) -> Option<Occupant> {
        self.cars
            .iter()
            .filter(|(lane, (_, at, _))| *lane == index && *at < station)
            .map(|(_, other)| *other)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Vehicles in a sampled queue can have very different wheelbases.
    /// Only use dimensions that were visible at sampling time.
    pub(super) fn observed_length(&self, id: u64) -> Option<f64> {
        self.nearby.iter().find(|b| b.id == id).map(|b| b.length)
    }

    pub fn red_or_yellow(&self, lane: &DirectedLane) -> bool {
        self.red.contains_key(&lane.index)
    }

    fn remember_signal(&mut self, previous: &Self, i: usize, now: f64) {
        // A bus or column can briefly hide the lamp as the queue advances.
        // Continue the observed countdown on the driver's clock. Never read
        // a hidden change of phase or refresh the original observation time.
        const MEMORY_S: f64 = 0.8;
        if let Some(&seen) = previous.red.get(&i)
            && now - seen <= MEMORY_S
        {
            self.red.insert(i, seen);
        } else if let Some(&end) = previous.green_until.get(&i)
            && now - end <= MEMORY_S
        {
            self.green_until.insert(i, end);
        }
    }

    pub(super) fn green_time(&self, lane: &DirectedLane, now: f64) -> Option<f64> {
        self.green_until
            .get(&lane.index)
            .map(|end| (end - now).max(0.))
    }

    // Continue a previously observed track briefly if its estimated location
    // cannot be checked. The estimate never consults the hidden actor's pose.
    fn remember(
        &mut self,
        previous: &Frame,
        world: &World,
        vision: &super::visibility::Vision<'_>,
    ) -> Result<(), CoreError> {
        const MEMORY_S: f64 = 0.5;
        let Some(time) = previous.time else {
            return Ok(());
        };
        let age = world.scenario.event_time - time;
        if age > MEMORY_S + 1e-9 {
            return Ok(());
        }
        let mut retain = |id: u64| {
            let last = *previous.remembered.get(&id).unwrap_or(&time);
            if world.scenario.event_time - last > MEMORY_S + 1e-9 {
                return false;
            }
            self.remembered.insert(id, last);
            true
        };
        let fresh_count = self.cars.len();
        for &(lane, (id, station, speed)) in &previous.cars {
            if self.ego.as_ref().is_some_and(|ego| ego.id == id)
                || self.cars[..fresh_count]
                    .iter()
                    .any(|(_, other)| other.0 == id)
            {
                continue;
            }
            let predicted = station + speed * age;
            if predicted > world.map.network.driving_lanes[lane].length {
                continue;
            }
            let mut point = world
                .map
                .network
                .sample_lane_pose(lane, predicted)?
                .position;
            point.z += 0.8 * world.config.vehicle_height;
            if !vision.can_observe(point, Some(id)) && retain(id) {
                self.cars.push((lane, (id, predicted, speed)));
            }
        }
        for old in &previous.pedestrians {
            if !self.pedestrians.iter().any(|p| p.id == old.id)
                && !vision.observes_pedestrian(old).visible
                && retain(old.id)
            {
                if let crate::PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } =
                    old.behavior
                    && previous.crossing_permitted.contains(&crosswalk_id)
                {
                    self.crossing_permitted.insert(crosswalk_id);
                }
                self.pedestrians.push(old.clone());
            }
        }
        for old in &previous.hazards {
            if !self.hazards.iter().any(|h| h.id == old.id)
                && !vision.observes_hazard(old).visible
                && retain(old.id)
            {
                self.hazards.push(old.clone());
            }
        }
        if let Some(old) = &previous.ego
            && self.ego.is_none()
            && !self.cars.iter().any(|(_, other)| other.0 == old.id)
            && !vision.observes_vehicle(old).visible
            && retain(old.id)
        {
            self.ego = Some(old.clone());
        }
        Ok(())
    }
}

// A worker reuses its lane storage across drivers. Only lanes touched by
// the previous sample need clearing. Each driver still sees its own frame.
#[derive(Default)]
pub(super) struct LaneScratch {
    lanes: Vec<Vec<Occupant>>,
    touched: Vec<usize>,
}

impl LaneScratch {
    pub fn project(&mut self, frame: &Frame, world: &World) -> &[Vec<Occupant>] {
        for i in self.touched.drain(..) {
            self.lanes[i].clear();
        }
        self.lanes
            .resize_with(world.map.network.driving_lanes.len(), Vec::new);
        // Extrapolate along the observed lane only. Hidden route choices
        // and acceleration are unavailable to the observer.
        let age = world.scenario.event_time - frame.time.unwrap_or(world.scenario.event_time);
        for &(lane, (id, s, speed)) in &frame.cars {
            let row = &mut self.lanes[lane];
            if row.is_empty() {
                self.touched.push(lane);
            }
            row.push((id, s + age * speed, speed));
        }
        &self.lanes
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Driver {
    custom: Option<NativeDriverConfig>,
    next_sample: f64,
    pending: VecDeque<Arc<Frame>>,
    pub frame: Arc<Frame>,
    roster: Arc<[u64]>,
    records: Arc<Vec<NativeDriverObservation>>,
    sequence: u64,
    episode: Option<BrakeEpisode>,
    emergency: Option<(StopReason, u64)>,
}

#[derive(Debug, Clone, Copy)]
struct BrakeEpisode {
    id: u64,
    target: Option<u64>,
    request_s: f64,
    brake_s: Option<f64>,
    stop_s: Option<f64>,
}

pub(super) struct DrivingConditions {
    pub stop_id: Option<u64>,
    pub friction: f64,
    pub dt: f64,
    pub pressure: f64,
    pub leader_speed: f64,
    pub parameters: TrafficModelParams,
}

impl Driver {
    pub fn actuate(
        &mut self,
        world: &World,
        step: &mut LongitudinalStep,
        conditions: DrivingConditions,
    ) -> braking::Motion {
        let DrivingConditions {
            stop_id,
            friction,
            dt,
            pressure,
            leader_speed,
            parameters,
        } = conditions;
        let config = self.config(world).braking;
        let stop = step.stop_distance_m.unwrap_or(f64::INFINITY);
        let gap = step.leader_gap_m.unwrap_or(f64::INFINITY) - parameters.min_gap_m;
        let target = stop.min(gap);
        let speed = step.start_speed;
        let closing = if stop <= gap {
            speed
        } else {
            (speed - leader_speed).max(0.0)
        };
        let required = (target > 0. && target.is_finite()).then(|| closing.powi(2) / (2. * target));
        let mut command = (step.requested_speed - speed) / dt;
        // Only ease into routine braking when there is space for the pressure
        // ramp. Never soften a conflict, a short gap or a controller request.
        let comfort = parameters
            .comfort_decel
            .min(config.physical_limit(friction));
        if step.agent_action.is_none()
            && !step.emergency_braking
            && command < 0.
            && command >= -comfort - 1e-8
            && speed > 1.
            && comfort > 0.
            && (step.stop_reason.is_none() || step.stop_reason == Some(StopReason::Signal))
        {
            let jerk = 4.5;
            let reserve = speed * (comfort / jerk + config.brake_response_time_s + dt);
            let space = stop.min(gap);
            if space > reserve + speed.powi(2) / (2. * comfort) {
                let applied = pressure * config.max_brake_force_n / config.mass_kg;
                command = command.max(-applied - jerk * dt);
            }
        }
        // Leave room for pressure build-up before reaching the clearance target.
        if step.stop_reason == Some(StopReason::Signal) && stop.is_finite() {
            let remaining = stop - speed * (dt + config.brake_response_time_s * (1. - pressure));
            if speed > 0. && remaining <= speed * speed / (2. * parameters.comfort_decel) {
                command = command.min(-speed.powi(2) / (2. * remaining.max(0.01)));
            } else if stop <= 1e-5 {
                command = command.min(0.);
            }
        }
        // A signed external command remains in force until the sub-step stop.
        if let Some(action) = step.agent_action {
            command = command.min(action.acceleration_mps2);
        }
        // Commit to a stop for an imminent obstacle. The request and the
        // actuator limit remain independent even in an infeasible situation.
        let urgent = parameters.comfort_decel * 1.5;
        let obstacle = step.stop_reason.zip(stop_id).filter(|(reason, _)| {
            matches!(
                reason,
                StopReason::Hazard | StopReason::Pedestrian | StopReason::ExternalEgo
            )
        });
        // Hold only for the original obstacle. A new object of the same kind
        // must be assessed afresh, even when it arrives on the very next tick.
        self.emergency = obstacle.filter(|&threat| {
            self.emergency == Some(threat)
                || (step.agent_action.is_none()
                    && speed > 0.0
                    && speed.powi(2) >= 2. * urgent * stop)
        });
        // A controller may keep requesting pressure after reaching zero.
        // Retain the original stop time until that command is released.
        let holding = speed == 0.0 && (self.emergency.is_some() || command < 0.0);
        if self.emergency.is_some() {
            command = if holding {
                0.0
            } else {
                -config.emergency_decel
            };
        }
        let requested = (-command).clamp(0.0, config.emergency_decel);
        let target_id = if self.emergency.is_some() {
            stop_id
        } else if step.agent_action.is_some_and(|a| {
            // Compare effective requests. Once the driver limit is reached,
            // a stronger virtual-stop demand has no extra authority.
            a.acceleration_mps2 < 0.0 && requested <= -a.acceleration_mps2 + 1e-9
        }) {
            None
        } else if stop <= gap {
            stop_id
        } else {
            step.leader_id
        };
        if requested > 0.0 {
            if self.episode.is_none_or(|e| e.target != target_id) {
                self.sequence += 1;
                self.episode = Some(BrakeEpisode {
                    id: self.sequence,
                    target: target_id,
                    request_s: world.scenario.event_time,
                    brake_s: None,
                    stop_s: None,
                });
            }
        } else if !holding
            && (pressure == 0.0 || config.brake_response_time_s == 0.0 || speed == 0.0)
        {
            self.episode = None;
        }
        step.emergency_braking |= !holding && requested > urgent;
        step.requested_speed = (speed + command.max(-config.emergency_decel) * dt).max(0.);
        step.native_driver = Some(NativeDriverStep {
            observation_time_s: self.frame.time,
            brake_episode_id: self.episode.map(|e| e.id),
            brake_target_id: self.episode.and_then(|e| e.target),
            first_brake_request_s: self.episode.map(|e| e.request_s),
            brake_start_s: self.episode.and_then(|e| e.brake_s),
            stop_time_s: self.episode.and_then(|e| e.stop_s),
            holding_stop: holding,
            estimated_stop_distance_m: config.stopping_distance(friction, speed, pressure),
            physical_limit_mps2: config.physical_limit(friction),
            required_decel_mps2: required,
            requested_decel_mps2: requested,
            available_distance_m: target.is_finite().then_some(target),
            ..Default::default()
        });
        braking::integrate(config, friction, speed, pressure, command, dt)
    }

    pub fn finish(&mut self, step: &NativeDriverStep) {
        if let Some(e) = &mut self.episode {
            e.brake_s = step.brake_start_s;
            e.stop_s = step.stop_time_s;
        }
    }

    pub fn reset(&mut self) {
        *self = Self {
            custom: self.custom,
            // A policy switch ends the maneuver but not the vehicle's lifetime.
            sequence: self.sequence,
            ..Default::default()
        };
    }
    pub fn config(&self, world: &World) -> NativeDriverConfig {
        self.custom.unwrap_or(world.config.native_driver)
    }

    pub fn observe_near(
        &mut self,
        world: &World,
        car: &Vehicle,
        near: &super::spatial::Neighborhood,
    ) -> Result<(), CoreError> {
        let mut config = self.config(world).perception;
        if car.driver_profile.class.is_some() && self.custom.is_none() {
            config.reaction_delay_s = car.driver_profile.reaction_delay_s;
        }
        let now = world.scenario.event_time;
        let sampling = now + 1e-10 >= self.next_sample;
        let mut frame = Frame {
            time: Some(now),
            ..Frame::default()
        };
        let vision = super::visibility::Vision::indexed(world, car, config, near);
        let mut sightings = Vec::with_capacity(vision.vehicles.len());
        let mut track = |id, sight: super::visibility::Sight| {
            if sight.visible || sight.occluder_id.is_some() {
                sightings.push((id, sight));
            }
            sampling && sight.visible
        };
        for &i in &vision.vehicles {
            let other = near.road_user_at(world, i);
            if other.id == car.id || !track(other.id, vision.observes_index(i)) {
                continue;
            }
            let mut body = super::lateral::Body::observed(other, world.config);
            body.tail_crosses = body.tail_crosses_lane(world, car, other)?;
            if let Some(turn) = world.turning_merge(car, other, body.length)?
                && frame.turning_merge.is_none_or(|old| turn.1 < old.1)
            {
                frame.turning_merge = Some(turn);
            }
            frame.nearby.push(body);
            if other.accident.is_some() {
                frame.crashes.push(other.id);
            }
            if world.ego.drives(other.id) {
                frame.ego = Some(other.clone());
            }
            if !world.ego.drives(other.id) || other.accident.is_some() {
                let occupant = (other.id, other.s_along_lane, other.speed);
                frame.cars.push((other.lane_index, occupant));
                if let Some(encroaching) = world.rider_encroachment(other) {
                    frame.cars.push(encroaching);
                }
                if (other.left_blinker || other.right_blinker)
                    && let Some(request) = world.merge_request(other, car.lane_index)
                {
                    frame.merge_requests.push(request);
                }
                if let Some(change) = other.lane_change.filter(|_| other.accident.is_none()) {
                    frame.cars.push((
                        change.target_lane,
                        (
                            other.id,
                            change.target_station(&world.map.network, other.s_along_lane),
                            other.speed,
                        ),
                    ));
                }
            }
        }
        let range = config.range_m.min(world.environment.state.fog_visibility_m);
        for i in near.walkers.ordered(car.pose.position, range) {
            let other = &near.people[i];
            if track(other.id, vision.observes_pedestrian(other)) {
                // A crossing indication is sampled with the visible waiting
                // pedestrian, so its later change cannot leak into an old frame.
                if let crate::PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } =
                    other.behavior
                    && let Some(crossing) = &world.map.pedestrian_crossings[crosswalk_id as usize]
                    && crossing.color(&world.signals.controller) == crate::SignalColor::Green
                    // A visible queue on the crossing prevents entry from
                    // either curb. Already crossing people always take priority.
                    && !frame.nearby.iter().any(|b| b.speed<0.15 && crossing.occupied_by(*b))
                {
                    frame.crossing_permitted.insert(crosswalk_id);
                }
                frame.pedestrians.push(other.clone());
            }
        }
        for other in &world.environment.hazards {
            if track(other.id, vision.observes_hazard(other)) {
                frame.hazards.push(other.clone());
            }
        }
        if sampling {
            frame.lane_views = world.sample_lane_views(car, config, &vision, &frame)?;
            let lane = &world.map.network.driving_lanes[car.lane_index];
            let lanes = [
                Some(lane.index),
                lane.left_adjacent_lane,
                lane.right_adjacent_lane,
            ];
            let previous = self.pending.back().unwrap_or(&self.frame);
            for i in lanes
                .into_iter()
                .flatten()
                .chain(lane.successors.iter().copied())
                .chain(
                    world
                        .approach_sections(car)
                        .skip(1)
                        .map(|(section, _)| section.index),
                )
            {
                let target = &world.map.network.driving_lanes[i];
                if target.signal_junction_id.is_none() {
                    continue;
                }
                if world.map.signal_samples[i]
                    .iter()
                    .any(|&point| vision.can_observe(point, None))
                {
                    if red_or_yellow(target, &world.signals.controller) {
                        frame.red.insert(i, now);
                    } else if let Some(time) = world.signals.controller.displayed_green_s(target) {
                        frame.green_until.insert(i, now + time);
                    }
                } else {
                    frame.remember_signal(previous, i, now);
                }
            }
            frame.remember(previous, world, &vision)?;
            if config.reaction_delay_s <= 1e-9 && self.pending.is_empty() {
                self.frame = Arc::new(frame);
            } else {
                self.pending.push_back(Arc::new(frame));
            }
            let period = config.sample_period_s;
            self.next_sample = if period > 1e-10 {
                // Advance by whole periods, even if dt does not divide the period.
                let late = (now - self.next_sample).max(0.);
                self.next_sample + (1.0 + ((late + 1e-10) / period).floor()) * period
            } else {
                now
            };
        }
        while self
            .pending
            .front()
            .is_some_and(|f| f.time.unwrap() + config.reaction_delay_s <= now + 1e-9)
        {
            self.frame = self.pending.pop_front().unwrap();
        }
        self.update_tracks(near, sightings, now, sampling);
        Ok(())
    }

    // A distant, never-seen actor has no per-driver state. Keep first detection
    // times across temporary loss of sight, but forget actors that have left.
    fn update_tracks(
        &mut self,
        near: &super::spatial::Neighborhood,
        mut sightings: Vec<(u64, super::visibility::Sight)>,
        now: f64,
        sampling: bool,
    ) {
        sightings.sort_unstable_by_key(|&(id, _)| id);
        let mut old = self.records.iter().peekable();
        // Most samples update the moving bodies in the frame but leave
        // first-detection times and visibility unchanged. Only copy the
        // sorted diagnostic table on the first changed or missing row.
        let capacity = self.records.len().max(sightings.len());
        let mut prefix = 0;
        let mut changed = None;
        let mut push = |row| {
            if changed.is_none() && self.records.get(prefix) == Some(&row) {
                prefix += 1;
            } else {
                changed
                    .get_or_insert_with(|| {
                        let mut rows = Vec::with_capacity(capacity);
                        rows.extend_from_slice(&self.records[..prefix]);
                        rows
                    })
                    .push(row);
            }
        };
        let hidden =
            |r: &&NativeDriverObservation| r.first_visible_s.is_some() && near.contains_id(r.id);
        let lost = |r: &NativeDriverObservation| NativeDriverObservation {
            visible: false,
            occluder_id: None,
            ..*r
        };
        for (id, sight) in sightings {
            while let Some(r) = old.next_if(|r| r.id < id) {
                if hidden(&r) {
                    push(lost(r));
                }
            }
            let mut row = old
                .next_if(|r| r.id == id)
                .copied()
                .unwrap_or(NativeDriverObservation {
                    id,
                    ..Default::default()
                });
            row.visible = sight.visible;
            row.occluder_id = sight.occluder_id;
            if sight.visible {
                row.first_visible_s.get_or_insert(now);
                if sampling {
                    row.first_detected_s.get_or_insert(now);
                }
            }
            push(row);
        }
        old.filter(hidden).map(lost).for_each(push);
        if let Some(rows) = changed {
            self.records = Arc::new(rows);
        } else if prefix != self.records.len() {
            self.records = Arc::new(self.records[..prefix].to_vec());
        }
        self.roster = near.ids.clone();
    }
}

impl World {
    fn native_driver(&self, id: u64) -> Result<Option<&Driver>, CoreError> {
        if !self
            .traffic
            .vehicles
            .iter()
            .filter(|v| !self.ego.drives(v.id))
            .any(|v| v.id == id)
        {
            return Err(parameter_error(
                "vehicle_id",
                "expected an automatic motor vehicle",
            ));
        }
        Ok(self.traffic.native_drivers.get(&id))
    }

    pub fn native_driver_config(
        &self,
        vehicle_id: Option<u64>,
    ) -> Result<NativeDriverConfig, CoreError> {
        let driver = match vehicle_id {
            Some(id) => self.native_driver(id)?,
            None => None,
        };
        Ok(driver.map_or(self.config.native_driver, |d| d.config(self)))
    }

    /// A fleet-wide change also replaces any per-vehicle overrides.
    pub fn set_native_driver_config(
        &mut self,
        vehicle_id: Option<u64>,
        config: NativeDriverConfig,
    ) -> Result<(), CoreError> {
        config.validate()?;
        let update = |d: &mut Driver, custom| {
            let old = d.custom.unwrap_or(self.config.native_driver);
            if config.perception != old.perception {
                // Apply new sensor settings to the next sample. The last
                // usable frame, pressure and active maneuver remain valid.
                d.next_sample = self.scenario.event_time;
            }
            d.custom = custom;
        };
        if let Some(id) = vehicle_id {
            self.native_driver(id)?;
            update(
                self.traffic.native_drivers.entry(id).or_default(),
                Some(config),
            );
        } else {
            for driver in self.traffic.native_drivers.values_mut() {
                update(driver, None);
            }
            self.config.native_driver = config;
        }
        Ok(())
    }

    pub fn native_driver_observations(
        &self,
        vehicle_id: u64,
    ) -> Result<Vec<NativeDriverObservation>, CoreError> {
        Ok(self
            .native_driver(vehicle_id)?
            .map(|d| {
                // Materialize the full diagnostic table only on request.
                let mut tracks = d.records.iter().peekable();
                let mut rows: Vec<_> =
                    d.roster
                        .iter()
                        .copied()
                        .filter(|&id| id != vehicle_id)
                        .map(|id| {
                            tracks.next_if(|r| r.id == id).copied().unwrap_or(
                                NativeDriverObservation {
                                    id,
                                    ..Default::default()
                                },
                            )
                        })
                        .collect();
                let f = &d.frame;
                for id in f
                    .cars
                    .iter()
                    .map(|(_, v)| v.0)
                    .chain(f.ego.iter().map(|v| v.id))
                    .chain(f.pedestrians.iter().map(|v| v.id))
                    .chain(f.hazards.iter().map(|v| v.id))
                {
                    if let Ok(i) = rows.binary_search_by_key(&id, |r| r.id) {
                        let row = &mut rows[i];
                        row.available = true;
                        row.remembered = f.remembered.contains_key(&id);
                    }
                }
                rows
            })
            .unwrap_or_default())
    }
}

#[test]
fn service_brakes_ramp_only_with_enough_room() {
    let (mut world, _) = super::two_lane_test_world();
    let dt = 0.05;
    world.step(dt).unwrap();
    let sample = world.vehicles()[0].longitudinal_step.unwrap();
    let parameters = world.traffic_model_params();
    let request = |gap, emergency| {
        let mut step = LongitudinalStep {
            agent_action: None,
            start_speed: 10.,
            requested_speed: 10. - dt * parameters.comfort_decel,
            stop_reason: None,
            stop_distance_m: None,
            leader_gap_m: Some(gap),
            emergency_braking: emergency,
            ..sample
        };
        Driver::default().actuate(
            &world,
            &mut step,
            DrivingConditions {
                stop_id: None,
                pressure: 0.,
                friction: 1.,
                dt,
                leader_speed: 8.,
                parameters,
            },
        );
        step.native_driver.unwrap().requested_decel_mps2
    };
    assert!((request(100., false) - 4.5 * dt).abs() < 1e-9);
    assert!((request(5., false) - parameters.comfort_decel).abs() < 1e-9);
    assert!((request(100., true) - parameters.comfort_decel).abs() < 1e-9);
}

#[test]
fn hidden_signal_expires_from_the_original_sighting_or_countdown() {
    let mut frame = Frame::default();
    frame.red.insert(1, 12.);
    frame.green_until.insert(2, 13.);
    let obscured = |prev: &Frame, time| {
        let mut next = Frame::default();
        for i in 1..=3 {
            next.remember_signal(prev, i, time);
        }
        next
    };
    let brief = obscured(&frame, 12.55);
    assert_eq!(brief.red, frame.red);
    assert_eq!(brief.green_until, frame.green_until);
    let longer = obscured(&brief, 13.1);
    assert!(longer.red.is_empty());
    assert_eq!(longer.green_until, frame.green_until);
    let expired = obscured(&longer, 13.85);
    assert!(expired.red.is_empty() && expired.green_until.is_empty());
}
