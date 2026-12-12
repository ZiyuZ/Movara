//! Retain the decision at contact, before the stopped vehicle loses its step.
use std::collections::BTreeMap;

use movara_core::{CoreError, NetworkVehicle, OpenWorldTraffic};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct History(BTreeMap<u64, Value>);

impl History {
    pub fn record(&mut self, traffic: &OpenWorldTraffic, step_start_s: f64) {
        let cars = traffic.vehicles();
        self.0
            .retain(|id, _| cars.binary_search_by_key(id, |v| v.id).is_ok());
        for hit in traffic.native_impacts() {
            for (id, other, velocity) in [
                (hit.first, hit.second, hit.first_velocity),
                (hit.second, hit.first, hit.second_velocity),
            ] {
                let Some(car) = cars.iter().find(|v| v.id == id) else {
                    continue;
                };
                // A locked car can be struck again, even within this step.
                // Only its own locking contact owns its pre-impact evidence.
                if car.accident_contact_id() != Some(hit.id) {
                    continue;
                }
                let mut report = match frame(traffic, car) {
                    Ok(frame) => frame,
                    Err(err) => {
                        godot::prelude::godot_warn!("Failed to capture vehicle {id}: {err}");
                        continue;
                    }
                };
                report["impact"] = json!({
                    "contact_id": hit.id,
                    "step_start_s": step_start_s,
                    "time_s": hit.time_s,
                    "other_id": other,
                    "speed": velocity.xy().length().hypot(velocity.z),
                    "relative_speed": hit.relative_speed_mps,
                });
                self.0.insert(id, report);
            }
        }
    }

    pub fn read(
        &self,
        traffic: &OpenWorldTraffic,
        id: u64,
        at_impact: bool,
    ) -> Result<Value, CoreError> {
        if at_impact && let Some(report) = self.0.get(&id) {
            return Ok(report.clone());
        }
        let Some(car) = traffic.vehicles().iter().find(|v| v.id == id) else {
            return Ok(Value::Null);
        };
        let mut report = if car.accident_contact_id().is_some() {
            // The driver no longer updates while the vehicle is locked.
            json!({
                "observation_paused": true,
                "observations": [],
                "step": null,
            })
        } else {
            frame(traffic, car)?
        };
        report["impact"] = self
            .0
            .get(&id)
            .map_or(Value::Null, |saved| saved["impact"].clone());
        Ok(report)
    }
}

fn frame(traffic: &OpenWorldTraffic, car: &NetworkVehicle) -> Result<Value, CoreError> {
    let perception = traffic.native_config(Some(car.id))?.perception;
    let observations = traffic.native_observations(car.id)?;
    Ok(json!({
        "perception": perception,
        "effective_range_m": perception.range_m.min(traffic.environment().fog_visibility_m),
        "step": car.longitudinal_step,
        "observations": observations,
    }))
}
