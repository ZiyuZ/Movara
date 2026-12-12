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
        dt: f64,
    ) -> Result<(), CoreError> {
        if vehicle.is_cyclist() || vehicle.lane_change.is_some() {
            return Ok(());
        }
        let lane = &self.network.driving_lanes[vehicle.lane_index];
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
        let params = driver_parameters(self.traffic_model_params(), vehicle.driver_profile);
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
            (accel, gap >= required && accel >= -p.comfort_decel * grip)
        };
        let current = Some((vehicle.id, station, speed));
        let source_accel = predict(vehicle, lane, here.ahead).0;
        let stalled = here.ahead.is_some_and(|(id, s, _)| {
            s - station - length <= 30.0
                && self
                    .vehicle_by_id(id)
                    .is_some_and(|car| car.stopped_s >= STOPPED_S)
        });
        let hazard_gap = self.hazard_distance(
            self.network.sample_lane_pose(lane.index, station)?,
            dimensions,
        );
        let blocked = stalled || hazard_gap <= 30.0;
        let current_red = red_or_yellow_stop(lane, signals).is_some();
        let mut best = None;
        for target in adjacent {
            if target.speed_limit <= 0.0
                || target.length - station < 7.0
                || (target.successors.is_empty() && !lane.successors.is_empty())
                || (is_approach(lane) && !is_approach(target))
            {
                continue;
            }
            let target_red = red_or_yellow_stop(target, signals).is_some();
            let required = vehicle.planned_successor.is_some_and(|index| {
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
            if self.hazard_distance(target_pose, dimensions) <= 30.0 {
                continue;
            }
            let neighbors = Neighbors::at(&occupants[target.index], vehicle);
            let cruise = desired(target, vehicle);
            let front_gap = neighbors.leader(station, cruise).0;
            let (target_accel, front_safe) = predict(vehicle, target, neighbors.ahead);
            if !front_safe {
                continue;
            }
            let mut new_follower_delta = 0.0;
            if let Some((id, _, _)) = neighbors.behind
                && let Some(follower) = self.vehicle_by_id(id)
            {
                let (after, rear_safe) = predict(follower, target, current);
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
            let priority = if required {
                2
            } else if bypass {
                1
            } else {
                0
            };
            if (priority > 0 || incentive > threshold)
                && best.is_none_or(|(old_priority, old_score, _)| {
                    priority > old_priority || (priority == old_priority && incentive > old_score)
                })
            {
                best = Some((priority, incentive, target.index));
            }
        }
        if let Some((_, _, target_lane)) = best {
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
        pose: Pose3,
        (length, width, height): (f64, f64, f64),
    ) -> f64 {
        self.hazards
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
