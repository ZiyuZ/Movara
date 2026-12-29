//! Counterfactual car following before and after a lane change.
//! A native driver only has their own profile and the sampled kinematics
//! of nearby actors. Reference models retain their driver-specific inputs.
use super::*;
use crate::simulation::{models::sumo::Integration, native::Frame};
pub(super) struct Forecast<'a> {
    pub world: &'a World,
    pub ego: u64,
    pub length: f64,
    pub view: Option<&'a Frame>,
    pub dt: f64,
}
impl Forecast<'_> {
    pub fn desired(&self, lane: &DirectedLane, car: &Vehicle, s: f64) -> f64 {
        let world = self.world;
        let limit = world.signals.lane_signs[lane.index].limit_at(lane, s);
        if world.traffic_model() == TrafficModelPreset::CarlaTm && !car.is_cyclist() {
            car.carla_tm_cruise(limit, world.traffic_model_params().speed_diff_pct)
        } else {
            limit.min(world.config.cruise_speed_mps * car.driver_profile.speed_scale)
        }
    }

    pub fn predict(
        &self,
        state: Occupant,
        lane: &DirectedLane,
        front: Option<Occupant>,
    ) -> (f64, bool, Option<Leader>) {
        let Self {
            world, view, dt, ..
        } = *self;
        let (id, position, velocity) = state;
        let profile_id = if view.is_some() { self.ego } else { id };
        let car = world
            .vehicle_by_id(profile_id)
            .expect("known lane occupant");
        let cruise = self.desired(lane, car, position);
        let grip = world.effective_friction_at(car.pose.position);
        let mut p = if car.is_cyclist() {
            crate::simulation::cyclists::parameters()
        } else {
            driver_parameters(world.traffic_model_params(), car.driver_profile)
        };
        let model = if car.is_cyclist() {
            TrafficModelPreset::IdmStandard
        } else {
            world.traffic_model()
        };
        let own_length = view
            .and_then(|f| f.observed_length(id))
            .unwrap_or_else(|| car.dimensions(world.config).0);
        let lead = front.map(|(id, s, v)| {
            let other = if view.is_some() {
                None
            } else {
                world.vehicle_by_id(id)
            };
            let other_length = view
                .and_then(|f| f.observed_length(id))
                .unwrap_or_else(|| other.map_or(self.length, |o| o.dimensions(world.config).0));
            let clearance = 0.5 * (own_length + other_length);
            Leader {
                gap: s - position - clearance,
                speed: v,
                apparent_decel: other.map_or(p.comfort_decel * grip, |o| world.apparent_decel(o)),
            }
        });
        let gap = lead.map_or(f64::INFINITY, |l| l.gap);
        let relative = velocity - lead.map_or(cruise, |l| l.speed);
        let driver = model.sumo_driver(p, grip);
        let accel = if model == TrafficModelPreset::CarlaTm {
            p.min_gap_m = car.carla_tm_margin(p.min_gap_m);
            let effective = TrafficModelParams {
                comfort_decel: p.comfort_decel * grip,
                ..p
            };
            let (id, v) = front.map_or((0, cruise), |(id, _, v)| (id, v));
            let (speed, _) = car.carla_tm_controller().drive(
                velocity,
                cruise,
                (gap, v, id),
                f64::INFINITY,
                effective,
                dt,
            );
            (speed - velocity) / dt
        } else if let Some(driver) = driver
            && model == TrafficModelPreset::Krauss
        {
            (driver
                .follow(Integration::Ballistic, velocity, cruise, lead, dt)
                .speed
                - velocity)
                / dt
        } else {
            p.compute_idm_acceleration(velocity, cruise, gap, relative, grip)
        };
        let mut required = p.min_gap_m.max(1.0) + relative.max(0.0) * 0.6;
        if let (Some(driver), Some(lead)) = (driver, lead) {
            required = required.max(driver.secure_gap(velocity, lead.speed, lead.apparent_decel));
        }
        (
            accel,
            gap >= required && accel >= -p.comfort_decel * grip,
            lead,
        )
    }
}
