//! Native driver policy, signed pedal request and brake episode accounting.
//! Hydraulic response, traction and integration live in simulation::braking.
use super::{BrakeEpisode, Driver, NativeDriverStep};
use crate::simulation::{
    BrakeConfig, LongitudinalStep, StopReason, TrafficModelParams, World, braking,
};

const SERVICE_JERK: f64 = 4.5;

#[derive(Clone, Copy)]
pub(in crate::simulation) struct DrivingConditions {
    pub stop_id: Option<u64>,
    pub friction: f64,
    pub dt: f64,
    pub pressure: f64,
    pub leader_speed: f64,
    pub parameters: TrafficModelParams,
}

impl Driver {
    pub fn actuate(
        &mut self,
        world: &World,
        step: &mut LongitudinalStep,
        conditions: DrivingConditions,
    ) -> braking::Motion {
        let DrivingConditions {
            stop_id,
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
        let mut command = conditions.request(config, step);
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

impl DrivingConditions {
    fn request(self, config: BrakeConfig, step: &LongitudinalStep) -> f64 {
        let v = step.start_speed;
        let dt = self.dt;
        let mut command = (step.requested_speed - v) / dt;
        let stop = step.stop_distance_m.unwrap_or(f64::INFINITY);
        let comfort = (self.parameters.comfort_decel * self.friction)
            .min(config.physical_limit(self.friction))
            .min(config.emergency_decel);
        let applied = config.deceleration(self.pressure, self.friction);
        // A red light is a fixed obstacle. Reserve an observation tick and
        // remaining pedal travel even when the car is coasting very slowly.
        if step.stop_reason == Some(StopReason::Signal) && stop.is_finite() {
            let remaining = stop - v * (dt + config.brake_response_time_s * (1. - self.pressure));
            if v > 0. && 2. * comfort * remaining <= v * v {
                command = command.min(-v.powi(2) / (2. * remaining.max(0.01)));
            } else if stop <= 1e-5 {
                command = command.min(0.);
            }
        }
        if step.agent_action.is_some()
            || step.emergency_braking
            || comfort <= 0.
            || !matches!(
                step.stop_reason,
                None | Some(
                    StopReason::Signal | StopReason::MergeCourtesy | StopReason::PassengerStop
                )
            )
        {
            return command;
        }
        // Use physical pressure as the state. This also covers a vehicle
        // returning from manual control or emerging from low grip. Releasing
        // it must not create an extra burst of throttle in the same tick.
        let delta = SERVICE_JERK * dt;
        if applied > delta && v > 0. {
            command = command.min(delta - applied);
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
mod tests {
    use super::*;
    #[test]
    fn service_brakes_ramp_only_with_enough_room() {
        let (mut world, _) = crate::simulation::two_lane_test_world();
        let dt = 0.05;
        world.step(dt).unwrap();
        let sample = world.vehicles()[0].longitudinal_step.unwrap();
        let parameters = world.traffic_model_params();
        let request = |gap, emergency| {
            let mut step = LongitudinalStep {
                agent_action: None,
                start_speed: 10.,
                requested_speed: 10. - dt * parameters.comfort_decel,
                stop_reason: None,
                stop_distance_m: None,
                leader_gap_m: Some(gap),
                emergency_braking: emergency,
                ..sample
            };
            Driver::default().actuate(
                &world,
                &mut step,
                DrivingConditions {
                    stop_id: None,
                    pressure: 0.,
                    friction: 1.,
                    dt,
                    leader_speed: 8.,
                    parameters,
                },
            );
            step.native_driver.unwrap().requested_decel_mps2
        };
        assert!((request(100., false) - 4.5 * dt).abs() < 1e-9);
        assert!((request(5., false) - parameters.comfort_decel).abs() < 1e-9);
        assert!((request(100., true) - parameters.comfort_decel).abs() < 1e-9);
    }

    #[test]
    fn native_service_stop_for_signal_and_stationary_leader() {
        use crate::TrafficModelPreset::MovaraNative;
        let (mut world, _) = crate::simulation::two_lane_test_world();
        world.step(0.05).unwrap();
        let sample = world.vehicles()[0].longitudinal_step.unwrap();
        let params = MovaraNative.default_params();
        for dt in [0.02, 0.05, 0.1] {
            for red in [true, false] {
                let mut driver = Driver::default();
                let mut v = 12.;
                let mut pressure = 0.;
                let mut room = 54.;
                let (mut peak, mut jerk, mut prev) = (0_f64, 0_f64, 0_f64);
                for _ in 0..(25. / dt) as usize {
                    let gap = room + params.min_gap_m;
                    let decision =
                        MovaraNative.following_decision(params, v, 14., (gap, 0.), 1., dt);
                    let mut step = LongitudinalStep {
                        start_speed: v,
                        requested_speed: decision.speed.min(decision.emergency_limit),
                        stop_reason: red.then_some(StopReason::Signal),
                        stop_distance_m: red.then_some(room),
                        leader_gap_m: (!red).then_some(gap),
                        leader_id: (!red).then_some(3),
                        stop_id: None,
                        agent_action: None,
                        emergency_braking: decision.speed > decision.emergency_limit,
                        ..sample
                    };
                    let motion = driver.actuate(
                        &world,
                        &mut step,
                        DrivingConditions {
                            stop_id: None,
                            pressure,
                            friction: 1.,
                            dt,
                            leader_speed: 0.,
                            parameters: params,
                        },
                    );
                    let a = motion.at(dt);
                    peak = peak.max(a.peak_decel);
                    let accel = (a.speed - v) / dt;
                    jerk = jerk.max((accel - prev).abs() / dt);
                    prev = accel;
                    room -= a.travel_m;
                    v = a.speed;
                    pressure = a.brake_fraction;
                    assert!(!step.emergency_braking && room >= -1e-3);
                    if v < 0.01 {
                        break;
                    }
                }
                eprintln!(
                    "red={red} dt={dt} clearance error={room:.4} m peak decel={peak:.2} jerk={jerk:.2}"
                );
                assert!(v < 0.01 && room.abs() < 0.1 && peak < params.comfort_decel);
                assert!(jerk <= SERVICE_JERK + 1e-6);
            }
        }
    }

    #[test]
    fn release_is_progressive_without_masking_a_new_threat() {
        let (mut world, _) = crate::simulation::two_lane_test_world();
        world.step(0.05).unwrap();
        let mut step = LongitudinalStep {
            agent_action: None,
            start_speed: 10.,
            requested_speed: 10.05,
            stop_reason: None,
            stop_distance_m: None,
            leader_gap_m: None,
            emergency_braking: false,
            ..world.vehicles()[0].longitudinal_step.unwrap()
        };
        let cond = DrivingConditions {
            stop_id: None,
            pressure: 0.25,
            friction: 1.,
            dt: 0.05,
            leader_speed: 10.,
            parameters: world.traffic_model_params(),
        };
        let config = BrakeConfig::default();
        let initial = config.deceleration(cond.pressure, 1.);
        let released = cond.request(config, &step);
        assert!((released + initial - SERVICE_JERK * cond.dt).abs() < 1e-9);
        step.stop_reason = Some(StopReason::Pedestrian);
        step.stop_distance_m = Some(6.);
        let mut driver = Driver::default();
        let motion = driver.actuate(
            &world,
            &mut step,
            DrivingConditions {
                stop_id: Some(7),
                ..cond
            },
        );
        assert!(step.emergency_braking && motion.at(cond.dt).brake_fraction > cond.pressure);
    }
}
