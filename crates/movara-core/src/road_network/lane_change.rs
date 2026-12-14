use crate::TrafficModelPreset;
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, normalize_angle};
use crate::signal_control::JunctionSignalController;
use crate::traffic_model::sumo::{Integration, Leader};
use crate::traffic_model::{DriverProfile, DriverStyle, TrafficModelParams};

use super::geometry::blend_point;
use super::traffic::{LaneOccupants, Occupant, red_or_yellow};
use super::{DirectedLane, LaneChange, NetworkVehicle, OpenWorldTraffic, RoadNetwork};

const MIN_CHANGE_ROOM_M: f64 = 12.0;
const SIGNAL_LEAD_S: f64 = 0.35;
pub(super) const COOLDOWN_S: f64 = 3.5;
const STOPPED_S: f64 = 4.0;
const MAX_VIEW_AGE_S: f64 = 1.0;
const PROBE_STEP_M: f64 = 2.0;
const LONGEST_CHANGE_S: f64 = 3.0 + SIGNAL_LEAD_S;

fn rear_lookback(limit: f64, speed: f64, age: f64, horizon: f64, headway: f64) -> f64 {
    limit * age + (limit * headway).max((limit - speed).max(0.) * horizon)
}

/// Contiguous sight distance on a neighboring lane, measured at sample time.
#[derive(Debug, Clone, Copy)]
pub(super) struct LaneView {
    lane: usize,
    rear: f64,
    front: f64,
}

impl OpenWorldTraffic {
    pub(super) fn sample_lane_views(
        &self,
        car: &NetworkVehicle,
        config: super::PerceptionConfig,
    ) -> Result<Vec<LaneView>, CoreError> {
        let lane = &self.network.driving_lanes[car.lane_index];
        let mut views = Vec::new();
        if car.lane_change.is_some() || car.lane_change_cooldown_s > MAX_VIEW_AGE_S {
            return Ok(views);
        }
        for index in [lane.left_adjacent_lane, lane.right_adjacent_lane]
            .into_iter()
            .flatten()
        {
            let target = &self.network.driving_lanes[index];
            let station = car.s_along_lane;
            if station > target.length {
                continue;
            }
            // Test the near side of a car, as in observes_vehicle. Stop at the
            // first blind interval even if the road becomes visible again.
            let visible = |s| -> Result<bool, CoreError> {
                let pose = self.network.sample_lane_pose(index, s)?;
                let (sin, cos) = pose.yaw.sin_cos();
                let mut point = pose.position;
                let offset =
                    (car.pose.position.y - point.y) * cos - (car.pose.position.x - point.x) * sin;
                let side = 0.5 * self.config.vehicle_width * offset.signum();
                point.x -= side * sin;
                point.y += side * cos;
                point.z += 0.8 * self.config.vehicle_height;
                Ok(self.can_observe(car, point, None, config))
            };
            if !visible(station)? {
                continue;
            }
            // Bound the scan by the maneuver envelope. A reused frame must
            // also cover travel between sensing and the decision.
            let params = driver_parameters(self.traffic_model_params(), car.driver_profile);
            let margin = self.config.vehicle_length + params.min_gap_m;
            let age = if config.sample_period_s == 0. && config.reaction_delay_s == 0. {
                0.
            } else {
                MAX_VIEW_AGE_S
            };
            let top = car.speed + params.max_accel * age;
            let rear = margin
                + rear_lookback(
                    target.speed_limit,
                    car.speed,
                    age,
                    LONGEST_CHANGE_S,
                    params.time_headway_s,
                );
            let front = margin + top * (age + LONGEST_CHANGE_S);
            let scan = |direction: f64, distance: f64| -> Result<f64, CoreError> {
                let mut end = station;
                let steps = (distance / PROBE_STEP_M).ceil().min(60.) as u32;
                for step in 1..=steps {
                    let s = (station + direction * PROBE_STEP_M * f64::from(step))
                        .clamp(0., target.length);
                    if s == end || !visible(s)? {
                        break;
                    }
                    end = s;
                }
                Ok(end)
            };
            views.push(LaneView {
                lane: index,
                rear: scan(-1., rear)?,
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
        // Bound traversal even on cyclic roads with very short sections.
        for _ in 0..16 {
            if a.is_junction_lane || b.is_junction_lane {
                break;
            }
            let mut here = self.motor_successors(a);
            let mut there = self.motor_successors(b);
            let (i, j) = match (here.next(), there.next()) {
                (None, Some(_)) => return Some(LaneDrop::Current(end)),
                (Some(_), None) => return Some(LaneDrop::Adjacent(end)),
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
        vehicle: &NetworkVehicle,
        frame: &super::native::Frame,
        world: &OpenWorldTraffic,
        horizon: f64,
        params: TrafficModelParams,
    ) -> bool {
        let Some(time) = frame.time else {
            return false;
        };
        let age = world.event_time - time;
        if age > MAX_VIEW_AGE_S + 1e-9 {
            return false;
        }
        let length = vehicle.dimensions(world.config).0;
        let Some(view) = frame.lane_views.iter().find(|v| v.lane == target.index) else {
            return false;
        };
        let s = vehicle.s_along_lane;
        let speed = vehicle.speed;
        // Outside the observed interval assume a stopped leader and a follower
        // at the lane limit. A detected neighbor can itself end the sightline.
        let margin = length + params.min_gap_m;
        let mut front = s + margin + speed * horizon;
        let mut rear = s
            - margin
            - rear_lookback(
                target.speed_limit,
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
        view.rear <= rear && view.front >= front
    }

    pub(super) fn at(lane: &[Occupant], vehicle: &NetworkVehicle) -> Self {
        let mut neighbors = Self::default();
        for &(id, station, speed) in lane {
            if id == vehicle.id {
                continue;
            }
            let other = (id, station, speed);
            if station >= vehicle.s_along_lane {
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

    pub(super) fn leader(&self, station: f64, cruise: f64) -> (f64, f64) {
        self.ahead.map_or((f64::INFINITY, cruise), |(_, s, speed)| {
            (s - station, speed)
        })
    }
}

impl OpenWorldTraffic {
    pub(super) fn apparent_decel(&self, car: &NetworkVehicle) -> f64 {
        let params = if car.is_cyclist() {
            super::cyclists::parameters()
        } else {
            driver_parameters(self.traffic_model_params(), car.driver_profile)
        };
        params.comfort_decel * self.effective_friction_at(car.pose.position)
    }

    pub(super) fn plan_lane_change(
        &self,
        vehicle: &mut NetworkVehicle,
        occupants: &LaneOccupants,
        signals: &JunctionSignalController,
        view: Option<&super::native::Frame>,
        dt: f64,
    ) -> Result<(), CoreError> {
        let params = driver_parameters(self.traffic_model_params(), vehicle.driver_profile);
        let grip = self.effective_friction_at(vehicle.pose.position);
        let sumo = self.traffic_model().sumo_driver(params, grip);
        let lane = &self.network.driving_lanes[vehicle.lane_index];
        if sumo.is_none()
            || vehicle.is_cyclist()
            || vehicle.lane_change.is_some()
            || (lane.left_adjacent_lane.is_none() && lane.right_adjacent_lane.is_none())
        {
            vehicle.lc2013 = LaneChangeMemory::default();
        } else {
            vehicle.lc2013.approach(vehicle.speed, dt);
        }
        if vehicle.is_cyclist() || vehicle.lane_change.is_some() {
            return Ok(());
        }
        let adjacent = [lane.left_adjacent_lane, lane.right_adjacent_lane];
        let adjacent = adjacent
            .into_iter()
            .flatten()
            .map(|index| &self.network.driving_lanes[index]);
        let (politeness, threshold, duration) = maneuver(vehicle.driver_profile.style);
        let station = vehicle.s_along_lane;
        let speed = vehicle.speed;
        let horizon = duration + SIGNAL_LEAD_S;
        let permitted =
            |target: &DirectedLane| self.may_change_lane(vehicle, target.index, horizon);
        let remaining = lane.length - station;
        let is_approach = |lane: &DirectedLane| {
            lane.successors
                .iter()
                .any(|&index| self.network.driving_lanes[index].is_junction_lane)
        };

        if vehicle.planned_successor.is_none()
            && (25.0..=60.0).contains(&remaining)
            && adjacent
                .clone()
                .any(|target| permitted(target) && is_approach(target))
        {
            let mut routes: Vec<_> = std::iter::once(lane)
                .chain(adjacent.clone().filter(|target| permitted(target)))
                .flat_map(|lane| lane.successors.iter().copied())
                .filter(|&index| {
                    self.network.driving_lanes[index].is_junction_lane
                        && !self.network.driving_lanes[index].bicycle_only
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
        let dropping = sumo.is_some()
            && !lane.is_junction_lane
            && remaining >= MIN_CHANGE_ROOM_M
            && self.network.motor_successors(lane).next().is_none()
            && adjacent.clone().any(|target| {
                !target.bicycle_only
                    && target.length - station >= 7.0
                    && !target.is_junction_lane
                    && target.speed_limit > 0.0
                    && !is_approach(target)
                    && self.network.motor_successors(target).next().is_some()
                    && self.may_change_lane(vehicle, target.index, horizon)
            });
        if dropping {
            let reserve = MIN_CHANGE_ROOM_M + 1.0;
            vehicle.lc2013.merge_stop = Some((remaining - reserve).max(0.0));
        }
        if vehicle.lane_change_cooldown_s > 0.0
            || vehicle.departure_delay_s.is_some()
            || remaining < MIN_CHANGE_ROOM_M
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
        if !dropping && remaining < speed * (duration + SIGNAL_LEAD_S) + 7.0 {
            return Ok(());
        }
        let here = Neighbors::at(&occupants[lane.index], vehicle);
        let dimensions = vehicle.dimensions(self.config);
        let length = dimensions.0;
        let desired = |lane: &DirectedLane, car: &NetworkVehicle| {
            if carla_tm && !car.is_cyclist() {
                car.tm_cruise(lane.speed_limit, params.speed_diff_pct)
            } else {
                lane.speed_limit
                    .min(self.config.cruise_speed_mps * car.driver_profile.speed_scale)
            }
        };
        let source_cruise = desired(lane, vehicle);
        let source_gap = here.leader(station, source_cruise).0;
        // Native drivers estimate follower behavior using their own profile
        // and sampled kinematics. Other presets know each driver's profile.
        let predict = |state: Occupant, lane: &DirectedLane, front: Option<Occupant>| {
            let (id, position, velocity) = state;
            let profile_id = if view.is_some() { vehicle.id } else { id };
            let car = self.vehicle_by_id(profile_id).expect("known lane occupant");
            let cruise = desired(lane, car);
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
                p.min_gap_m = car.tm_margin(p.min_gap_m);
                let effective = TrafficModelParams {
                    comfort_decel: p.comfort_decel * grip,
                    ..p
                };
                let (id, v) = front.map_or((0, cruise), |(id, _, v)| (id, v));
                let (speed, _) = car.tm_controller().drive(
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
            self.network.sample_lane_pose(lane.index, station)?,
            dimensions,
        );
        let blocked = stalled || hazard_gap <= 30.0;
        let current_red = color_stop(lane);
        let lookahead =
            station + vehicle.lc2013.merge_range(true, length + params.min_gap_m) + speed * dt;
        let mut best = None;
        for target in adjacent {
            let drop =
                sumo.and_then(|_| self.network.lane_drop(lane.index, target.index, lookahead));
            if let Some(driver) = sumo
                && let Some(LaneDrop::Adjacent(end)) = drop
                && !is_approach(lane)
                && !target.bicycle_only
                && target.speed_limit > 0.0
                && !current_red
                && let Some((id, s, v)) = Neighbors::at(&occupants[target.index], vehicle).ahead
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
                && Neighbors::at(&occupants[lane.index], joining)
                    .behind
                    .is_some_and(|other| other.0 == vehicle.id)
            {
                // Reconstruct the request from the same immutable snapshot as
                // the joining driver. Do not depend on vehicle iteration order.
                let join_horizon = maneuver(joining.driver_profile.style).2 + SIGNAL_LEAD_S;
                let mut memory = joining.lc2013;
                memory.approach(v, dt);
                let room = target.length - s - v * dt;
                let gap = s - station - 0.5 * (length + joining.dimensions(self.config).0);
                let lead_b = self.apparent_decel(joining);
                let enough_room = room >= 7.0 + v * join_horizon
                    || (end == lane.length && room >= MIN_CHANGE_ROOM_M);
                if enough_room
                    && self.may_change_lane(joining, lane.index, join_horizon)
                    && end - s - v * dt
                        < memory.merge_range(
                            target.left_adjacent_lane == Some(lane.index),
                            length + params.min_gap_m,
                        )
                {
                    let (_, front_safe, front) = predict((id, s, v), lane, here.ahead);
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
            if !self.may_change_lane(vehicle, target.index, horizon)
                || target.speed_limit <= 0.0
                || target.length - station < 7.0
                || matches!(drop, Some(LaneDrop::Adjacent(_)))
                || (target.successors.is_empty() && !lane.successors.is_empty())
                || (is_approach(lane) && !is_approach(target))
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
            let required = merge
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
            let target_pose = self.network.sample_lane_pose(target.index, station)?;
            if self.hazard_distance(view, target_pose, dimensions) <= 30.0 {
                continue;
            }
            let neighbors = Neighbors::at(&occupants[target.index], vehicle);
            if let Some(frame) = view
                && !neighbors.observed_gap_safe(
                    target,
                    vehicle,
                    frame,
                    self,
                    duration + SIGNAL_LEAD_S,
                    params,
                )
            {
                continue;
            }
            let cruise = desired(target, vehicle);
            let front_gap = neighbors.leader(station, cruise).0;
            let (target_accel, front_safe, lead) = predict(current, target, neighbors.ahead);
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
                    v >= speed && station - s < 0.5 * (length + rear_length)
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
                let (after, rear_safe, rear_lead) = predict(follower, target, Some(current));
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
                    .is_none_or(|(_, s, v)| v >= 1.5 || s - station - length > 30.0);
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
                && target.length - station
                    > 2.0
                        * (10.0 * vehicle.lc2013.lookahead_speed
                            + 2.0 * (length + params.min_gap_m))
            {
                let acceptance = 7.0 * (source_cruise / lane.speed_limit) * speed.max(1.0);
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
            let priority = if required {
                2
            } else if bypass {
                1
            } else {
                0
            };
            if (priority > 0 || keep_right || incentive > threshold)
                && best.is_none_or(|(old_priority, old_score, _)| {
                    priority > old_priority || (priority == old_priority && incentive > old_score)
                })
            {
                best = Some((priority, incentive, target.index));
            }
        }
        if let Some((_, _, target_lane)) = best {
            vehicle.lc2013 = LaneChangeMemory::default();
            vehicle.lane_change = Some(LaneChange {
                source_lane: lane.index,
                target_lane,
                progress: 0.0,
                duration_s: duration,
                signal_lead_s: SIGNAL_LEAD_S,
            });
        }
        Ok(())
    }

    pub(super) fn vehicle_by_id(&self, id: u64) -> Option<&NetworkVehicle> {
        [&self.vehicles, &self.cyclists]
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
        view.map_or(&self.hazards, |v| &v.hazards)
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
    pub(super) fn pose(
        self,
        network: &RoadNetwork,
        station: f64,
        progress: f64,
        speed: f64,
    ) -> Result<Pose3, CoreError> {
        let source = network.sample_lane_pose(self.source_lane, station)?;
        let target = network.sample_lane_pose(
            self.target_lane,
            station.min(network.driving_lanes[self.target_lane].length),
        )?;
        let weight = progress * progress * (3.0 - 2.0 * progress);
        let (sin, cos) = source.yaw.sin_cos();
        let lateral = (target.position.y - source.position.y) * cos
            - (target.position.x - source.position.x) * sin;
        let lateral_speed = lateral * 6.0 * progress * (1.0 - progress) / self.duration_s;
        Ok(Pose3 {
            position: blend_point(source.position, target.position, weight),
            yaw: normalize_angle(
                source.yaw
                    + weight * normalize_angle(target.yaw - source.yaw)
                    + lateral_speed.atan2(speed.max(3.0)),
            ),
            pitch: source.pitch + (target.pitch - source.pitch) * weight,
            roll: source.roll + (target.roll - source.roll) * weight,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TrafficFlowConfig, parse_xodr};

    #[test]
    fn delayed_merge_checks_sight_at_sampling_and_separation_at_decision() {
        let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="300" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="300"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes></road></OpenDRIVE>"#;
        let mut network = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.).unwrap();
        for lane in &mut network.driving_lanes {
            lane.speed_limit = 24.;
        }
        let mut world = OpenWorldTraffic::new_at_cruise(
            network,
            TrafficFlowConfig {
                target_vehicle_count: 3,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(0),
                heterogeneity: 0.,
                traffic_model: TrafficModelPreset::MovaraNative,
                ..Default::default()
            },
            42,
        )
        .unwrap();
        for (car, (lane, s, speed)) in
            world
                .vehicles
                .iter_mut()
                .zip([(0, 100., 12.), (1, 125., 16.), (1, 75., 14.)])
        {
            car.lane_index = lane;
            car.s_along_lane = s;
            car.speed = speed;
            car.pose = world.network.sample_lane_pose(lane, s).unwrap();
        }
        let mut driver = super::super::native::Driver::default();
        driver.observe(&world, &world.vehicles[0]).unwrap();
        let mut frame = (*driver.frame).clone();
        let target = &world.network.driving_lanes[1];
        world.event_time = 0.5;
        let mut ego = world.vehicles[0].clone();
        ego.s_along_lane += ego.speed * world.event_time;
        let lanes = frame.occupants(&world);
        let cars = Neighbors::at(&lanes[1], &ego);
        assert_eq!(cars.ahead.unwrap().1, 133.);
        assert_eq!(cars.behind.unwrap().1, 82.);
        let safe = |f: &super::super::native::Frame| {
            cars.observed_gap_safe(target, &ego, f, &world, 2.95, world.traffic_model_params())
        };
        // Each neighbor ends the sightline at its sampled footprint. Neither
        // vehicle needs to be visible through its own body to allow a merge.
        let actual = frame.lane_views[0];
        assert!(safe(&frame), "{actual:?}");
        // An extra blind interval between ego and either sampled car blocks it.
        frame.lane_views[0].rear = 84.;
        assert!(!safe(&frame), "unseen space behind");
        frame.lane_views[0] = actual;
        frame.lane_views[0].front = 116.;
        assert!(!safe(&frame), "unseen space ahead");
    }
}
