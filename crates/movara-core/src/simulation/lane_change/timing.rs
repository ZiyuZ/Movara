//! Time and space needed for one lane change. Keep observation, admission,
//! yielding and execution on the same clock. A driver can shorten a required
//! change only inside a legal opening, never to make a discretionary pass fit.
use super::{
    DriverStyle, MERGE_BUFFER_M, MIN_SWEEP_M, TARGET_ROOM_M, Vehicle, World, driver_parameters,
    maneuver,
};
use crate::TrafficModelPreset;

pub(super) const SIGNAL_LEAD_S: f64 = 0.35;
const NATIVE_SIGNAL_S: f64 = 0.8;

#[derive(Clone, Copy, Debug)]
pub(in crate::simulation) struct Timing {
    pub(super) duration: f64,
    pub(super) signal: f64,
    tight: bool,
}

impl Timing {
    pub(in crate::simulation) fn fixed(duration: f64, signal: f64) -> Self {
        Self {
            duration,
            signal,
            tight: false,
        }
    }

    pub(in crate::simulation) fn horizon(self) -> f64 {
        self.duration + self.signal
    }

    pub(super) fn reference(style: DriverStyle) -> Self {
        Self::fixed(maneuver(style).2, SIGNAL_LEAD_S)
    }

    // Quintic lateral displacement has peak acceleration 10/sqrt(3) * w/T².
    // Scale time with sqrt(width) so that a wide change is not more violent
    // at a given approach speed. Bound the scale near tapered lane ends.
    pub(super) fn preferred(style: DriverStyle, speed: f64, width: f64) -> Self {
        let urban = match style {
            DriverStyle::Cautious => 4.,
            DriverStyle::Standard => 3.6,
            DriverStyle::Aggressive => 3.15,
            DriverStyle::SlowReaction => 3.9,
        };
        let time = urban + (0.07 * (speed - 9.)).clamp(-0.4, 1.55);
        let scale = (width / 3.5).clamp(0.85, 1.6).sqrt();
        Self::fixed(time * scale, NATIVE_SIGNAL_S)
    }

    // A shrinking opening first spends the spare time. At the shortest
    // feasible duration the longitudinal planner must slow the vehicle.
    pub(super) fn fit(self, style: DriverStyle, available: f64) -> Self {
        if available >= self.horizon() {
            return self;
        }
        let minimum = Self::reference(style);
        let fraction =
            ((available - minimum.horizon()) / (self.horizon() - minimum.horizon())).clamp(0., 1.);
        Self {
            duration: minimum.duration + fraction * (self.duration - minimum.duration),
            signal: minimum.signal + fraction * (self.signal - minimum.signal),
            tight: true,
        }
    }
}

impl World {
    pub(super) fn preferred_change(&self, car: &Vehicle, target: usize) -> Timing {
        let net = self.network();
        let from = &net.driving_lanes[car.lane_index];
        let to = &net.driving_lanes[target];
        let at = from.parallel_station(to, car.s_along_lane);
        let width = net.sample_lane_pose(target, at).map_or(3.5, |pose| {
            let dx = pose.position.x - car.pose.position.x;
            let dy = pose.position.y - car.pose.position.y;
            let (sin, cos) = pose.yaw.sin_cos();
            (dy * cos - dx * sin).abs()
        });
        Timing::preferred(car.driver_profile.style, car.speed, width)
    }

    pub(in crate::simulation) fn route_change_timing(
        &self,
        car: &Vehicle,
        target: usize,
    ) -> Timing {
        if self.traffic_model() == TrafficModelPreset::MovaraNative {
            self.preferred_change(car, target)
        } else {
            Timing::fixed(4. - SIGNAL_LEAD_S, SIGNAL_LEAD_S)
        }
    }

    pub(in crate::simulation) fn change_timing(&self, car: &Vehicle, target: usize) -> Timing {
        if self.traffic_model() != TrafficModelPreset::MovaraNative {
            return Timing::reference(car.driver_profile.style);
        }
        let normal = self.preferred_change(car, target);
        let lane = &self.network().driving_lanes[car.lane_index];
        if car.planned_change(self.network()).or(lane.merge_into) != Some(target) {
            return normal;
        }
        let rules = &self.map.lane_permissions;
        let window = car
            .motor_trip()
            .and_then(|trip| rules.deadline(self.network(), trip.remaining(), car.merge_target()));
        let end = window.map_or(lane.length, |w| w.end).min(self.change_limit(
            lane,
            &self.network().driving_lanes[target],
            car.dimensions(self.config).0,
        ));
        // The longitudinal planner also aims to finish before the next
        // queue. Budget that time before signalling. Otherwise the driver
        // can commit to a long first sweep and immediately have to brake
        // to make the next change. The legal deadline is still absolute.
        let aim = self.next_merge(car, target).map_or(end, |next| {
            // A waiting point is a preference. At crawling speed, a
            // shorter timer cannot shorten the minimum rolling sweep.
            let rolling =
                car.s_along_lane + car.speed * normal.signal + MIN_SWEEP_M + TARGET_ROOM_M;
            end.min(next.wait.max(rolling))
        });
        let mut budget = (aim - car.s_along_lane - TARGET_ROOM_M) / car.speed.max(0.1);
        // Use the same constant-acceleration envelope as the paint check.
        // Solve d = v*t + a*t²/2 without subtracting nearly equal values.
        if !rules.unrestricted(lane.index)
            && let Some(open) = rules
                .openings(lane.index, target)
                .find(|w| w.first_start <= car.s_along_lane && car.s_along_lane < w.end)
        {
            let room = open.end - car.s_along_lane;
            let accel =
                driver_parameters(self.traffic_model_params(), car.driver_profile).max_accel;
            let time =
                2. * room / (car.speed + (car.speed.powi(2) + 2. * accel * room).sqrt()).max(1e-6);
            budget = budget.min(time - 1e-6);
        }
        normal.fit(car.driver_profile.style, budget)
    }

    pub(in crate::simulation) fn may_change_lane(
        &self,
        car: &Vehicle,
        target: usize,
        timing: Timing,
    ) -> bool {
        let horizon = timing.horizon();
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
        let other = &self.map.network.driving_lanes[target];
        if self.traffic_model() == crate::TrafficModelPreset::MovaraNative
            && [lane, other].iter().any(|l| {
                l.signal_junction_id.is_some()
                    || self.signals.lane_signs[l.index].stop_edge.is_some()
            })
        {
            // Geometric lane length includes the crossing. Reject a late
            // voluntary shift before its indicator comes on, also on green:
            // a change of phase must not strand the body between lanes.
            let lead = timing.signal;
            let accel =
                driver_parameters(self.traffic_model_params(), car.driver_profile).max_accel;
            let run = car.speed * lead + 0.5 * accel * lead * lead + MIN_SWEEP_M + MERGE_BUFFER_M;
            if self.change_limit(lane, other, car.dimensions(self.config).0) - car.s_along_lane
                < run
            {
                return false;
            }
        }
        if self.map.lane_permissions.unrestricted(lane.index) {
            return true;
        }
        // Reserve enough longitudinal space for acceleration during signalling
        // and lateral motion, including a possible start from rest.
        let accel = driver_parameters(self.traffic_model_params(), car.driver_profile).max_accel;
        let travel = car.speed * horizon + 0.5 * accel * horizon * horizon;
        let rules = &self.map.lane_permissions;
        if rules.allows(lane, target, car.s_along_lane, travel) {
            return true;
        }
        // A native driver already braking for a mandatory merge may
        // have room to finish, even if full acceleration would put
        // them across the next stripe. Only the compact manoeuvre in
        // the route's final opening gets this alternative.
        if timing.tight
            && self.traffic_model() == TrafficModelPreset::MovaraNative
            && car.planned_change(self.network()) == Some(target)
            && let Some(trip) = car.motor_trip()
            && let Some(window) =
                rules.deadline(self.network(), trip.remaining(), car.merge_target())
            && car.s_along_lane >= window.first_start
            && car.s_along_lane <= window.last_start
        {
            let end = self.change_limit(
                lane,
                &self.network().driving_lanes[target],
                car.dimensions(self.config).0,
            );
            let mut finish = window.end;
            if let Some(next) = self.next_merge(car, target)
                && let Some(edge) = rules
                    .openings(lane.index, target)
                    .find(|w| w.first_start == window.first_start)
            {
                finish = finish.max(next.last.min(edge.end));
            }
            let room = finish.min(end) - car.s_along_lane;
            let lead = car.speed * timing.signal + 0.5 * accel * timing.signal.powi(2);
            let config = self
                .traffic
                .native_drivers
                .get(&car.id)
                .map_or(self.config.native_driver, |d| d.config(self));
            let grip = self.effective_friction_at(car.pose.position);
            return room >= lead + MIN_SWEEP_M + MERGE_BUFFER_M
                && config
                    .braking
                    .stopping_distance(grip, car.speed, car.brake_fraction)
                    .is_some_and(|stop| room >= stop + MERGE_BUFFER_M);
        }
        false
    }
}
