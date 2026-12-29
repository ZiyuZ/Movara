//! Road geometry, posted speeds and signs along the selected movement.
//! The ground speed request is independent of surrounding traffic.
use super::*;
use crate::network::geometry::{SpeedEnvelope, curve_envelope};
use crate::simulation::{models::TrafficModelParams, native::RoadPace};

pub(super) struct RoadPreview {
    /// Speed on the current lane before accounting for an active lateral sweep.
    pub source_speed: f64,
    pub road_speed: f64,
    pub curve_speed: f64,
    pub sign_speed: f64,
    pub stop: Option<(usize, f64)>,
}

impl World {
    pub(super) fn road_preview(
        &self,
        vehicle: &Vehicle,
        mut cruise: f64,
        braking: f64,
        pace: Option<RoadPace>,
        parameters: TrafficModelParams,
    ) -> RoadPreview {
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        let is_cyclist = vehicle.is_cyclist();
        let lane_signs = self.rules_for(is_cyclist);
        let length = vehicle.dimensions(self.config).0;
        let remaining = lane.length - vehicle.s_along_lane;
        let model = if is_cyclist {
            TrafficModelPreset::IdmStandard
        } else {
            self.traffic_model()
        };
        let signs_profile = pace.map_or(SpeedEnvelope::constant(braking), |p| p.profile);
        let preview_range = signs_profile.range_m;
        let station = vehicle.s_along_lane;
        let signs = &lane_signs[lane.index];
        let mut sign_speed = signs.approach(lane, station, signs_profile);
        let curve_limit = |index, station, offset| {
            if is_cyclist {
                self.cyclist_curve_speed(index, station, offset)
            } else if let Some(pace) = pace {
                curve_envelope(
                    &self.map.network.driving_lanes[index],
                    &self.map.curve_limits[index],
                    station,
                    offset,
                    pace.profile,
                )
            } else {
                curve_approach_speed(
                    &self.map.network.driving_lanes[index],
                    &self.map.curve_limits[index],
                    station,
                    offset,
                )
            }
        };
        let mut curve_speed = curve_limit(lane.index, vehicle.s_along_lane, 0.0);
        let successors = self
            .map
            .network
            .usable_successors(lane, is_cyclist, vehicle.approach);
        if remaining < preview_range {
            // Before committing at a fork, allow for the tightest turn.
            // Once a native driver has chosen a usable connector, a turn
            // in a different direction must not slow the through movement.
            // A short approach and another connector can both fit inside
            // the braking distance. Anticipate bends across these seams.
            let mut selected = false;
            if pace.is_some() && !is_cyclist {
                for (next, station, offset) in self.driving_sections(vehicle, preview_range).skip(1)
                {
                    selected = true;
                    curve_speed = curve_speed.min(curve_limit(next.index, station, offset));
                    sign_speed = sign_speed.min(lane_signs[next.index].approach(
                        next,
                        -offset,
                        signs_profile,
                    ));
                }
            }
            if !selected {
                for next in successors.clone() {
                    curve_speed = curve_speed.min(curve_limit(next, 0.0, remaining));
                }
            }
        }
        if model == TrafficModelPreset::CarlaTm {
            let target = cruise;
            let mut preview = |index: usize, s: f64| {
                cruise = cruise.min(lane_signs[index].carla_tm_target(
                    vehicle,
                    s,
                    target,
                    parameters.speed_diff_pct,
                ));
            };
            preview(lane.index, station);
            if let Some(change) = vehicle.lane_change {
                preview(
                    change.target_lane,
                    change.target_station(&self.map.network, station),
                );
            }
            let mut distance = remaining;
            for next in vehicle.carla_tm_route() {
                if distance >= 3.5 * target {
                    break;
                }
                preview(next, -distance);
                distance += self.map.network.driving_lanes[next].length;
            }
        }
        let mut stop = signs.stop(station, length * 0.5, None);
        let mut consider = |index: usize, s: f64| {
            let rules = &lane_signs[index];
            sign_speed = sign_speed.min(rules.approach(
                &self.map.network.driving_lanes[index],
                s,
                signs_profile,
            ));
            if let Some(candidate) = rules.stop(s, length * 0.5, None)
                && stop.is_none_or(|(_, distance)| candidate.1 < distance)
            {
                stop = Some(candidate);
            }
        };
        if let Some(change) = vehicle.lane_change {
            consider(
                change.target_lane,
                change.target_station(&self.map.network, station),
            );
        }
        if remaining < CURVE_LOOKAHEAD_M {
            let mut options = successors.clone();
            let next = vehicle
                .planned_successor
                .filter(|i| lane.successors.contains(i))
                .or_else(|| options.next().filter(|_| options.next().is_none()));
            if let Some(next) = next {
                consider(next, -remaining);
            }
        }
        let source_speed = cruise.min(curve_speed).min(sign_speed);
        cruise = source_speed;
        if let Some(change) = vehicle.lane_change {
            let target = &self.map.network.driving_lanes[change.target_lane];
            let at = change.target_station(&self.map.network, station);
            curve_speed = curve_speed.min(curve_limit(target.index, at, 0.));
            cruise = cruise
                .min(lane_signs[target.index].limit_at(target, at))
                .min(curve_speed);
        }
        RoadPreview {
            source_speed,
            road_speed: cruise,
            curve_speed,
            sign_speed,
            stop,
        }
    }
}
