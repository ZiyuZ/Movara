//! Native driver policy, signed pedal request and brake episode accounting.
//! Hydraulic response, traction and integration live in simulation::braking.
use super::{BrakeEpisode, Driver, LongitudinalCause, NativeDriverStep};
use crate::simulation::{
    BrakeConfig, LongitudinalStep, StopReason, World, braking, traffic::longitudinal::Constraints,
};

const SERVICE_JERK: f64 = 4.5;
const SETTLING_S: f64 = 0.7;

/// Keep the speed regulator separate from the leader interaction. Feeding
/// a sudden drop in the posted limit into the fourth power IDM term would
/// turn an ordinary speed adjustment into a near emergency stop.
#[derive(Clone, Copy)]
pub(in crate::simulation) struct RoadPace {
    pub profile: crate::network::geometry::SpeedEnvelope,
    service: f64,
}

impl RoadPace {
    pub fn new(speed: f64, braking: f64, grip: f64, dt: f64, config: BrakeConfig) -> Self {
        use crate::network::geometry::{CURVE_LOOKAHEAD_M, SpeedEnvelope};
        let service = braking
            .min(2. * grip)
            .min(config.physical_limit(grip))
            .min(config.emergency_decel);
        let decel = service.min(1.5 * grip);
        // Reserve two time constants for easing off the pedal near the
        // posted value, plus pressure rise and one discrete observation.
        let reserve_m = speed
            * (2. * SETTLING_S + dt + config.brake_response_time_s + 0.5 * decel / SERVICE_JERK);
        let range_m =
            (reserve_m + speed.powi(2) / (2. * decel.max(0.01))).clamp(CURVE_LOOKAHEAD_M, 400.);
        Self {
            profile: SpeedEnvelope {
                decel,
                reserve_m,
                range_m,
            },
            service,
        }
    }

    pub fn next_speed(self, speed: f64, target: f64, dt: f64) -> f64 {
        if speed <= target {
            return target;
        }
        let decel = self.service.min((speed - target) / SETTLING_S);
        (speed - decel * dt).max(target)
    }
}

impl Driver {
    pub fn actuate(
        &mut self,
        world: &World,
        step: &mut LongitudinalStep,
        input: &Constraints,
        pressure: f64,
        cause: LongitudinalCause,
    ) -> braking::Motion {
        let Constraints {
            dt,
            friction,
            parameters,
            stop_id,
            nearest: (_, leader_speed, _),
            ..
        } = *input;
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
        let mut command = input.pedal_request(config, step, pressure, cause);
        let releasing = command < 0.
            && command < (step.requested_speed - speed) / dt - 1e-9
            && step.agent_action.is_none();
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
            cause: if self.emergency.is_some() {
                LongitudinalCause::Obstacle
            } else if releasing {
                LongitudinalCause::BrakeRelease
            } else {
                cause
            },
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
}

impl Constraints {
    fn pedal_request(
        &self,
        config: BrakeConfig,
        step: &LongitudinalStep,
        pressure: f64,
        cause: LongitudinalCause,
    ) -> f64 {
        let v = step.start_speed;
        let dt = self.dt;
        let mut command = (step.requested_speed - v) / dt;
        let stop = step.stop_distance_m.unwrap_or(f64::INFINITY);
        let comfort = (self.parameters.comfort_decel * self.friction)
            .min(config.physical_limit(self.friction))
            .min(config.emergency_decel);
        let applied = config.deceleration(pressure, self.friction);
        if step.agent_action.is_some()
            || step.emergency_braking
            || cause == LongitudinalCause::Safety
            || comfort <= 0.
            || matches!(
                cause,
                LongitudinalCause::Scenario | LongitudinalCause::Controller
            )
            || (cause == LongitudinalCause::Stop
                && matches!(
                    step.stop_reason,
                    Some(
                        StopReason::Pedestrian
                            | StopReason::Hazard
                            | StopReason::ExternalEgo
                            | StopReason::Conflict
                            | StopReason::JunctionQueue
                            | StopReason::LaneChange
                            | StopReason::BlockedExit
                            | StopReason::SharedLane
                            | StopReason::DepartureDelay
                    )
                ))
        {
            return command;
        }
        // Use physical pressure as the state. This also covers a vehicle
        // returning from manual control or emerging from low grip. Releasing
        // it must not create an extra burst of throttle in the same tick.
        let delta = SERVICE_JERK * dt;
        // After an emergency ends, recover to service pressure at the
        // physical release rate. Only the service range uses comfort jerk.
        if applied > delta && v > 0. {
            command = command.min(delta - applied.min(comfort));
        }
        if command >= -applied - delta || v <= 1. {
            return command;
        }
        // Only delay pressure build-up if a complete comfortable stop fits.
        // A leader might brake now. Do not count on its future displacement.
        let gap = step.leader_gap_m.unwrap_or(f64::INFINITY) - self.parameters.min_gap_m;
        let build = (comfort - applied).max(0.) / SERVICE_JERK;
        let reserve = v * (build + config.brake_response_time_s + dt);
        if stop.min(gap) > reserve + v.powi(2) / (2. * comfort) {
            command.max(-applied - delta)
        } else {
            command
        }
    }
}

#[cfg(test)]
mod tests;
