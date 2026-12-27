mod courtesy;

pub(super) use courtesy::MergeRequest;

use crate::TrafficModelPreset;
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, normalize_angle};
use crate::signal::JunctionSignalController;
use crate::simulation::models::sumo::{Integration, Leader};
use crate::simulation::models::{DriverProfile, DriverStyle, TrafficModelParams};

use super::geometry::blend_point;
use super::traffic::{LaneOccupants, Occupant, red_or_yellow};
use super::{DirectedLane, LaneChange, RoadNetwork, Vehicle, World};

// Driver model clearances at launch, measured independently on each
// centerline. They are simulation parameters, not road design minima.
use crate::network::lane_permissions::{MERGE_BUFFER_M, MIN_CHANGE_ROOM_M, TARGET_ROOM_M};
const MERGE_RESERVE_M: f64 = MIN_CHANGE_ROOM_M + MERGE_BUFFER_M;
const SIGNAL_LEAD_S: f64 = 0.35;
const NATIVE_SIGNAL_S: f64 = 0.8;
// Even a low-speed merge needs longitudinal runout. Keep room for
// signalling and the stop-line margin within a 12 m launch window.
pub(super) const MIN_SWEEP_M: f64 = 9.;
pub(super) const COOLDOWN_S: f64 = 3.5;
const STOPPED_S: f64 = 4.0;
const MAX_VIEW_AGE_S: f64 = 1.0;
const PROBE_STEP_M: f64 = 2.0;

fn rear_lookback(limit: f64, speed: f64, age: f64, horizon: f64, headway: f64) -> f64 {
    limit * age + (limit * headway).max((limit - speed).max(0.) * horizon)
}

// Express upstream stations on the target axis. Visit the closest path
// first so a shared predecessor or a roundabout is only examined once.
pub(super) fn approaches<'a>(
    network: &'a RoadNetwork,
    target: &DirectedLane,
    range: f64,
) -> Vec<(&'a DirectedLane, f64)> {
    use std::{
        cmp::Reverse,
        collections::{BTreeSet, BinaryHeap},
    };
    let mut pending = BinaryHeap::from([Reverse((0u64, target.index))]);
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    while let Some(Reverse((bits, id))) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let lane = &network.driving_lanes[id];
        let offset = f64::from_bits(bits) + if id == target.index { 0. } else { lane.length };
        if id != target.index {
            result.push((lane, offset));
        }
        if offset < range {
            for &previous in &lane.predecessors {
                pending.push(Reverse((offset.to_bits(), previous)));
            }
        }
    }
    result
}

/// Contiguous sight distance on a neighboring lane, measured at sample time.
#[derive(Debug, Clone, Copy)]
pub(super) struct LaneView {
    lane: usize,
    rear: f64,
    front: f64,
}

impl World {
    pub(super) fn sample_lane_views(
        &self,
        car: &Vehicle,
        config: super::PerceptionConfig,
        vision: &super::visibility::Vision<'_>,
        obstruction: bool,
    ) -> Result<Vec<LaneView>, CoreError> {
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let mut views = Vec::new();
        if car.lane_change.is_some() || car.lane_change_cooldown_s > MAX_VIEW_AGE_S {
            return Ok(views);
        }
        // An assigned trip can only use the planned side until a review.
        // Keep both sides when a new decision can still use this sample.
        let planned = car.planned_change(&self.map.network);
        let horizon = native_duration(car.driver_profile.style) + NATIVE_SIGNAL_S;
        let committed = car.motor_trip().is_some()
            && !car.review_due(self.scenario.event_time + MAX_VIEW_AGE_S + 1e-9);
        for index in [lane.left_adjacent_lane, lane.right_adjacent_lane]
            .into_iter()
            .flatten()
        {
            if committed && !obstruction && planned != Some(index) {
                continue;
            }
            let target = &self.map.network.driving_lanes[index];
            let station = lane.parallel_station(target, car.s_along_lane);
            // Test the near side of a car, as in observes_vehicle. Stop at the
            // first blind interval even if the road becomes visible again.
            let visible = |index, s| -> Result<bool, CoreError> {
                let pose = self.map.network.sample_lane_pose(index, s)?;
                let (sin, cos) = pose.yaw.sin_cos();
                let mut point = pose.position;
                let offset =
                    (car.pose.position.y - point.y) * cos - (car.pose.position.x - point.x) * sin;
                let side = 0.5 * self.config.vehicle_width * offset.signum();
                point.x -= side * sin;
                point.y += side * cos;
                point.z += 0.8 * self.config.vehicle_height;
                Ok(vision.sees_lane(point))
            };
            if !visible(index, station)? {
                continue;
            }
            // Bound the scan by the maneuver envelope. A reused frame must
            // also cover travel between sensing and the decision.
            let params = driver_parameters(self.traffic_model_params(), car.driver_profile);
            let margin = car.dimensions(self.config).0 + params.min_gap_m;
            let age = if config.sample_period_s == 0. && config.reaction_delay_s == 0. {
                0.
            } else {
                MAX_VIEW_AGE_S
            };
            let top = car.speed + params.max_accel * age;
            let rear = margin
                + rear_lookback(
                    target.speed_limit_at(station),
                    car.speed,
                    age,
                    horizon,
                    params.time_headway_s,
                );
            let front = margin + top * (age + horizon);
            let scan = |direction: f64, distance: f64| -> Result<f64, CoreError> {
                let mut end = station;
                let steps = (distance / PROBE_STEP_M).ceil().min(60.) as u32;
                for step in 1..=steps {
                    let s = (station + direction * PROBE_STEP_M * f64::from(step))
                        .clamp(0., target.length);
                    if s == end || !visible(index, s)? {
                        break;
                    }
                    end = s;
                }
                Ok(end)
            };
            let mut behind = scan(-1., rear)?;
            if !target.predecessors.is_empty()
                && behind == 0.
                && (obstruction || planned == Some(index))
                && rear > station
            {
                // A section boundary is not a blind spot. Probe every approach
                // that could feed a follower into this short target lane.
                behind = station - rear;
                for (previous, offset) in approaches(&self.map.network, target, rear - station) {
                    let mut at = previous.length;
                    while at > 0. && at - offset > behind {
                        let next = (at - PROBE_STEP_M).max(0.);
                        if !visible(previous.index, next)? {
                            behind = behind.max(at - offset);
                            break;
                        }
                        at = next;
                    }
                }
            }
            views.push(LaneView {
                lane: index,
                rear: behind,
                front: scan(1., front)?,
            });
        }
        Ok(views)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct LaneChangeMemory {
    keep_right: f64,
    lookahead_speed: f64,
    cooperation: Option<f64>,
    pub(super) merge_stop: Option<f64>,
}

fn maneuver(style: DriverStyle) -> (f64, f64, f64) {
    match style {
        DriverStyle::Cautious => (0.55, 0.48, 3.0),
        DriverStyle::Standard => (0.3, 0.28, 2.6),
        DriverStyle::Aggressive => (0.12, 0.16, 2.2),
        DriverStyle::SlowReaction => (0.4, 0.36, 2.9),
    }
}

// Native drivers allow about 1.3–2.1 m/s² peak lateral acceleration on
// a 3.5 m lane with a quintic transition. Reference presets retain their
// calibrated signalling and movement times.
fn native_duration(style: DriverStyle) -> f64 {
    match style {
        DriverStyle::Cautious => 4.,
        DriverStyle::Standard => 3.6,
        DriverStyle::Aggressive => 3.15,
        DriverStyle::SlowReaction => 3.9,
    }
}

// A lane section boundary need not be the end of a merging lane. Trace
// parallel continuations only while the route and lateral relation are clear.
#[derive(Clone, Copy)]
enum LaneDrop {
    Current(f64),
    Adjacent(f64),
}

impl RoadNetwork {
    fn lane_drop(&self, current: usize, adjacent: usize, lookahead: f64) -> Option<LaneDrop> {
        let mut a = &self.driving_lanes[current];
        let mut b = &self.driving_lanes[adjacent];
        let left = a.left_adjacent_lane == Some(adjacent);
        let mut end = a.length;
        let mut adjacent_end = b.length;
        // Bound traversal even on cyclic roads with very short sections.
        for _ in 0..16 {
            if a.is_junction_lane || b.is_junction_lane {
                break;
            }
            let mut here = self.motor_successors(a);
            let mut there = self.motor_successors(b);
            let (i, j) = match (here.next(), there.next()) {
                (None, Some(_)) => return Some(LaneDrop::Current(end)),
                (Some(_), None) => return Some(LaneDrop::Adjacent(adjacent_end)),
                (Some(i), Some(j)) if i != j && end < lookahead => (i, j),
                _ => break,
            };
            if here.next().is_some()
                || there.next().is_some()
                || a.signal_group.is_some()
                || b.signal_group.is_some()
            {
                break;
            }
            a = &self.driving_lanes[i];
            b = &self.driving_lanes[j];
            let neighbor = if left {
                a.left_adjacent_lane
            } else {
                a.right_adjacent_lane
            };
            if neighbor != Some(j) {
                break;
            }
            end += a.length;
            adjacent_end += b.length;
            if end > lookahead {
                break;
            }
        }
        None
    }
}

impl LaneChangeMemory {
    fn approach(&mut self, speed: f64, dt: f64) {
        self.cooperation = None;
        self.merge_stop = None;
        self.lookahead_speed =
            speed + (self.lookahead_speed - speed).max(0.0) * (1.0 - 0.1 * dt).max(0.0);
    }

    fn merge_seconds(self, remaining: f64, dt: f64) -> f64 {
        (remaining / (2. * self.lookahead_speed.max(1e-6))).max(dt)
    }

    fn merge_range(self, left: bool, length_with_gap: f64) -> f64 {
        let horizon = if left { 20.0 } else { 10.0 };
        horizon * self.lookahead_speed + 2.0 * length_with_gap
    }

    fn prefer_right(&mut self, dt: f64, seconds: f64, acceptance: f64) -> bool {
        // LC2013 quantizes its running score towards zero before each decision.
        // At default settings 5 s of unrestricted driving exhausts the threshold.
        self.keep_right = (self.keep_right * 100_000.0).floor() * 0.00001
            + dt * (2.0 * (seconds / acceptance).clamp(0.0, 1.0) / 5.0);
        self.keep_right > 2.0
    }

    pub(super) fn speed_cap(self) -> f64 {
        self.cooperation.unwrap_or(f64::INFINITY)
    }
}

pub(super) fn driver_parameters(
    params: TrafficModelParams,
    profile: DriverProfile,
) -> TrafficModelParams {
    TrafficModelParams {
        time_headway_s: params.time_headway_s * profile.headway_scale,
        max_accel: params.max_accel * profile.accel_scale,
        comfort_decel: params.comfort_decel * profile.accel_scale,
        ..params
    }
}

#[derive(Default)]
pub(super) struct Neighbors {
    pub ahead: Option<Occupant>,
    behind: Option<Occupant>,
}

impl Neighbors {
    fn observed_gap_safe(
        &self,
        target: &DirectedLane,
        vehicle: &Vehicle,
        frame: &super::native::Frame,
        world: &World,
        horizon: f64,
        params: TrafficModelParams,
    ) -> bool {
        let Some(time) = frame.time else {
            return false;
        };
        let age = world.scenario.event_time - time;
        if age > MAX_VIEW_AGE_S + 1e-9 {
            return false;
        }
        let length = vehicle.dimensions(world.config).0;
        let Some(view) = frame.lane_views.iter().find(|v| v.lane == target.index) else {
            return false;
        };
        let s = world.map.network.driving_lanes[vehicle.lane_index]
            .parallel_station(target, vehicle.s_along_lane);
        let speed = vehicle.speed;
        // Outside the observed interval assume a stopped leader and a follower
        // at the lane limit. A detected neighbor can itself end the sightline.
        let margin = length + params.min_gap_m;
        let mut front = s + margin + speed * horizon;
        let mut rear = s
            - margin
            - rear_lookback(
                target.speed_limit_at(s),
                speed,
                age,
                horizon,
                params.time_headway_s,
            );
        // Gaps use the projected positions now. Visibility was measured at
        // frame.time, so clip its required interval to each sampled bumper.
        // Using a projected bumper would require seeing through the leader
        // and would skip blind space in front of an approaching follower.
        let edge = 0.5 * length + PROBE_STEP_M;
        if let Some((id, position, v)) = self.ahead {
            let dv = (9.81 * age).min(v);
            if frame.remembered.contains_key(&id)
                || position - s < margin + dv * age + (speed - v + dv).max(0.) * horizon
            {
                return false;
            }
            let sampled_station = position - v * age;
            front = front.min(sampled_station - edge);
        }
        if let Some((id, position, v)) = self.behind {
            let dv = params.max_accel * age;
            if frame.remembered.contains_key(&id)
                || s - position < margin + 0.5 * dv * age + (v + dv - speed).max(0.) * horizon
            {
                return false;
            }
            let sampled_station = position - v * age;
            rear = rear.max(sampled_station + edge);
        }
        if target.predecessors.is_empty() {
            rear = rear.max(0.);
        }
        if vehicle.planned_change(&world.map.network) == Some(target.index) {
            // The longitudinal controller keeps the vehicle inside both
            // lane ends until the lane change has physically completed.
            front = front.min(target.length);
        }
        view.rear <= rear && view.front >= front
    }

    pub(super) fn at(lane: &[Occupant], vehicle_id: u64, at: f64) -> Self {
        let mut neighbors = Self::default();
        for &(id, station, speed) in lane {
            if id == vehicle_id {
                continue;
            }
            let other = (id, station, speed);
            if station >= at {
                if neighbors
                    .ahead
                    .is_none_or(|(_, nearest, _)| station < nearest)
                {
                    neighbors.ahead = Some(other);
                }
            } else if neighbors
                .behind
                .is_none_or(|(_, nearest, _)| station > nearest)
            {
                neighbors.behind = Some(other);
            }
        }
        neighbors
    }

    // A change reserves the adjacent lane immediately. A compiled cut can
    // put its nearest follower just upstream of station zero. Keep the gap in
    // the target lane's coordinates and use the same observed occupants.
    fn target_gap(
        target: &DirectedLane,
        network: &RoadNetwork,
        occupants: &LaneOccupants,
        vehicle_id: u64,
        at: f64,
    ) -> Self {
        let mut gap = Self::at(&occupants[target.index], vehicle_id, at);
        if !target.predecessors.is_empty() && gap.behind.is_none() && at < 60. {
            for (upstream, offset) in approaches(network, target, 60. - at) {
                if let Some((id, s, v)) =
                    Self::at(&occupants[upstream.index], vehicle_id, f64::INFINITY).behind
                    && gap
                        .behind
                        .is_none_or(|(_, previous, _)| s - offset > previous)
                {
                    gap.behind = Some((id, s - offset, v));
                }
            }
        }
        gap
    }

    pub(super) fn leader(&self, station: f64, cruise: f64) -> (f64, f64) {
        self.ahead.map_or((f64::INFINITY, cruise), |(_, s, speed)| {
            (s - station, speed)
        })
    }
}

impl World {
    // A short mandatory opening still needs a feasible launch after
    // waiting for a gap. Use the compact timing only for that opening.
    fn native_change_timing(&self, car: &Vehicle) -> (f64, f64) {
        let style = car.driver_profile.style;
        let duration = native_duration(style);
        let horizon = duration + NATIVE_SIGNAL_S;
        let lane = &self.map.network.driving_lanes[car.lane_index];
        if let Some(target) = car.planned_change(&self.map.network).or(lane.merge_into)
            && (lane.length - car.s_along_lane < car.speed * horizon + TARGET_ROOM_M
                || !self.may_change_lane(car, target, horizon))
        {
            return (maneuver(style).2, SIGNAL_LEAD_S);
        }
        (duration, NATIVE_SIGNAL_S)
    }

    pub(super) fn apparent_decel(&self, car: &Vehicle) -> f64 {
        let params = if car.is_cyclist() {
            super::cyclists::parameters()
        } else {
            driver_parameters(self.traffic_model_params(), car.driver_profile)
        };
        params.comfort_decel * self.effective_friction_at(car.pose.position)
    }

    // A trip specifies which lane to reach. Within a continuous legal opening
    // the driver decides when to start looking for a gap. Do not pass up an
    // earlier opening across a solid line, or postpone an explicit merge.
    fn prepare_trip_change(
        &self,
        car: &Vehicle,
        occupants: &LaneOccupants,
        target: usize,
        horizon: f64,
    ) -> bool {
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let path = car.motor_trip().unwrap().remaining();
        let window = self
            .map
            .lane_permissions
            .deadline(&self.map.network, path)
            .unwrap();
        let s = car.s_along_lane;
        if lane.merge_into.is_some()
            || s < window.first_start
            || !lane.permits_motor_interval(s, window.last_start.max(s))
        {
            return true;
        }
        // Estimate approach speed even when starting from rest. Reserve
        // signalling, gap search, and the cooldown before each extra shift.
        let profile = car.driver_profile;
        let approach = car
            .speed
            .max(self.config.cruise_speed_mps.min(lane.speed_limit_at(s)));
        let shifts = path
            .windows(2)
            .take_while(|pair| {
                self.map
                    .lane_permissions
                    .openings(pair[0], pair[1])
                    .next()
                    .is_some()
            })
            .count();
        let lookahead = horizon
            + profile.reaction_delay_s
            + 4. * profile.headway_scale
            + (shifts.saturating_sub(1) as f64) * (COOLDOWN_S + horizon);
        let prepare = (approach * lookahead).max(2. * MIN_CHANGE_ROOM_M);
        if window.last_start - s <= prepare {
            return true;
        }
        // Only the driver's own view can bring the decision forward.
        let other = &self.map.network.driving_lanes[target];
        [(lane.index, s), (target, lane.parallel_station(other, s))]
            .into_iter()
            .any(|(index, at)| {
                Neighbors::at(&occupants[index], car.id, at)
                    .ahead
                    .is_some_and(|(_, pos, speed)| speed < 0.5 * approach && pos - at <= prepare)
            })
    }

    pub(super) fn plan_lane_change(
        &self,
        vehicle: &mut Vehicle,
        occupants: &LaneOccupants,
        signals: &JunctionSignalController,
        view: Option<&super::native::Frame>,
        dt: f64,
        requested: Option<usize>,
    ) -> Result<(), CoreError> {
        let params = driver_parameters(self.traffic_model_params(), vehicle.driver_profile);
        let grip = self.effective_friction_at(vehicle.pose.position);
        let sumo = self.traffic_model().sumo_driver(params, grip);
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        if sumo.is_none()
            || vehicle.is_cyclist()
            || vehicle.lane_change.is_some()
            || (lane.left_adjacent_lane.is_none() && lane.right_adjacent_lane.is_none())
        {
            vehicle.lc2013 = LaneChangeMemory::default();
        } else {
            vehicle.lc2013.approach(vehicle.speed, dt);
        }
        if vehicle.is_cyclist() || vehicle.lane_change.is_some() || vehicle.lateral.is_some() {
            return Ok(());
        }
        let adjacent = [lane.left_adjacent_lane, lane.right_adjacent_lane];
        let adjacent = adjacent
            .into_iter()
            .flatten()
            .map(|index| &self.map.network.driving_lanes[index]);
        let style = vehicle.driver_profile.style;
        let (politeness, threshold, reference_duration) = maneuver(style);
        let (duration, signal_lead_s) = if view.is_some() {
            self.native_change_timing(vehicle)
        } else {
            (reference_duration, SIGNAL_LEAD_S)
        };
        let station = vehicle.s_along_lane;
        let speed = vehicle.speed;
        let horizon = duration + signal_lead_s;
        let permitted =
            |target: &DirectedLane| self.may_change_lane(vehicle, target.index, horizon);
        let remaining = lane.length - station;
        let is_approach = |lane: &DirectedLane| {
            lane.successors
                .iter()
                .any(|&index| self.map.network.driving_lanes[index].is_junction_lane)
        };

        if requested.is_none()
            && vehicle.planned_successor.is_none()
            && (25.0..=60.0).contains(&remaining)
            && adjacent
                .clone()
                .any(|target| permitted(target) && is_approach(target))
        {
            let mut routes: Vec<_> = std::iter::once(lane)
                .chain(adjacent.clone().filter(|target| permitted(target)))
                .flat_map(|lane| self.map.network.motor_successors(lane))
                .filter(|&index| {
                    self.map.network.driving_lanes[index].is_junction_lane
                        && !self.map.network.driving_lanes[index].bicycle_only
                })
                .collect();
            routes.sort_unstable();
            routes.dedup();
            if routes.iter().any(|index| !lane.successors.contains(index)) {
                let mut rng = DeterministicRng::from_seed_and_entity(lane.index as u64, vehicle.id);
                vehicle.planned_successor =
                    Some(routes[(rng.next_u64() % routes.len() as u64) as usize]);
            }
        }
        // An open boundary ends a trip. An ending lane with a legal
        // parallel continuation instead needs space to wait for a gap.
        let dropping = lane.merge_into.is_some()
            || sumo.is_some()
                && !lane.is_junction_lane
                && remaining >= MIN_CHANGE_ROOM_M
                && self.map.network.motor_successors(lane).next().is_none()
                && adjacent.clone().any(|target| {
                    let target_s = lane.parallel_station(target, station);
                    !target.bicycle_only
                        && target.length - target_s >= TARGET_ROOM_M
                        && !target.is_junction_lane
                        && target.can_traverse_from(target_s)
                        && !is_approach(target)
                        && self.map.network.motor_successors(target).next().is_some()
                        && self.may_change_lane(vehicle, target.index, horizon)
                });
        // Explicit advance merges use the last permitted window in the motion planner.
        if dropping && lane.merge_into.is_none() {
            vehicle.lc2013.merge_stop = Some((remaining - MERGE_RESERVE_M).max(0.0));
        }
        if vehicle.lane_change_cooldown_s > 0.0
            || vehicle.departure_delay_s.is_some()
            || remaining < MIN_CHANGE_ROOM_M
        {
            return Ok(());
        }
        if view.is_some()
            && let Some(target) = vehicle.planned_change(&self.map.network)
            && !self.prepare_trip_change(vehicle, occupants, target, horizon)
        {
            return Ok(());
        }
        let carla_tm = self.traffic_model() == crate::TrafficModelPreset::CarlaTm;
        let (politeness_scale, threshold_scale) = if carla_tm {
            // Preserve the CarlaTm calibration at its default aggression of 1.4.
            (0.63, 0.7)
        } else {
            (1.0, 1.0)
        };
        let politeness = politeness * (politeness_scale / params.lane_change_aggression);
        let threshold = threshold * (threshold_scale / params.lane_change_aggression);
        // During a mandatory merge the longitudinal planner already stops
        // short of both lane ends while lateral motion completes.
        if !dropping
            && vehicle.planned_change(&self.map.network).is_none()
            && remaining < speed * horizon + 7.0
        {
            return Ok(());
        }
        let here = Neighbors::at(&occupants[lane.index], vehicle.id, station);
        let dimensions = vehicle.dimensions(self.config);
        let length = dimensions.0;
        let desired = |lane: &DirectedLane, car: &Vehicle, s: f64| {
            let limit = self.signals.lane_signs[lane.index].limit_at(lane, s);
            if carla_tm && !car.is_cyclist() {
                car.carla_tm_cruise(limit, params.speed_diff_pct)
            } else {
                limit.min(self.config.cruise_speed_mps * car.driver_profile.speed_scale)
            }
        };
        let source_cruise = desired(lane, vehicle, station);
        let source_gap = here.leader(station, source_cruise).0;
        // Native drivers estimate follower behavior using their own profile
        // and sampled kinematics. Other presets know each driver's profile.
        let predict = |state: Occupant, lane: &DirectedLane, front: Option<Occupant>| {
            let (id, position, velocity) = state;
            let profile_id = if view.is_some() { vehicle.id } else { id };
            let car = self.vehicle_by_id(profile_id).expect("known lane occupant");
            let cruise = desired(lane, car, position);
            let grip = self.effective_friction_at(car.pose.position);
            let mut p = if car.is_cyclist() {
                super::cyclists::parameters()
            } else {
                driver_parameters(self.traffic_model_params(), car.driver_profile)
            };
            let model = if car.is_cyclist() {
                TrafficModelPreset::IdmStandard
            } else {
                self.traffic_model()
            };
            let lead = front.map(|(id, s, v)| {
                let other = if view.is_some() {
                    None
                } else {
                    self.vehicle_by_id(id)
                };
                let clearance = 0.5
                    * (car.dimensions(self.config).0
                        + other.map_or(length, |o| o.dimensions(self.config).0));
                Leader {
                    gap: s - position - clearance,
                    speed: v,
                    apparent_decel: other
                        .map_or(p.comfort_decel * grip, |o| self.apparent_decel(o)),
                }
            });
            let gap = lead.map_or(f64::INFINITY, |l| l.gap);
            let relative = velocity - lead.map_or(cruise, |l| l.speed);
            let driver = model.sumo_driver(p, grip);
            let accel = if model == TrafficModelPreset::CarlaTm {
                p.min_gap_m = car.carla_tm_margin(p.min_gap_m);
                let effective = TrafficModelParams {
                    comfort_decel: p.comfort_decel * grip,
                    ..p
                };
                let (id, v) = front.map_or((0, cruise), |(id, _, v)| (id, v));
                let (speed, _) = car.carla_tm_controller().drive(
                    velocity,
                    cruise,
                    (gap, v, id),
                    f64::INFINITY,
                    effective,
                    dt,
                );
                (speed - velocity) / dt
            } else if let Some(driver) = driver
                && model == TrafficModelPreset::Krauss
            {
                (driver
                    .follow(Integration::Ballistic, velocity, cruise, lead, dt)
                    .speed
                    - velocity)
                    / dt
            } else {
                p.compute_idm_acceleration(velocity, cruise, gap, relative, grip)
            };
            let mut required = p.min_gap_m.max(1.0) + relative.max(0.0) * 0.6;
            if let (Some(driver), Some(lead)) = (driver, lead) {
                required =
                    required.max(driver.secure_gap(velocity, lead.speed, lead.apparent_decel));
            }
            (
                accel,
                gap >= required && accel >= -p.comfort_decel * grip,
                lead,
            )
        };
        let current = (vehicle.id, station, speed);
        let source_accel = predict(current, lane, here.ahead).0;
        let stalled = view.is_none()
            && here.ahead.is_some_and(|(id, s, _)| {
                s - station - length <= 30.0
                    && self
                        .vehicle_by_id(id)
                        .is_some_and(|car| car.stopped_s >= STOPPED_S)
            });
        let color_stop = |target: &DirectedLane| {
            view.map_or_else(
                || red_or_yellow(target, signals),
                |v| v.red_or_yellow(target),
            )
        };
        let hazard_gap = self.hazard_distance(
            view,
            self.map.network.sample_lane_pose(lane.index, station)?,
            dimensions,
        );
        let blocked = stalled || hazard_gap <= 30.0;
        // Brake first if the front would reach the obstruction during
        // signalling or before even a low-speed sweep can clear the lane.
        if view.is_some()
            && (hazard_gap < speed * signal_lead_s + 0.75 * MIN_SWEEP_M
                || speed.powi(2) >= 3. * params.comfort_decel * grip * hazard_gap)
        {
            return Ok(());
        }
        let current_red = color_stop(lane);
        let lookahead =
            station + vehicle.lc2013.merge_range(true, length + params.min_gap_m) + speed * dt;
        let mut best = None;
        for target in adjacent {
            // A steady stream can otherwise starve a stopped merge queue.
            // Make room for its front vehicle only, when a comfortable
            // stop is still possible. The joining driver checks both gaps
            // independently. A sampled driver cannot see the wait timer.
            if target.merge_into == Some(lane.index)
                && view.is_none()
                && let Some(&(id, s, _)) = occupants[target.index]
                    .iter()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                && let Some(joining) = self.vehicle_by_id(id)
                && joining.stopped_s > 0.
                && joining.lane_change.is_none()
                && joining.accident.is_none()
                && joining.carla_tm_lane_changes()
                && self.may_change_lane(joining, lane.index, horizon)
            {
                let ahead = target.parallel_station(lane, s) - station;
                let clearance =
                    0.5 * (length + joining.dimensions(self.config).0) + params.min_gap_m;
                let room = ahead - clearance;
                if room >= speed * speed / (2. * params.comfort_decel * grip)
                    && here.ahead.is_none_or(|(_, next, _)| next - station > ahead)
                {
                    vehicle.lc2013.merge_stop = Some(room);
                }
            }
            // Follow the selected path through a taper. A second lateral
            // manoeuvre here would reserve a third lane while the two
            // converging paths are already sharing pavement.
            if lane.taper_lane.is_some()
                || target.taper_lane.is_some()
                || target.merge_into.is_some()
                || lane.merge_into.is_some_and(|i| i != target.index)
            {
                continue;
            }
            let target_s = lane.parallel_station(target, station);
            let projected = (vehicle.id, target_s, speed);
            let drop = sumo.and_then(|_| {
                self.map
                    .network
                    .lane_drop(lane.index, target.index, lookahead)
            });
            if let Some(driver) = sumo
                && let Some(LaneDrop::Adjacent(end)) = drop
                && !is_approach(lane)
                && !target.bicycle_only
                && target.can_traverse_from(target_s)
                && !current_red
                && let Some((id, s, v)) = Neighbors::at(&occupants[target.index], vehicle.id,target_s).ahead
                // A car processed earlier may already have reserved our lane.
                // Normal following will handle it in the longitudinal pass.
                && here.ahead.is_none_or(|front| front.0 != id)
                && let Some(joining) = self.vehicle_by_id(id)
                && joining.lane_change.is_none()
                && joining.planned_successor.is_none()
                && joining.departure_delay_s.is_none()
                && !color_stop(target)
                && !joining.is_cyclist()
                && joining.lane_index == target.index
                && joining.lane_change_cooldown_s <= dt
                && (target.left_adjacent_lane == Some(lane.index)
                    || target.right_adjacent_lane == Some(lane.index))
                && Neighbors::at(&occupants[lane.index], joining.id, target.parallel_station(lane,s))
                    .behind
                    .is_some_and(|other| other.0 == vehicle.id)
            {
                // Reconstruct the request from the same immutable snapshot as
                // the joining driver. Do not depend on vehicle iteration order.
                let join_horizon = maneuver(joining.driver_profile.style).2 + SIGNAL_LEAD_S;
                let mut memory = joining.lc2013;
                memory.approach(v, dt);
                let room = target.length - s - v * dt;
                let joining_s = target.parallel_station(lane, s);
                let gap = joining_s - station - 0.5 * (length + joining.dimensions(self.config).0);
                let lead_b = self.apparent_decel(joining);
                let enough_room = room >= 7.0 + v * join_horizon
                    || (end == target.length && room >= MIN_CHANGE_ROOM_M);
                if enough_room
                    && self.may_change_lane(joining, lane.index, join_horizon)
                    && end - s - v * dt
                        < memory.merge_range(
                            target.left_adjacent_lane == Some(lane.index),
                            length + params.min_gap_m,
                        )
                {
                    let (_, front_safe, front) = predict((id, joining_s, v), lane, here.ahead);
                    let seconds = memory.merge_seconds(end - s, dt);
                    let model = self
                        .traffic_model()
                        .sumo_driver(
                            driver_parameters(self.traffic_model_params(), joining.driver_profile),
                            self.effective_friction_at(joining.pose.position),
                        )
                        .expect("SUMO vehicle");
                    // Forecast a possible slowdown even when the two drivers
                    // are still travelling side by side.
                    let plan = model.merge_speed(v, end - s, seconds, front, dt);
                    // Even side-by-side vehicles can start opening a gap.
                    // The actual lane change still requires both secure gaps.
                    let joining = Leader {
                        gap,
                        speed: v,
                        apparent_decel: lead_b,
                    };
                    let advice = if gap < driver.secure_gap(speed, v, lead_b) {
                        driver.yield_speed(speed, joining, plan, seconds, dt)
                    } else if !front_safe {
                        Some(driver.preserve_gap_speed(speed, source_cruise, joining, plan, dt))
                    } else {
                        None
                    };
                    if let Some(cap) = advice {
                        vehicle.lc2013.cooperation = Some(cap.min(vehicle.lc2013.speed_cap()));
                    }
                }
            }
            if requested.is_some_and(|i| i != target.index)
                || !self.may_change_lane(vehicle, target.index, horizon)
                || !target.can_traverse_from(target_s)
                || target.length - target_s < TARGET_ROOM_M
                || (vehicle.planned_change(&self.map.network) != Some(target.index)
                    && (matches!(drop, Some(LaneDrop::Adjacent(_)))
                        || (target.successors.is_empty() && !lane.successors.is_empty())
                        || (is_approach(lane) && !is_approach(target))))
            {
                continue;
            }
            let target_red = color_stop(target);
            let merge = !is_approach(target)
                && vehicle.planned_successor.is_none()
                && !target_red
                && !current_red
                && matches!(drop, Some(LaneDrop::Current(end))
                    if end - station - speed * dt < vehicle.lc2013.merge_range(
                        lane.left_adjacent_lane == Some(target.index), length + params.min_gap_m));
            let required = requested == Some(target.index)
                || lane.merge_into == Some(target.index)
                || merge
                || vehicle.planned_successor.is_some_and(|index| {
                    !lane.successors.contains(&index) && target.successors.contains(&index)
                }) && (25.0..=60.0).contains(&remaining);
            if !required
                && (vehicle
                    .planned_successor
                    .is_some_and(|index| !target.successors.contains(&index))
                    || (remaining < 60.0 && (current_red || target_red)))
            {
                continue;
            }
            let target_pose = self.map.network.sample_lane_pose(target.index, target_s)?;
            if self.hazard_distance(view, target_pose, dimensions) <= 30.0 {
                continue;
            }
            let neighbors =
                Neighbors::target_gap(target, &self.map.network, occupants, vehicle.id, target_s);
            if let Some(frame) = view
                && !neighbors.observed_gap_safe(target, vehicle, frame, self, horizon, params)
            {
                continue;
            }
            let cruise = desired(target, vehicle, target_s);
            let front_gap = neighbors.leader(target_s, cruise).0;
            let (target_accel, front_safe, lead) = predict(projected, target, neighbors.ahead);
            if merge
                && let Some(LaneDrop::Current(end)) = drop
                && let Some(driver) = sumo
            {
                let seconds = vehicle.lc2013.merge_seconds(end - station, dt);
                let plan = driver.merge_speed(speed, end - station, seconds, lead, dt);
                let urgent = end - station
                    <= vehicle.lc2013.lookahead_speed * (horizon + params.time_headway_s)
                        + 2.0 * (length + params.min_gap_m);
                // In continuous lateral motion an equal-speed parallel car
                // is not a leader yet. Wait for urgency before dropping back.
                if !front_safe
                    && (urgent || lead.is_some_and(|front| front.gap >= 0. || front.speed < speed))
                {
                    vehicle.lc2013.cooperation = Some(plan.min(vehicle.lc2013.speed_cap()));
                }
                if neighbors.behind.is_some_and(|(id, s, v)| {
                    let rear_length = self
                        .vehicle_by_id(id)
                        .map_or(length, |c| c.dimensions(self.config).0);
                    v >= speed && target_s - s < 0.5 * (length + rear_length)
                }) && urgent
                {
                    let decel = (params.comfort_decel * grip)
                        .min(vehicle.lc2013.lookahead_speed / (2.0 * horizon));
                    let limit = (speed - decel * dt).max(0.0);
                    vehicle.lc2013.cooperation = Some(limit.min(vehicle.lc2013.speed_cap()));
                    continue;
                }
            }
            if !front_safe {
                continue;
            }
            let mut new_follower_delta = 0.0;
            if let Some(follower) = neighbors.behind {
                let (after, rear_safe, rear_lead) = predict(follower, target, Some(projected));
                // Reserving this lane immediately makes us the follower's
                // leader. Leave room for its next ballistic step as well.
                let rear_step = (follower.2 + 0.5 * after * dt).max(0.) * dt;
                if !rear_safe
                    || (merge
                        && rear_lead.is_some_and(|lead| {
                            lead.gap < rear_step + super::traffic::FOLLOW_CLEARANCE_M
                        }))
                {
                    continue;
                }
                new_follower_delta = after - predict(follower, target, neighbors.ahead).0;
            }
            let old_follower_delta = here.behind.map_or(0.0, |follower| {
                predict(follower, lane, here.ahead).0 - predict(follower, lane, Some(current)).0
            });
            let incentive = target_accel - source_accel
                + politeness * (new_follower_delta + old_follower_delta);
            let bypass = blocked
                && front_gap > source_gap.min(hazard_gap + length).min(30.0)
                && neighbors
                    .ahead
                    .is_none_or(|(_, s, v)| v >= 1.5 || s - target_s - length > 30.0);
            let mut keep_right = false;
            if let Some(driver) = sumo
                && lane.right_adjacent_lane == Some(target.index)
                && lane.road_s_direction * f64::from(lane.key.lane_id) < 0.0
                && !lane.is_junction_lane
                && !target.is_junction_lane
                && !current_red
                && !target_red
                && speed > 0.0
                && source_cruise > 0.0
                && cruise >= source_cruise - 5.0 / 3.6
                && target.length - target_s
                    > 2.0
                        * (10.0 * vehicle.lc2013.lookahead_speed
                            + 2.0 * (length + params.min_gap_m))
            {
                let acceptance = 7.0
                    * (source_cruise / self.signals.lane_signs[lane.index].limit_at(lane, station))
                    * speed.max(1.0);
                let brake = source_cruise
                    * (params.time_headway_s + source_cruise / (2.0 * params.comfort_decel * grip));
                let free = (target.length - brake).max(0.0);
                let mut seconds = free / source_cruise;
                if let Some(front) = lead
                    && front.speed < source_cruise
                {
                    let secure =
                        driver.secure_gap(source_cruise, front.speed, front.apparent_decel);
                    seconds =
                        seconds.min((front.gap - secure).min(free) / (source_cruise - front.speed));
                }
                keep_right = vehicle.lc2013.prefer_right(dt, seconds, acceptance);
            }
            if self.signals.lane_signs[lane.index].keep_right(station) && !required && !bypass {
                if lane.right_adjacent_lane != Some(target.index) {
                    continue;
                }
                keep_right = front_gap > speed * params.time_headway_s + params.min_gap_m
                    && target_accel >= -params.comfort_decel;
            }
            let priority = if required {
                2
            } else if bypass {
                1
            } else {
                0
            };
            // A free leader and its follower used to signal together:
            // the leader's only incentive was that the follower could
            // accelerate in its absence. Require a real speed advantage
            // for a discretionary pass, and let a starting queue settle.
            if view.is_some()
                && priority == 0
                && !keep_right
                && (speed < 2.
                    || target_accel <= source_accel
                    || (cruise <= source_cruise + 0.5
                        && here.ahead.is_none_or(|(_, _, v)| v >= source_cruise - 0.5)))
            {
                continue;
            }
            if (priority > 0 || keep_right || incentive > threshold)
                && best.is_none_or(|(old_priority, old_score, _)| {
                    priority > old_priority || (priority == old_priority && incentive > old_score)
                })
            {
                best = Some((priority, incentive, target.index));
            }
        }
        if let Some((_, _, target_lane)) = best {
            let change = LaneChange {
                source_lane: lane.index,
                target_lane,
                progress: 0.0,
                duration_s: duration,
                signal_lead_s,
            };
            if let Some(frame) = view
                && self.pedestrian_blocks_change(vehicle, change, frame, params.max_accel)?
            {
                return Ok(());
            }
            vehicle.lc2013 = LaneChangeMemory::default();
            vehicle.lane_change = Some(change);
        }
        Ok(())
    }

    pub(super) fn vehicle_by_id(&self, id: u64) -> Option<&Vehicle> {
        [&self.traffic.vehicles, &self.traffic.cyclists]
            .into_iter()
            .find_map(|users| {
                users
                    .binary_search_by_key(&id, |car| car.id)
                    .ok()
                    .map(|index| &users[index])
            })
    }

    pub(super) fn hazard_distance(
        &self,
        view: Option<&super::native::Frame>,
        pose: Pose3,
        dimensions: (f64, f64, f64),
    ) -> f64 {
        self.nearest_hazard(view, pose, dimensions).0
    }

    pub(super) fn nearest_hazard(
        &self,
        view: Option<&super::native::Frame>,
        pose: Pose3,
        (length, width, height): (f64, f64, f64),
    ) -> (f64, Option<u64>) {
        view.map_or(&self.environment.hazards, |v| &v.hazards)
            .iter()
            .filter_map(|hazard| {
                hazard
                    .stop_distance(pose, length, width, height)
                    .map(|d| (d, Some(hazard.id)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .unwrap_or((f64::INFINITY, None))
    }
}

impl LaneChange {
    // Integration and continuous contact detection must use exactly the
    // same progress, including partial steps at signal release or a stop.
    pub(super) fn at(self, motion: super::braking::Motion, t: f64, travel: f64) -> Self {
        let lead = self.signal_lead_s.min(t);
        let run = if lead > 0. {
            travel - motion.at(lead).travel_m
        } else {
            travel
        };
        let advance = ((t - lead) / self.duration_s).min(run.max(0.) / MIN_SWEEP_M);
        Self {
            progress: (self.progress + advance).min(1.),
            signal_lead_s: self.signal_lead_s - lead,
            ..self
        }
    }

    pub(super) fn target_station(self, network: &RoadNetwork, station: f64) -> f64 {
        network.driving_lanes[self.source_lane]
            .parallel_station(&network.driving_lanes[self.target_lane], station)
    }

    // At a crawl the path is determined by longitudinal travel alone.
    // After emergency braking, a straight projection may still point at
    // the obstruction even when the remaining lateral path is clear.
    pub(super) fn clear_at_crawl(
        self,
        world: &World,
        car: &Vehicle,
        frame: &super::native::Frame,
    ) -> Result<bool, CoreError> {
        let network = &world.map.network;
        let start = car.s_along_lane;
        let run = (1. - self.progress) * MIN_SWEEP_M;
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
                progress: (self.progress + d / MIN_SWEEP_M).min(1.),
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

    pub(super) fn pose(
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
        let progress = self.progress;
        let weight = progress.powi(3) * (10.0 + progress * (6.0 * progress - 15.0));
        let slope = 30.0 * (progress * (1.0 - progress)).powi(2);
        let (sin, cos) = source.yaw.sin_cos();
        let lateral = (target.position.y - source.position.y) * cos
            - (target.position.x - source.position.x) * sin;
        // d(offset)/ds stays finite through a stop and preserves the
        // vehicle's heading until it actually moves forward again.
        let heading = if native {
            (lateral * slope).atan2((speed * self.duration_s).max(MIN_SWEEP_M))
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
    pub(super) fn may_change_lane(&self, car: &Vehicle, target: usize, horizon: f64) -> bool {
        let lane = &self.map.network.driving_lanes[car.lane_index];
        if let Some(windows) = self.map.lane_permissions.merge_windows(lane.index) {
            let Some(window) = windows.iter().find(|w| {
                w.target == target
                    && car.s_along_lane >= w.first_start
                    && car.s_along_lane <= w.last_start
            }) else {
                return false;
            };
            // In the last opening, longitudinal planning already enforces
            // a stop before the next forbidden stripe. Earlier openings
            // and native actuators still require the full predicted sweep.
            if window.end == windows.last().unwrap().end
                && self.traffic_model() != crate::TrafficModelPreset::MovaraNative
            {
                return true;
            }
        }
        if self.map.lane_permissions.unrestricted(lane.index) {
            return true;
        }
        // Reserve enough longitudinal space for acceleration during signalling
        // and lateral motion, including a possible start from rest.
        let accel =
            super::lane_change::driver_parameters(self.traffic_model_params(), car.driver_profile)
                .max_accel;
        let travel = car.speed * horizon + 0.5 * accel * horizon * horizon;
        self.map
            .lane_permissions
            .allows(lane, target, car.s_along_lane, travel)
    }
}
