//! Stop targets, physical stripes, observed indications and junction reservation rules.
use super::*;
use crate::simulation::{
    SignalPassage,
    native::{Driver, Frame},
};

impl World {
    // Trace the resolved path before retiring vehicles at open boundaries.
    // A contact may have shortened the driver's proposed movement.
    pub(super) fn settle_driver(
        &self,
        vehicle: &mut Vehicle,
        path: &DrivenPath,
        driver: &mut Driver,
        passages: &mut Vec<SignalPassage>,
    ) {
        let length = vehicle.dimensions(self.config).0;
        let Some(decision) = vehicle.longitudinal_step.as_mut() else {
            return;
        };
        let Some(step) = decision.native_driver.as_mut() else {
            return;
        };
        driver.finish(step);
        driver.green_entry = driver.green_entry.filter(|&i| i == vehicle.lane_index);
        let travel = step.travel_m;
        let mut left = travel;
        for &(index, start, end) in &path.segments {
            let lane = &self.map.network.driving_lanes[index];
            let line = self.signal_line(lane, length);
            if start <= line
                && line < end.min(start + left)
                && let Some(color) = aspect(lane, &self.signals.controller)
            {
                let travel_m = travel - left + (line - start);
                if color == SignalColor::Green {
                    driver.green_entry = (index == vehicle.lane_index).then_some(index);
                } else {
                    let native = decision.native_driver.as_mut().expect("native driver step");
                    native.crossed_stop_line = true;
                    native.crossing_travel_m.get_or_insert(travel_m);
                }
                passages.push(SignalPassage {
                    vehicle: vehicle.id,
                    lane_index: index,
                    color,
                    travel_m,
                    end_speed_mps: vehicle.speed,
                    step: *decision,
                });
            }
            left -= (end - start).max(0.);
            if left <= 0. {
                break;
            }
        }
    }

    pub(in crate::simulation) fn signal_line(&self, lane: &DirectedLane, length: f64) -> f64 {
        self.signals.lane_signs[lane.index]
            .stop_edge
            .unwrap_or(lane.length)
            - length * 0.5
    }

    pub(in crate::simulation) fn signal_stop(&self, lane: &DirectedLane, length: f64) -> f64 {
        match self.signals.lane_signs[lane.index].stop_edge {
            Some(edge) => edge - length * 0.5 - crate::simulation::signs::FRONT_CLEARANCE_M,
            None => lane.length - length * 0.5 - SIGNAL_STOP_MARGIN,
        }
        .max(0.0)
    }
}

pub(super) fn aspect(
    lane: &DirectedLane,
    signals: &JunctionSignalController,
) -> Option<SignalColor> {
    lane.signal_junction_id
        .zip(lane.signal_group)
        .map(|(id, group)| signals.entry_color(id, group, lane))
}

pub(in crate::simulation) fn red_or_yellow(
    lane: &DirectedLane,
    signals: &JunctionSignalController,
) -> bool {
    aspect(lane, signals).is_some_and(|color| color != SignalColor::Green)
}

// The braking aim is behind the stripe. A bumper can overshoot the aim
// while still waiting at red. On the first yellow tick a moving vehicle
// may already be straddling the line after entering on green.
pub(super) fn past_signal_line(overhang: f64, advance: f64, color: Option<SignalColor>) -> bool {
    overhang > 0.35
        || (overhang > 0. && overhang + advance > 0.35 && color == Some(SignalColor::Yellow))
}

/// All stations use the source lane's origin, including approaches split
/// across several short sections. Occupying a conflict is distinct from
/// having permission to accelerate through it.
pub(super) struct SignalPosition {
    pub target: f64,
    pub distance: f64,
    pub restricted: bool,
    pub clearing: bool,
    stopping: bool,
    overhang: f64,
    color: Option<SignalColor>,
}

impl SignalPosition {
    pub fn occupies(&self, speed: f64, dt: f64, granted: bool) -> bool {
        (self.clearing && self.restricted)
            || ((!self.stopping || speed > 0.15)
                && committed_to_cross(self.distance, self.overhang, speed, dt, self.color, granted))
    }
}

impl World {
    pub(super) fn signal_position(
        &self,
        vehicle: &Vehicle,
        lane: &DirectedLane,
        offset: f64,
        signals: &JunctionSignalController,
        dt: f64,
    ) -> SignalPosition {
        let length = vehicle.dimensions(self.config).0;
        let target = offset + self.signal_stop(lane, length);
        let distance = target - vehicle.s_along_lane;
        let overhang = vehicle.s_along_lane - offset - self.signal_line(lane, length);
        let color = aspect(lane, signals);
        let restricted = color.is_some_and(|c| c != SignalColor::Green);
        // A braking overrun must not become a green light on the next tick.
        // Continue braking while still on this approach. Once the reference
        // point physically enters a connector its own conflicts take over.
        let stopping = restricted
            && vehicle.longitudinal_step.is_some_and(|step| {
                step.stop_reason == Some(StopReason::Signal)
                    && step
                        .native_driver
                        .is_some_and(|n| n.crossed_stop_line || step.stop_distance_m == Some(0.))
            });
        // Even a few centimetres of lawful progress at walking speed
        // matter. Spawned or externally placed cars may have no history.
        let entered_on_green = restricted
            && overhang > 0.
            && self
                .traffic
                .native_drivers
                .get(&vehicle.id)
                .is_some_and(|d| d.green_entry == Some(lane.index));
        let clearing = entered_on_green
            || (!stopping && past_signal_line(overhang, vehicle.speed * dt, color));
        SignalPosition {
            target,
            distance,
            restricted,
            clearing,
            stopping,
            overhang,
            color,
        }
    }
}

pub(super) fn committed_to_cross(
    distance: f64,
    overhang: f64,
    speed: f64,
    dt: f64,
    color: Option<SignalColor>,
    granted: bool,
) -> bool {
    // A vehicle placed just beyond its braking aim on a fresh green
    // still has to give way to the previous phase. A car already
    // admitted on green retains its reservation as it crosses the line.
    if color == Some(SignalColor::Green) && !granted {
        return false;
    }
    // Reserve conflicts for vehicles rolling beyond the braking aim and for
    // anyone already in the intersection. A car stopped on its own red at
    // the stripe must not consume the entire opposing protected phase.
    distance < -0.3
        && (speed > 0.15
            || color.is_none_or(|c| c == SignalColor::Green)
            || past_signal_line(overhang, speed * dt, color))
}

pub(super) struct ApproachSpeed {
    pub current: f64,
    pub cruise: f64,
    pub acceleration: f64,
    pub braking: f64,
    pub applied: f64,
    pub leader_room: f64,
    pub leader_speed: f64,
    pub dt: f64,
}

impl ApproachSpeed {
    pub(super) fn stopping_for_countdown(&self, left: f64, distance: f64) -> bool {
        if distance <= 0. {
            return false;
        }
        // Estimate ordinary progress with a margin for a queue moving off.
        let t = (left - 0.8).max(0.);
        let accel = 0.65 * self.acceleration;
        let launch = t.min((self.cruise - self.current).max(0.) / accel.max(1e-6));
        let reach = self.current * t + accel * launch * (t - 0.5 * launch);
        if distance <= reach {
            return false;
        }
        // Avoid emergency braking solely for the reading margin when
        // rolling across before the end of green is still feasible.
        let comfortable = self.current * (0.35 + self.current / (2. * self.braking.max(0.1)));
        if distance >= comfortable {
            return true;
        }
        // A slowing queue can consume the apparent time advantage. Do
        // not assume the driver will release the brakes and close the
        // headway just to make the light. Stop projecting deceleration
        // once the two vehicles would be moving at the same speed.
        let speed = self.current.min(self.cruise);
        let closing = speed - self.leader_speed;
        let t = (left - self.dt - 0.08).max(0.);
        let slowing = if self.applied > 0. && closing > 0. && closing * left > self.leader_room {
            t.min(closing / self.applied)
        } else {
            0.
        };
        let roll = speed * t - self.applied * slowing * (t - 0.5 * slowing);
        roll <= distance + 0.35
    }
}

pub(super) struct SignalDecision {
    pub pass_signal: bool,
    pub queued_at_signal: bool,
    pub stop_line: Option<f64>,
}

impl World {
    pub(super) fn signal_decision(
        &self,
        vehicle: &Vehicle,
        signals: &JunctionSignalController,
        view: Option<&Frame>,
        speed: ApproachSpeed,
        exception: bool,
    ) -> SignalDecision {
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        let length = vehicle.dimensions(self.config).0;
        let station = vehicle.s_along_lane;
        let light_stop = |lane: &DirectedLane| {
            view.map_or_else(|| red_or_yellow(lane, signals), |v| v.red_or_yellow(lane))
                .then(|| {
                    (self.signal_stop(lane, length) - vehicle.rider.map_or(0., |r| r.setback))
                        .max(0.)
                })
        };
        let position = self.signal_position(vehicle, lane, 0., signals, speed.dt);
        let pass_signal = exception || position.clearing;
        let approach_stop = |lane: &DirectedLane, offset: f64| {
            light_stop(lane)
                .or_else(|| {
                    let left = view?.green_time(lane, self.scenario.event_time)?;
                    let distance = offset + self.signal_line(lane, length) - station;
                    speed
                        .stopping_for_countdown(left, distance)
                        .then(|| self.signal_stop(lane, length))
                })
                .map(|s| s + offset)
        };
        let mut stop_line = if pass_signal {
            None
        } else {
            approach_stop(lane, 0.)
        };

        if lane.left_wait_entry
            && stop_line.is_none()
            && let [next] = lane.successors.as_slice()
        {
            let turn = &self.map.network.driving_lanes[*next];
            stop_line = approach_stop(turn, lane.length);
        }
        // Only react to a downstream signal observed by this driver.
        if view.is_some() && stop_line.is_none() {
            stop_line = self
                .approach_sections(vehicle)
                .find_map(|(section, offset)| approach_stop(section, offset));
        }
        SignalDecision {
            pass_signal,
            stop_line,
            queued_at_signal: !pass_signal && light_stop(lane).is_some(),
        }
    }
}
