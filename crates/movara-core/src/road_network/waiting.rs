//! Explain a stopped driver's current constraint without changing its plan.
//! Follow only observed or assigned blockers. A repeated ID describes a
//! dependency cycle in this snapshot, not proof of a persistent deadlock.
use super::{CoreError, NetworkVehicle, OpenWorldTraffic, StopReason};
use crate::road_layout::parameter_error;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize, PartialEq)]
pub struct WaitTrace {
    pub vehicles: Vec<WaitStep>,
    /// Index of the first member of the cycle, excluding any approach queue.
    pub cycle_start: Option<usize>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct WaitStep {
    pub vehicle: u64,
    pub lane: usize,
    pub stopped_s: f64,
    pub cause: WaitCause,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WaitCause {
    Moving,
    Contact {
        contact: u64,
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

impl OpenWorldTraffic {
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

    fn wait_cause(&self, car: &NetworkVehicle) -> WaitCause {
        if let Some(contact) = car.accident_contact_id() {
            return WaitCause::Contact { contact: contact.0 };
        }
        if car.speed >= 0.15 {
            return WaitCause::Moving;
        }
        let Some(step) = car.longitudinal_step.as_ref() else {
            return WaitCause::Unresolved;
        };
        let gap = if car.is_cyclist() {
            super::cyclists::parameters().min_gap_m
        } else {
            self.traffic_model_params.min_gap_m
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RoadNetwork, TrafficFlowConfig, parse_xodr};

    #[test]
    fn distant_change_does_not_hide_a_queue_or_create_a_false_cycle() {
        let source = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
            <road id="1" length="200" junction="-1">
            <planView><geometry s="0" x="0" y="0" hdg="0" length="200"><line/></geometry></planView>
            <lanes><laneSection s="0"><right><lane id="-1" type="driving">
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes></road></OpenDRIVE>"#;
        let network = RoadNetwork::from_opendrive(&parse_xodr(source).unwrap(), 1.).unwrap();
        let mut world = OpenWorldTraffic::new(
            network,
            TrafficFlowConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let id = world.try_enter_vehicle(0).unwrap().unwrap();
        world.step(0.02).unwrap();
        let mut car = world.vehicles[0].clone();
        car.speed = 0.;
        car.stopped_s = 10.;
        let mut step = car.longitudinal_step.unwrap();
        step.leader_id = Some(id + 1);
        step.leader_gap_m = Some(world.traffic_model_params.min_gap_m);
        step.stop_reason = Some(StopReason::LaneChange);
        step.stop_distance_m = Some(98.);
        car.longitudinal_step = Some(step);
        world.vehicles[0] = car.clone();
        step.leader_id = None;
        step.leader_gap_m = None;
        step.stop_reason = Some(StopReason::BlockedExit);
        step.stop_distance_m = Some(0.);
        step.stop_id = Some(id + 2);
        car.id = id + 1;
        car.longitudinal_step = Some(step);
        world.vehicles.push(car.clone());
        let trace = world.wait_trace(id).unwrap();
        assert_eq!(trace.vehicles.len(), 2);
        assert!(matches!(
            trace.vehicles[0].cause,
            WaitCause::Following { .. }
        ));
        assert_eq!(trace.cycle_start, None);
        step.stop_reason = Some(StopReason::Conflict);
        step.stop_id = Some(id + 1);
        car.id = id + 2;
        car.longitudinal_step = Some(step);
        world.vehicles.push(car);
        let trace = world.wait_trace(id).unwrap();
        assert_eq!(trace.cycle_start, Some(1));
        assert_eq!(trace.vehicles.len(), 3);
        // Identifiers on other entity kinds are never links to vehicles.
        world.vehicles[2]
            .longitudinal_step
            .as_mut()
            .unwrap()
            .stop_reason = Some(StopReason::Pedestrian);
        assert_eq!(world.wait_trace(id).unwrap().cycle_start, None);
        world.vehicles[1].speed = 1.;
        assert_eq!(
            world.wait_trace(id).unwrap().vehicles.last().unwrap().cause,
            WaitCause::Moving
        );
        assert!(world.wait_trace(id + 3).is_err());
    }
}
