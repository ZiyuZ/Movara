//! Explain a stopped driver's current constraint without changing its plan.
//! Follow only observed or assigned blockers. A repeated ID describes a
//! dependency cycle in this snapshot, not proof of a persistent deadlock.
use super::{CoreError, StopReason, Vehicle, World};
use crate::road_layout::parameter_error;
use serde::Serialize;
use std::collections::BTreeMap;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Serialize, PartialEq)]
pub struct WaitTrace {
    pub vehicles: Vec<WaitStep>,
    /// Index of the first member of the cycle, excluding any approach queue.
    pub cycle_start: Option<usize>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Serialize, PartialEq)]
pub struct WaitStep {
    pub vehicle: u64,
    pub lane: usize,
    pub stopped_s: f64,
    pub cause: WaitCause,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WaitCause {
    Moving,
    Contact {
        contact: u64,
    },
    StaticContact {
        object: crate::StaticKind,
        object_index: usize,
    },
    Following {
        vehicle: u64,
        gap_m: f64,
    },
    Constraint {
        reason: StopReason,
        target: Option<u64>,
        distance_m: f64,
    },
    Unresolved,
}

impl WaitCause {
    fn next(&self) -> Option<u64> {
        match self {
            Self::Following { vehicle, .. } => Some(*vehicle),
            Self::Constraint {
                reason:
                    StopReason::BlockedExit
                    | StopReason::DepartureDelay
                    | StopReason::MergeCourtesy
                    | StopReason::JunctionQueue
                    | StopReason::Conflict
                    | StopReason::ExternalEgo,
                target,
                ..
            } => *target,
            _ => None,
        }
    }
}

impl World {
    /// A read-only trace at the last completed step. A target may have
    /// left the world since it was observed or may be a pedestrian.
    pub fn wait_trace(&self, id: u64) -> Result<WaitTrace, CoreError> {
        let mut car = self
            .vehicle_by_id(id)
            .ok_or_else(|| parameter_error("vehicle_id", "Unknown road user"))?;
        let mut seen = BTreeMap::new();
        let mut vehicles = Vec::new();
        let cycle_start = loop {
            if let Some(index) = seen.insert(car.id, vehicles.len()) {
                break Some(index);
            }
            let cause = self.wait_cause(car);
            let next = cause.next();
            vehicles.push(WaitStep {
                vehicle: car.id,
                lane: car.lane_index,
                stopped_s: car.stopped_s,
                cause,
            });
            let Some(other) = next.and_then(|target| self.vehicle_by_id(target)) else {
                break None;
            };
            car = other;
        };
        Ok(WaitTrace {
            vehicles,
            cycle_start,
        })
    }

    fn wait_cause(&self, car: &Vehicle) -> WaitCause {
        if let Some(contact) = car.accident_contact_id() {
            return WaitCause::Contact { contact: contact.0 };
        }
        if car.speed >= 0.15 {
            return WaitCause::Moving;
        }
        if let Some(hit) = self.static_stops().get(&car.id) {
            return WaitCause::StaticContact {
                object: hit.kind,
                object_index: hit.object_index,
            };
        }
        let Some(step) = car.longitudinal_step.as_ref() else {
            return WaitCause::Unresolved;
        };
        let gap = if car.is_cyclist() {
            car.rider
                .map_or_else(super::cyclists::parameters, |r| r.parameters())
                .min_gap_m
        } else {
            self.traffic.traffic_model_params.min_gap_m
        };
        // Compare both bounds in the driver's frame. The raw leader gap
        // includes the spacing the driver wants to preserve when stopped.
        let stop = step.stop_distance_m.unwrap_or(f64::INFINITY);
        if let Some((vehicle, gap_m)) = step.leader_id.zip(step.leader_gap_m)
            && gap_m - gap < stop
            && gap_m - gap <= 0.5
        {
            return WaitCause::Following { vehicle, gap_m };
        }
        if let Some(reason) = step.stop_reason
            && stop <= 2.5
        {
            return WaitCause::Constraint {
                reason,
                target: step.stop_id,
                distance_m: stop,
            };
        }
        WaitCause::Unresolved
    }
}
