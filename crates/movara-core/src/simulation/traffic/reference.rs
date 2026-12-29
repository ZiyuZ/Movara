//! Compatibility policies retain their own integration limits, reaction
//! sampling and per-driver state. They do not drive the native actuator.
use super::longitudinal::{Constraints, Response};
use super::*;

impl Constraints {
    pub(super) fn reference_response(
        &self,
        world: &World,
        vehicle: &mut Vehicle,
        model: TrafficModelPreset,
        curve_speed: f64,
        sign_speed: f64,
    ) -> Response {
        let Self {
            dt,
            friction,
            parameters,
            cruise,
            stop_distance,
            free_distance,
            primary,
            adjacent,
            nearest,
            ..
        } = *self;
        let speed = vehicle.speed;
        let profile = vehicle.driver_profile;
        let is_cyclist = vehicle.is_cyclist();
        let braking = parameters.comfort_decel * friction;
        let nearest_gap = nearest.0;
        let sumo = model.sumo_driver(parameters, friction);
        let follow_speed = |gap, leader_speed, apparent_decel| {
            if model == TrafficModelPreset::CarlaTm {
                // TM uses the requested gap as the threshold for a brake
                // command. Physical clearance is enforced independently.
                return crate::simulation::models::FollowingDecision {
                    speed: f64::INFINITY,
                    emergency_limit: crate::simulation::models::stopping_limit(
                        speed,
                        gap - FOLLOW_CLEARANCE_M,
                        leader_speed,
                        2.5 * braking,
                        dt,
                    ),
                    stop_travel_m: f64::INFINITY,
                };
            }
            if let Some(driver) = sumo {
                return driver.decision(
                    speed,
                    cruise,
                    Leader {
                        gap,
                        speed: leader_speed,
                        apparent_decel,
                    },
                    false,
                    dt,
                );
            }
            model.following_decision(parameters, speed, cruise, (gap, leader_speed), friction, dt)
        };
        let stop_speed = if let Some(driver) = sumo {
            driver.decision(
                speed,
                cruise,
                Leader {
                    gap: stop_distance,
                    speed: 0.0,
                    apparent_decel: braking,
                },
                true,
                dt,
            )
        } else if model == TrafficModelPreset::CarlaTm {
            follow_speed(stop_distance + FOLLOW_CLEARANCE_M, 0.0, braking)
        } else {
            follow_speed(stop_distance + parameters.min_gap_m, 0.0, braking)
        };
        let mut following = follow_speed(primary.gap, primary.speed, primary.apparent_decel);
        if let Some(target) = adjacent {
            following = following.combine(follow_speed(
                target.gap,
                target.speed,
                target.apparent_decel,
            ));
        }
        let decision = following.combine(stop_speed);
        let nominal_speed = if model == TrafficModelPreset::CarlaTm {
            let (unconstrained, actual) =
                vehicle.carla_tm_follow(cruise, nearest, stop_distance, parameters, friction, dt);
            following.speed = unconstrained;
            actual
        } else {
            decision.speed
        };
        let mut next = nominal_speed;
        if model != TrafficModelPreset::CarlaTm && profile.reaction_delay_s > 0.0 {
            if vehicle.perceived_accel_timer == 0.0 {
                vehicle.held_accel = ((nominal_speed - speed) / dt).clamp(
                    -2.5 * parameters.comfort_decel * friction,
                    parameters.max_accel,
                );
                vehicle.perceived_accel_timer = profile.reaction_delay_s;
            }
            vehicle.perceived_accel_timer = (vehicle.perceived_accel_timer - dt).max(0.0);
            next = (speed + vehicle.held_accel * dt).clamp(0.0, cruise.max(speed));
            let held_travel = (0.5 * speed + 0.5 * next) * dt;
            // Unfiltered braking can override slow perception near a vehicle or stop line.
            if nearest_gap < 4.0
                || stop_distance <= 4.0
                || held_travel >= stop_distance.min(free_distance)
            {
                next = next.min(nominal_speed);
            }
        }
        next = next.min(vehicle.lc2013.speed_cap());
        // Emergency braking always overrides held reactions.
        let emergency_braking = next > decision.emergency_limit
            || vehicle.carla_tm_control().is_some_and(|c| c.emergency);
        next = next.min(decision.emergency_limit);
        if model == TrafficModelPreset::Krauss {
            // Sample per driver and reaction interval, not per integration
            // tick or position in the update order. Use the tick midpoint.
            let interval =
                ((world.scenario.event_time + 0.5 * dt) / parameters.time_headway_s) as u64;
            let seed =
                DeterministicRng::from_seed_and_entity(world.traffic.dawdle_seed, vehicle.id)
                    .next_u64();
            let draw = DeterministicRng::from_seed_and_entity(seed, interval).next_f64();
            next = (next - parameters.dawdle * parameters.max_accel.min(next) * dt * draw).max(0.0);
        }
        next = next
            .min(curve_speed.max(speed - braking * dt))
            .min(sign_speed);
        let jerk = if is_cyclist { 1.6 } else { MAX_ACCEL_JERK };
        if model != TrafficModelPreset::CarlaTm {
            next = next.min(speed + (vehicle.positive_accel + jerk * dt) * dt);
        }
        if is_cyclist {
            next = next.min(crate::entity::CYCLIST_MAX_SPEED);
        }
        Response {
            cause: Default::default(),
            following_speed: following.speed,
            nominal_speed,
            requested_speed: next.min(self.command_cap(speed)),
            emergency_braking,
            stop_travel: decision.stop_travel_m,
        }
    }
}
