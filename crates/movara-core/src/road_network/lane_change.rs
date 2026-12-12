use crate::TrafficModelPreset;
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, normalize_angle};
use crate::signal_control::JunctionSignalController;
use crate::traffic_model::sumo::{Integration, Leader};
use crate::traffic_model::{DriverProfile, DriverStyle, TrafficModelParams};

use super::geometry::blend_point;
use super::traffic::{LaneOccupants, Occupant, red_or_yellow_stop};
use super::{DirectedLane, LaneChange, NetworkVehicle, OpenWorldTraffic, RoadNetwork};

const SIGNAL_LEAD_S: f64 = 0.35;
pub(super) const COOLDOWN_S: f64 = 3.5;
const STOPPED_S: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct LaneChangeMemory {
    keep_right: f64,
    lookahead_speed: f64,
    cooperation: Option<f64>,
}

impl LaneChangeMemory {
    fn approach(&mut self, speed: f64, dt: f64) {
        self.cooperation = None;
        self.lookahead_speed =
            speed + (self.lookahead_speed - speed).max(0.0) * (1.0 - 0.1 * dt).max(0.0);
    }

    fn urgent(self, left: bool, space: f64, length_with_gap: f64) -> bool {
        let horizon = if left { 20.0 } else { 10.0 };
        space < horizon * self.lookahead_speed + 2.0 * length_with_gap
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
        let remaining = lane.length - vehicle.s_along_lane;
        let is_approach = |lane: &DirectedLane| {
            lane.successors
                .iter()
                .any(|&index| self.network.driving_lanes[index].is_junction_lane)
        };

        if vehicle.planned_successor.is_none()
            && (25.0..=60.0).contains(&remaining)
            && adjacent.clone().any(is_approach)
        {
            let mut routes: Vec<_> = std::iter::once(lane)
                .chain(adjacent.clone())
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
        if vehicle.lane_change_cooldown_s > 0.0
            || vehicle.departure_delay_s.is_some()
            || remaining < 12.0
        {
            return Ok(());
        }
        let (politeness, threshold, duration) = match vehicle.driver_profile.style {
            DriverStyle::Cautious => (0.55, 0.48, 3.0),
            DriverStyle::Standard => (0.3, 0.28, 2.6),
            DriverStyle::Aggressive => (0.12, 0.16, 2.2),
            DriverStyle::SlowReaction => (0.4, 0.36, 2.9),
        };
        let carla_tm = self.traffic_model() == crate::TrafficModelPreset::CarlaTm;
        let (politeness_scale, threshold_scale) = if carla_tm {
            // Preserve the CarlaTm calibration at its default aggression of 1.4.
            (0.63, 0.7)
        } else {
            (1.0, 1.0)
        };
        let politeness = politeness * (politeness_scale / params.lane_change_aggression);
        let threshold = threshold * (threshold_scale / params.lane_change_aggression);
        let station = vehicle.s_along_lane;
        let speed = vehicle.speed;
        // Finish on this road section, with distance left for the normal junction/merge logic.
        if remaining < speed * (duration + SIGNAL_LEAD_S) + 7.0 {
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
        // Test the candidate and both affected followers with their own
        // headway, tire grip and view of the proposed leader's braking.
        let predict = |car: &NetworkVehicle, lane: &DirectedLane, front: Option<Occupant>| {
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
                let other = self.vehicle_by_id(id);
                let clearance = 0.5
                    * (car.dimensions(self.config).0
                        + other.map_or(length, |o| o.dimensions(self.config).0));
                Leader {
                    gap: s - car.s_along_lane - clearance,
                    speed: v,
                    apparent_decel: other
                        .map_or(p.comfort_decel * grip, |o| self.apparent_decel(o)),
                }
            });
            let gap = lead.map_or(f64::INFINITY, |l| l.gap);
            let relative = car.speed - lead.map_or(cruise, |l| l.speed);
            let driver = model.sumo_driver(p, grip);
            let accel = if model == TrafficModelPreset::CarlaTm {
                p.min_gap_m = car.tm_margin(p.min_gap_m);
                let effective = TrafficModelParams {
                    comfort_decel: p.comfort_decel * grip,
                    ..p
                };
                let (id, v) = front.map_or((0, cruise), |(id, _, v)| (id, v));
                let (speed, _) = car.tm_controller().drive(
                    car.speed,
                    cruise,
                    (gap, v, id),
                    f64::INFINITY,
                    effective,
                    dt,
                );
                (speed - car.speed) / dt
            } else if let Some(driver) = driver
                && model == TrafficModelPreset::Krauss
            {
                (driver
                    .follow(Integration::Ballistic, car.speed, cruise, lead, dt)
                    .speed
                    - car.speed)
                    / dt
            } else {
                p.compute_idm_acceleration(car.speed, cruise, gap, relative, grip)
            };
            let mut required = p.min_gap_m.max(1.0) + relative.max(0.0) * 0.6;
            if let (Some(driver), Some(lead)) = (driver, lead) {
                required =
                    required.max(driver.secure_gap(car.speed, lead.speed, lead.apparent_decel));
            }
            (
                accel,
                gap >= required && accel >= -p.comfort_decel * grip,
                lead,
            )
        };
        let current = Some((vehicle.id, station, speed));
        let source_accel = predict(vehicle, lane, here.ahead).0;
        let stalled = here.ahead.is_some_and(|(id, s, _)| {
            s - station - length <= 30.0
                && self
                    .vehicle_by_id(id)
                    .is_some_and(|car| car.stopped_s >= STOPPED_S)
        });
        let color_stop = |target: &DirectedLane| {
            view.map_or_else(|| red_or_yellow_stop(target, signals), |v| v.stop(target))
        };
        let hazard_gap = self.hazard_distance(
            view,
            self.network.sample_lane_pose(lane.index, station)?,
            dimensions,
        );
        let blocked = stalled || hazard_gap <= 30.0;
        let current_red = color_stop(lane).is_some();
        let continues =
            |lane: &DirectedLane| self.network.usable_successors(lane, false).next().is_some();
        let through = continues(lane);
        let mut best = None;
        for target in adjacent {
            if let Some(driver) = sumo
                && through
                && !is_approach(lane)
                && !continues(target)
                && !target.bicycle_only
                && target.speed_limit > 0.0
                && !current_red
                && let Some((id, s, v)) = Neighbors::at(&occupants[target.index], vehicle).ahead
                && let Some(joining) = self.vehicle_by_id(id)
                && joining.lane_change.is_none()
                && joining.planned_successor.is_none()
                && joining.departure_delay_s.is_none()
                && color_stop(target).is_none()
                && !joining.is_cyclist()
                && joining.lane_index == target.index
                && joining.lane_change_cooldown_s <= dt
                && (target.left_adjacent_lane == Some(lane.index)
                    || target.right_adjacent_lane == Some(lane.index))
                && Neighbors::at(&occupants[lane.index], joining)
                    .behind
                    .is_some_and(|other| other.0 == vehicle.id)
            {
                // A follower can open the gap if a second of normal braking
                // suffices. Recheck next tick before accepting the actual merge.
                let mut memory = joining.lc2013;
                memory.approach(v, dt);
                let room = target.length - s - v * dt;
                let gap = s - station - 0.5 * (length + joining.dimensions(self.config).0);
                let b = params.comfort_decel * grip;
                let lead_b = self.apparent_decel(joining);
                let time = (speed / b).min(1.0);
                let after = (speed - b).max(0.0);
                let future_gap = gap + v - 0.5 * (speed + after) * time;
                if room >= 7.0 + v * (duration + SIGNAL_LEAD_S)
                    && memory.urgent(
                        target.left_adjacent_lane == Some(lane.index),
                        room,
                        length + params.min_gap_m,
                    )
                    && gap >= params.min_gap_m
                    && gap < driver.secure_gap(speed, v, lead_b)
                    && future_gap >= driver.secure_gap(after, v, lead_b)
                {
                    vehicle.lc2013.cooperation = Some((speed - b * dt.min(1.0)).max(0.0));
                }
            }
            if target.speed_limit <= 0.0
                || target.length - station < 7.0
                || (sumo.is_some() && through && !continues(target))
                || (target.successors.is_empty() && !lane.successors.is_empty())
                || (is_approach(lane) && !is_approach(target))
            {
                continue;
            }
            let target_red = color_stop(target).is_some();
            let merge = sumo.is_some()
                && !through
                && !is_approach(target)
                && continues(target)
                && vehicle.planned_successor.is_none()
                && !target_red
                && !current_red
                && vehicle.lc2013.urgent(
                    lane.left_adjacent_lane == Some(target.index),
                    remaining - speed * dt,
                    length + params.min_gap_m,
                );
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
            let cruise = desired(target, vehicle);
            let front_gap = neighbors.leader(station, cruise).0;
            let (target_accel, front_safe, lead) = predict(vehicle, target, neighbors.ahead);
            if !front_safe {
                continue;
            }
            let mut new_follower_delta = 0.0;
            if let Some((id, _, _)) = neighbors.behind
                && let Some(follower) = self.vehicle_by_id(id)
            {
                let (after, rear_safe, _) = predict(follower, target, current);
                if !rear_safe {
                    continue;
                }
                new_follower_delta = after - predict(follower, target, neighbors.ahead).0;
            }
            let old_follower_delta = here
                .behind
                .and_then(|(id, _, _)| self.vehicle_by_id(id))
                .map_or(0.0, |follower| {
                    predict(follower, lane, here.ahead).0 - predict(follower, lane, current).0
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
        (length, width, height): (f64, f64, f64),
    ) -> f64 {
        view.map_or(&self.hazards, |v| &v.hazards)
            .iter()
            .filter_map(|hazard| hazard.stop_distance(pose, length, width, height))
            .min_by(f64::total_cmp)
            .unwrap_or(f64::INFINITY)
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
