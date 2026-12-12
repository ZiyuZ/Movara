//! Driver-specific observations and actuation for Movara Native.
use super::traffic::{Occupant, red_or_yellow_stop, signal_stop};
use super::{
    BrakeConfig, DirectedLane, LongitudinalStep, NativeImpact, NetworkPedestrian, NetworkVehicle,
    OpenWorldTraffic, PerceptionConfig, StopReason, TrafficModelParams, braking,
};
use crate::opendrive::parameter_error;
use crate::{CoreError, RoadHazard};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NativeConfig {
    pub braking: BrakeConfig,
    pub perception: PerceptionConfig,
}

impl NativeConfig {
    pub fn validate(self) -> Result<(), CoreError> {
        self.braking.validate()?;
        self.perception.validate()
    }
}

/// Geometric visibility at the last step start and availability to the driver.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct NativeObservation {
    pub id: u64,
    pub first_visible_s: Option<f64>,
    pub first_detected_s: Option<f64>,
    pub visible: bool,
    pub available: bool,
}

/// Absolute simulation times, positive magnitudes for deceleration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct NativeStep {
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
    pub first_brake_request_s: Option<f64>,
    pub brake_start_s: Option<f64>,
    pub crossed_stop_line: bool,
    pub travel_m: f64,
}

impl NetworkVehicle {
    pub(super) fn apply_brake_sample(&mut self, sample: braking::Sample, start: f64) {
        self.brake_fraction = sample.brake_fraction;
        if let Some(step) = self
            .longitudinal_step
            .as_mut()
            .and_then(|s| s.native.as_mut())
        {
            step.brake_fraction = sample.brake_fraction;
            step.peak_decel_mps2 = sample.peak_decel;
            step.applied_decel_mps2 = sample.decel_mps2;
            step.stop_time_s = sample.stop_time_s.map(|s| start + s);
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
    pub pedestrians: Vec<NetworkPedestrian>,
    pub hazards: Vec<RoadHazard>,
    pub ego: Option<NetworkVehicle>,
    red: BTreeSet<usize>,
    pub crossing_permitted: BTreeSet<u32>,
}

impl Frame {
    pub fn stop(&self, lane: &DirectedLane) -> Option<f64> {
        self.red.contains(&lane.index).then(|| signal_stop(lane))
    }

    // Constant-speed prediction stays on the observed lane. A hidden driver's
    // route, acceleration and lane changes are never read to fill in gaps.
    pub fn occupants(&self, world: &OpenWorldTraffic) -> Vec<Vec<Occupant>> {
        let age = world.event_time - self.time.unwrap_or(world.event_time);
        let mut lanes = vec![Vec::new(); world.network.driving_lanes.len()];
        for &(lane, (id, s, speed)) in &self.cars {
            lanes[lane].push((id, s + age * speed, speed));
        }
        lanes
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Driver {
    custom: Option<NativeConfig>,
    next_sample: f64,
    pending: VecDeque<Arc<Frame>>,
    pub frame: Arc<Frame>,
    records: BTreeMap<u64, NativeObservation>,
    first_request: Option<f64>,
    first_brake: Option<f64>,
    emergency: Option<StopReason>,
}

pub(super) struct DrivingConditions {
    pub friction: f64,
    pub dt: f64,
    pub pressure: f64,
    pub leader_speed: f64,
    pub parameters: TrafficModelParams,
}

impl Driver {
    pub fn actuate(
        &mut self,
        world: &OpenWorldTraffic,
        step: &mut LongitudinalStep,
        conditions: DrivingConditions,
    ) -> braking::Motion {
        let DrivingConditions {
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
        // A signed external command remains in force until the sub-step stop.
        if let Some(action) = step.agent_action {
            command = command.min(action.acceleration_mps2);
        }
        // Commit to a stop for an imminent obstacle. The request and the
        // actuator limit remain independent even in an infeasible situation.
        let urgent = parameters.comfort_decel * 1.5;
        self.emergency = step.stop_reason.filter(|&reason| {
            step.agent_action.is_none()
                && matches!(
                    reason,
                    StopReason::Hazard | StopReason::Pedestrian | StopReason::ExternalEgo
                )
                && speed > 0.0
                && (self.emergency == Some(reason) || speed.powi(2) >= 2. * urgent * stop)
        });
        if self.emergency.is_some() {
            command = -config.emergency_decel;
        }
        let requested = (-command).clamp(0.0, config.emergency_decel);
        if requested > 0.0 {
            self.first_request.get_or_insert(world.event_time);
        }
        step.emergency_braking |= requested > urgent;
        step.requested_speed = (speed + command.max(-config.emergency_decel) * dt).max(0.);
        step.native = Some(NativeStep {
            observation_time_s: self.frame.time,
            first_brake_request_s: self.first_request,
            brake_start_s: self.first_brake,
            physical_limit_mps2: config.physical_limit(friction),
            required_decel_mps2: required,
            requested_decel_mps2: requested,
            available_distance_m: target.is_finite().then_some(target),
            ..Default::default()
        });
        braking::integrate(config, friction, speed, pressure, command, dt)
    }

    pub fn finish(&mut self, step: &NativeStep) {
        self.first_brake = step.brake_start_s;
    }

    pub fn reset(&mut self) {
        *self = Self {
            custom: self.custom,
            ..Default::default()
        };
    }
    pub fn config(&self, world: &OpenWorldTraffic) -> NativeConfig {
        self.custom.unwrap_or(world.config.native)
    }

    pub fn observe(
        &mut self,
        world: &OpenWorldTraffic,
        car: &NetworkVehicle,
    ) -> Result<(), CoreError> {
        let config = self.config(world).perception;
        let now = world.event_time;
        let sampling = now + 1e-10 >= self.next_sample;
        let mut frame = Frame {
            time: Some(now),
            ..Frame::default()
        };
        let mut previous = std::mem::take(&mut self.records);
        let mut track = |id, visible| {
            let mut row = previous.remove(&id).unwrap_or(NativeObservation {
                id,
                ..Default::default()
            });
            row.visible = visible;
            row.available = false;
            if visible {
                row.first_visible_s.get_or_insert(now);
                if sampling {
                    row.first_detected_s.get_or_insert(now);
                }
            }
            self.records.insert(id, row);
            sampling && visible
        };
        for other in world.road_users().filter(|v| v.id != car.id) {
            if !track(other.id, world.observes_vehicle(car, other, config)) {
                continue;
            }
            if world.ego_external_physics && other.id == world.vehicles[0].id {
                frame.ego = Some(other.clone());
            } else {
                let occupant = (other.id, other.s_along_lane, other.speed);
                frame.cars.push((other.lane_index, occupant));
                if let Some(change) = other.lane_change {
                    frame.cars.push((change.target_lane, occupant));
                }
            }
        }
        for other in world.pedestrians.iter().chain(&world.sidewalk_cyclists) {
            if track(other.id, world.observes_pedestrian(car, other, config)) {
                // A crossing indication is sampled with the visible waiting
                // pedestrian, so its later change cannot leak into an old frame.
                if let crate::PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } =
                    other.behavior
                    && let Some(crossing) = &world.pedestrian_crossings[crosswalk_id as usize]
                    && crossing.color(&world.signals) == crate::SignalColor::Green
                {
                    frame.crossing_permitted.insert(crosswalk_id);
                }
                frame.pedestrians.push(other.clone());
            }
        }
        for other in &world.hazards {
            if track(other.id, world.observes_hazard(car, other, config)) {
                frame.hazards.push(other.clone());
            }
        }
        if sampling {
            let lane = &world.network.driving_lanes[car.lane_index];
            let lanes = [
                Some(lane.index),
                lane.left_adjacent_lane,
                lane.right_adjacent_lane,
            ];
            for i in lanes
                .into_iter()
                .flatten()
                .chain(lane.successors.iter().copied())
            {
                let target = &world.network.driving_lanes[i];
                if target.signal_junction_id.is_none() {
                    continue;
                }
                let mut point = world.network.sample_lane_pose(i, target.length)?.position;
                point.z += 3.0;
                if world.can_observe(car, point, None, config)
                    && red_or_yellow_stop(target, &world.signals).is_some()
                {
                    frame.red.insert(i);
                }
            }
            self.pending.push_back(Arc::new(frame));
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
        let f = &self.frame;
        for id in f
            .cars
            .iter()
            .map(|(_, v)| v.0)
            .chain(f.ego.iter().map(|v| v.id))
            .chain(f.pedestrians.iter().map(|v| v.id))
            .chain(f.hazards.iter().map(|v| v.id))
        {
            if let Some(row) = self.records.get_mut(&id) {
                row.available = true;
            }
        }
        Ok(())
    }
}

impl OpenWorldTraffic {
    fn native_driver(&self, id: u64) -> Result<Option<&Driver>, CoreError> {
        if !self
            .vehicles
            .iter()
            .skip(usize::from(self.ego_external_physics))
            .any(|v| v.id == id)
        {
            return Err(parameter_error(
                "vehicle_id",
                "expected an automatic motor vehicle",
            ));
        }
        Ok(self.native_drivers.get(&id))
    }

    pub fn native_config(&self, vehicle_id: Option<u64>) -> Result<NativeConfig, CoreError> {
        let driver = match vehicle_id {
            Some(id) => self.native_driver(id)?,
            None => None,
        };
        Ok(driver.map_or(self.config.native, |d| d.config(self)))
    }

    /// A fleet-wide change also replaces any per-vehicle overrides.
    pub fn set_native_config(
        &mut self,
        vehicle_id: Option<u64>,
        config: NativeConfig,
    ) -> Result<(), CoreError> {
        config.validate()?;
        if let Some(id) = vehicle_id {
            let current = self.native_config(Some(id))?;
            if current != config {
                self.native_drivers.insert(
                    id,
                    Driver {
                        custom: Some(config),
                        ..Driver::default()
                    },
                );
            }
        } else if self.config.native != config
            || self.native_drivers.values().any(|d| d.custom.is_some())
        {
            self.config.native = config;
            self.native_drivers.clear();
        }
        Ok(())
    }

    pub fn native_observations(
        &self,
        vehicle_id: u64,
    ) -> Result<Vec<NativeObservation>, CoreError> {
        Ok(self
            .native_driver(vehicle_id)?
            .map(|d| d.records.values().copied().collect())
            .unwrap_or_default())
    }

    pub fn native_impacts(&self) -> &[NativeImpact] {
        &self.last_impacts
    }
}
