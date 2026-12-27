use super::*;
use std::collections::BTreeMap;
impl World {
    pub fn step(&mut self, dt: f64) -> Result<TrafficStepStats, CoreError> {
        self.step_with_actions(dt, &[])
    }

    /// Validate the complete batch before consuming events or advancing time.
    /// Vehicles omitted from this tick continue under the native driver.
    pub fn step_with_actions(
        &mut self,
        dt: f64,
        actions: &[AgentAction],
    ) -> Result<TrafficStepStats, CoreError> {
        use crate::road_layout::parameter_error;
        crate::math::validate_dt(dt)?;
        if !actions.is_empty() && self.traffic_model() != crate::TrafficModelPreset::MovaraNative {
            return Err(parameter_error(
                "actions",
                "vehicle actions require MovaraNative",
            ));
        }
        let mut proposals = BTreeMap::new();
        for &action in actions {
            if !action.acceleration_mps2.is_finite() {
                return Err(parameter_error(
                    "acceleration_mps2",
                    "expected finite acceleration",
                ));
            }
            let car = self
                .scenario_vehicle(EntityId(action.vehicle_id))
                .filter(|v| v.accident.is_none())
                .ok_or_else(|| {
                    parameter_error(
                        "vehicle_id",
                        format!(
                            "expected automatic motor vehicle, got {}",
                            action.vehicle_id
                        ),
                    )
                })?;
            if let Some(next) = action.next_lane_index {
                if car.trip.is_some() {
                    return Err(parameter_error(
                        "next_lane_index",
                        "cannot override an assigned trip",
                    ));
                }
                let lane = &self.map.network.driving_lanes[car.lane_index];
                if car.lane_change.is_some()
                    || !self
                        .map
                        .network
                        .usable_successors(lane, false, car.approach)
                        .any(|i| i == next)
                {
                    return Err(parameter_error(
                        "next_lane_index",
                        "expected a motor successor outside an active lane change",
                    ));
                }
            }
            if proposals.insert(car.id, action).is_some() {
                return Err(parameter_error(
                    "vehicle_id",
                    format!("duplicate vehicle {}", car.id),
                ));
            }
        }
        let next = crate::error::ensure_finite("sim_time", self.scenario.event_time + dt)?;
        let mut events = Vec::new();
        let mut engine = std::mem::take(&mut self.scenario.event_engine);
        let intents = if !engine.needs_step() {
            engine.observe(
                self.traffic
                    .vehicles
                    .iter()
                    .chain(&self.traffic.cyclists)
                    .map(|car| (EntityId(car.id), car.pose.position))
                    .chain(
                        self.pedestrians
                            .walkers
                            .iter()
                            .map(|user| (EntityId(user.id), user.pose.position)),
                    ),
            );
            BTreeMap::new()
        } else {
            engine.update(self, self.scenario.event_time, dt, &mut events)
        };
        let stats = self.step_traffic(dt, &intents, &proposals);
        if stats.is_ok() {
            engine.finish_step(self, next, &mut events);
        }
        self.scenario.event_engine = engine;
        let stats = stats?;
        self.scenario.event_time = next;
        self.refresh_signs();
        self.scenario.scenario_events = events;
        Ok(stats)
    }
}
