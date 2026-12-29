//! Stop targets, physical stripes, observed indications and junction reservation rules.
use super::*;
use crate::simulation::native::Frame;

impl World {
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
        .map(|(id, group)| signals.lane_color(id, group, lane))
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

/// Estimate progress at normal launch power. Include a margin for reading the
/// countdown and for queues that move off more slowly than a single car.
pub(super) fn stopping_for_countdown(
    left: f64,
    distance: f64,
    speed: f64,
    cruise: f64,
    acceleration: f64,
    braking: f64,
    dt: f64,
) -> bool {
    if distance <= 0. {
        return false;
    }
    let t = (left - 0.8).max(0.);
    let accel = 0.65 * acceleration;
    let launch = t.min((cruise - speed).max(0.) / accel.max(1e-6));
    let reach = speed * t + accel * launch * (t - 0.5 * launch);
    if distance <= reach {
        return false;
    }
    // Avoid reacting to the margin itself by emergency braking at the
    // line if coasting will clear it before the displayed green ends.
    let comfortable = speed * (0.35 + speed / (2. * braking.max(0.1)));
    let coasting = speed.min(cruise) * (left - dt - 0.08);
    !(distance < comfortable && coasting > distance + 0.35)
}

pub(super) struct ApproachSpeed {
    pub cruise: f64,
    pub acceleration: f64,
    pub braking: f64,
    pub dt: f64,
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
        let ApproachSpeed {
            cruise,
            acceleration,
            braking,
            dt,
        } = speed;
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
        // Overshooting the clearance target is not permission to enter on red.
        let overhang = station - self.signal_line(lane, length);
        let past_line = past_signal_line(overhang, vehicle.speed * dt, aspect(lane, signals));
        let pass_signal = exception || past_line;
        let approach_stop = |lane: &DirectedLane, offset: f64| {
            light_stop(lane)
                .or_else(|| {
                    let left = view?.green_time(lane, self.scenario.event_time)?;
                    let distance = offset + self.signal_line(lane, length) - station;
                    stopping_for_countdown(
                        left,
                        distance,
                        vehicle.speed,
                        cruise,
                        acceleration,
                        braking,
                        dt,
                    )
                    .then(|| self.signal_stop(lane, length))
                })
                .map(|s| s + offset)
        };
        let mut stop_line = if pass_signal {
            None
        } else {
            approach_stop(lane, 0.)
        };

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
