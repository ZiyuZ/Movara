//! Boundary between route/perception, the chosen driver policy and vehicle
//! motion. Gathering constraints never writes a candidate speed to the car.
use super::*;
use crate::simulation::{AgentAction, TrafficModelParams, braking::Motion, native::Driver};

#[derive(Clone, Copy)]
pub(in crate::simulation) struct Constraints {
    pub dt: f64,
    pub friction: f64,
    pub parameters: TrafficModelParams,
    pub primary: Leader,
    pub adjacent: Option<Leader>,
    pub nearest: (f64, f64, u64),
    pub stop_distance: f64,
    pub stop_reason: Option<StopReason>,
    pub stop_id: Option<u64>,
    pub free_distance: f64,
    /// Includes turn, merge and passing constraints.
    pub cruise: f64,
    /// Desired speed before applying geometry-dependent manoeuvre limits.
    pub road_speed: f64,
    pub recovery: bool,
    pub intent: Option<crate::events::VehicleIntent>,
}

pub(in crate::simulation) struct Response {
    pub cause: crate::simulation::LongitudinalCause,
    pub following_speed: f64,
    pub nominal_speed: f64,
    pub requested_speed: f64,
    pub emergency_braking: bool,
    pub stop_travel: f64,
}

impl Constraints {
    pub fn command_cap(&self, speed: f64) -> f64 {
        let recovery = if self.recovery {
            YIELD_RECOVERY_SPEED
        } else {
            f64::INFINITY
        };
        self.intent.map_or(recovery, |intent| {
            let rate = intent.decel.unwrap_or(self.parameters.comfort_decel);
            recovery.min((speed - rate * self.dt).max(intent.speed))
        })
    }

    pub(super) fn execute(
        self,
        world: &World,
        vehicle: &mut Vehicle,
        response: Response,
        driver: Option<&mut Driver>,
        agent_action: Option<AgentAction>,
    ) -> (f64, Option<Motion>) {
        let Self {
            stop_distance,
            stop_reason,
            stop_id,
            nearest,
            dt,
            free_distance,
            ..
        } = self;
        let nearest_gap = nearest.0;
        let mut step = crate::simulation::LongitudinalStep {
            native_driver: None,
            agent_action,
            start_speed: vehicle.speed,
            leader_id: nearest_gap.is_finite().then_some(nearest.2),
            leader_gap_m: nearest_gap.is_finite().then_some(nearest_gap),
            stop_reason,
            stop_id,
            stop_distance_m: stop_reason.map(|_| stop_distance),
            requested_travel_m: 0.0,
            travel_limited_m: 0.0,
            path_limited_m: 0.0,
            swept_clipped_m: 0.0,
            following_speed: response.following_speed,
            nominal_speed: response.nominal_speed,
            requested_speed: response.requested_speed,
            emergency_braking: response.emergency_braking,
            travel_limited: false,
            swept_clipped: false,
        };
        let (travel, motion) = if let Some(driver) = driver {
            let trajectory = driver.actuate(
                world,
                &mut step,
                &self,
                vehicle.brake_fraction,
                response.cause,
            );
            let sample = trajectory.at(dt);
            vehicle.speed = sample.speed;
            step.requested_travel_m = sample.travel_m;
            vehicle.longitudinal_step = Some(step);
            vehicle.apply_brake_sample(sample, world.scenario.event_time);
            (sample.travel_m, Some(trajectory))
        } else {
            let mut requested = (0.5 * vehicle.speed + 0.5 * response.requested_speed) * dt;
            vehicle.speed = response.requested_speed;
            if vehicle.speed == 0.0 {
                requested = requested.min(response.stop_travel);
            }
            let travel = requested.min(free_distance).min(stop_distance);
            step.requested_travel_m = requested;
            step.travel_limited_m = requested - travel;
            step.travel_limited = travel < requested;
            vehicle.longitudinal_step = Some(step);
            (travel, None)
        };
        if step.travel_limited {
            vehicle.speed = 0.;
        }
        (travel, motion)
    }
}
