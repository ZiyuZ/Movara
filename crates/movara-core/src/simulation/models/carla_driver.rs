//! Per-vehicle Traffic Manager state. Kept on the vehicle so cloning a world
//! preserves control history and despawning an actor also removes its queue entry.
use crate::error::CoreError;
use crate::math::DeterministicRng;
use crate::road_layout::parameter_error;
use crate::simulation::models::carla_tm::{Control, Controller, Speed};
use crate::simulation::{RoadNetwork, TrafficModelPreset, Vehicle, World};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarlaTmSettings {
    pub speed: Option<Speed>,
    pub distance_to_leading_vehicle: Option<f64>,
    pub ignore_lights_percentage: Option<f64>,
    pub auto_lane_change: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::simulation) struct Driver {
    settings: CarlaTmSettings,
    controller: Controller,
    route: VecDeque<usize>,
    manual: usize,
    arrival: Option<Arrival>,
    draws: u64,
}

#[derive(Debug, Clone, PartialEq)]
struct Arrival {
    junction: u64,
    entered: f64,
    entry_s: f64,
    stopped: Option<f64>,
    released: bool,
}

impl Driver {
    pub(in crate::simulation) fn set_route(&mut self, route: &[usize]) {
        self.route = route.iter().copied().collect();
        self.manual = route.len();
    }
}

impl World {
    fn carla_tm_actor_index(&self, id: u64) -> Result<usize, CoreError> {
        if self.traffic_model() != TrafficModelPreset::CarlaTm {
            return Err(parameter_error("traffic_model", "CarlaTm required"));
        }
        self.traffic
            .vehicles
            .iter()
            .position(|v| v.id == id)
            .filter(|_| !self.ego.drives(id))
            .ok_or_else(|| parameter_error("vehicle_id", "expected an automatic motor vehicle"))
    }

    /// Replace this actor's overrides. Omitted fields inherit the world defaults.
    pub fn set_carla_tm_settings(
        &mut self,
        id: u64,
        settings: CarlaTmSettings,
    ) -> Result<(), CoreError> {
        let i = self.carla_tm_actor_index(id)?;
        if settings.speed.is_some_and(|s| match s {
            Speed::Percentage(p) => !p.is_finite() || !(s.target(100.0) as f32).is_finite(),
            Speed::KilometersPerHour(k) => !(k as f32).is_finite() || k < 0.0,
        }) || settings
            .distance_to_leading_vehicle
            .is_some_and(|d| !d.is_finite() || d < 0.0)
            || settings
                .ignore_lights_percentage
                .is_some_and(|p| !(0.0..=100.0).contains(&p))
        {
            return Err(parameter_error(
                "carla_tm_settings",
                "invalid speed, distance or light probability",
            ));
        }
        self.traffic.vehicles[i]
            .carla_tm
            .get_or_insert_default()
            .settings = settings;
        Ok(())
    }

    /// A route consists of connected *future* directed lane indices, excluding the current lane.
    pub fn set_carla_tm_route(&mut self, id: u64, route: &[usize]) -> Result<(), CoreError> {
        let i = self.carla_tm_actor_index(id)?;
        let car = &mut self.traffic.vehicles[i];
        let mut lane = car.lane_index;
        if car.lane_change.is_some() {
            return Err(parameter_error(
                "route",
                "cannot replace route during a lane change",
            ));
        }
        let mut approach = car.approach;
        for &next in route {
            if !self
                .map
                .network
                .usable_successors(&self.map.network.driving_lanes[lane], false, approach)
                .any(|j| j == next)
            {
                return Err(parameter_error(
                    "route",
                    format!("lane {next} is not reachable from {lane}"),
                ));
            }
            approach = self.map.network.next_approach(approach, lane, next);
            lane = next;
        }
        self.install_carla_tm_route(id, route)
    }

    pub(in crate::simulation) fn install_carla_tm_route(
        &mut self,
        id: u64,
        route: &[usize],
    ) -> Result<(), CoreError> {
        let i = self.carla_tm_actor_index(id)?;
        let car = &mut self.traffic.vehicles[i];
        car.carla_tm.get_or_insert_default().set_route(route);
        car.trip = None;
        car.planned_successor = route.first().copied();
        Ok(())
    }
}

impl Vehicle {
    pub(in crate::simulation) fn carla_tm_controller(&self) -> Controller {
        self.carla_tm
            .as_ref()
            .map(|tm| tm.controller)
            .unwrap_or_default()
    }

    pub fn carla_tm_control(&self) -> Option<Control> {
        self.carla_tm.as_ref()?.controller.last()
    }

    pub fn carla_tm_route(&self) -> impl Iterator<Item = usize> + '_ {
        self.carla_tm.iter().flat_map(|tm| tm.route.iter().copied())
    }

    pub(in crate::simulation) fn carla_tm_cruise(&self, limit: f64, offset: f64) -> f64 {
        self.carla_tm
            .as_ref()
            .and_then(|tm| tm.settings.speed)
            .unwrap_or(Speed::Percentage(-100.0 * offset))
            .target(limit)
    }

    pub(in crate::simulation) fn carla_tm_lane_changes(&self) -> bool {
        self.carla_tm
            .as_ref()
            .is_none_or(|tm| tm.manual == 0 && tm.settings.auto_lane_change.unwrap_or(true))
    }

    pub(in crate::simulation) fn carla_tm_restore_route(
        &mut self,
        original: &Self,
        path: &[(usize, f64, f64)],
        lane: usize,
    ) {
        let Some(original_tm) = &original.carla_tm else {
            return;
        };
        let tm = self.carla_tm.get_or_insert_default();
        tm.route.clone_from(&original_tm.route);
        tm.manual = original_tm.manual;
        self.planned_successor = original.planned_successor;
        if original.lane_index == lane {
            return;
        }
        for &(index, _, _) in path.iter().skip(1) {
            self.carla_tm_advance_route(index);
            if index == lane {
                break;
            }
        }
    }

    pub(in crate::simulation) fn carla_tm_advance_route(&mut self, next: usize) {
        if let Some(tm) = &mut self.carla_tm {
            if tm.route.pop_front() == Some(next) {
                tm.manual = tm.manual.saturating_sub(1);
            } else {
                tm.route.clear();
                tm.manual = 0;
            }
            self.planned_successor = tm.route.front().copied();
        }
    }

    pub(in crate::simulation) fn carla_tm_ignore_light(&mut self, seed: u64, default: f64) -> bool {
        let tm = self.carla_tm.get_or_insert_default();
        let p = tm
            .settings
            .ignore_lights_percentage
            .map_or(default, |pct| pct / 100.0);
        let key = DeterministicRng::from_seed_and_entity(seed, self.id).next_u64();
        tm.draws = tm.draws.wrapping_add(1);
        DeterministicRng::from_seed_and_entity(key, tm.draws).next_f64() < p
    }

    pub(in crate::simulation) fn carla_tm_queue_entry(&self) -> Option<f64> {
        let arrival = self.carla_tm.as_ref()?.arrival.as_ref()?;
        (!arrival.released).then_some(arrival.entry_s)
    }

    pub(in crate::simulation) fn carla_tm_margin(&self, default: f64) -> f64 {
        self.carla_tm
            .as_ref()
            .and_then(|tm| tm.settings.distance_to_leading_vehicle)
            .unwrap_or(default)
            .max(0.5)
    }

    pub(in crate::simulation) fn carla_tm_follow(
        &mut self,
        target: f64,
        leader: (f64, f64, u64),
        stop: f64,
        mut params: crate::simulation::models::TrafficModelParams,
        friction: f64,
        dt: f64,
    ) -> (f64, f64) {
        params.comfort_decel *= friction;
        self.carla_tm
            .get_or_insert_default()
            .controller
            .drive(self.speed, target, leader, stop, params, dt)
    }
}

/// A junction may include a crossing, a bypass and a grade-separated ramp.
/// Mark only motor paths leading into an unsignalized, same-level crossing.
/// Walk back over contiguous lane sections so a split connector still queues
/// at its entrance. The visited bit also terminates loops.
pub(in crate::simulation) fn crossing_lanes(
    network: &RoadNetwork,
    graph: &crate::ConflictGraph,
) -> Vec<bool> {
    let signals: HashSet<_> = network
        .signalized_junctions
        .iter()
        .map(|j| j.junction_id)
        .collect();
    let lanes = &network.driving_lanes;
    let mut crosses = vec![false; lanes.len()];
    let mut pending = Vec::new();
    let motor = |i: usize| !lanes[i].bicycle_only && lanes[i].can_traverse_from(0.);
    for lane in lanes {
        let Some(id) = lane.junction_id else { continue };
        if !signals.contains(&id)
            && motor(lane.index)
            && graph.lane_conflicts(lane.index).iter().any(|zone| {
                zone.kind == crate::ConflictKind::Crossing
                    && lanes[zone.other_lane].junction_id == Some(id)
                    && motor(zone.other_lane)
            })
        {
            crosses[lane.index] = true;
            pending.push(lane.index);
        }
    }
    while let Some(i) = pending.pop() {
        for &prev in &lanes[i].predecessors {
            if !crosses[prev] && motor(prev) && lanes[prev].junction_id == lanes[i].junction_id {
                crosses[prev] = true;
                pending.push(prev);
            }
        }
    }
    crosses
}

// Measure the five-metre lookahead along the selected route, including
// short sections. A signal or a different junction terminates the approach.
fn queue_entry(
    network: &RoadNetwork,
    crossings: &[bool],
    lane: &crate::DirectedLane,
    station: f64,
    tm: &Driver,
) -> Option<(u64, f64)> {
    if let Some(id) = lane.junction_id {
        return tm
            .arrival
            .as_ref()
            .filter(|a| a.junction == id)
            .map(|_| (id, 0.0));
    }
    if lane.signal_group.is_some() {
        return None;
    }
    let mut entry_s = lane.length;
    for &i in &tm.route {
        if entry_s - station > 5.0 {
            break;
        }
        let next = &network.driving_lanes[i];
        if let Some(id) = next.junction_id {
            return crossings[i].then_some((id, entry_s));
        }
        if next.signal_group.is_some() {
            break;
        }
        entry_s += next.length;
    }
    None
}

/// Update routes and choose one queue head per unsignalized intersection from
/// the same snapshot. Position in the lane loop must not decide priority.
pub(in crate::simulation) fn plan(
    network: &RoadNetwork,
    crossings: &[bool],
    cars: &mut [Vehicle],
    time: f64,
    seed: u64,
) {
    let mut heads = BTreeMap::<u64, (f64, u64)>::new();
    for car in cars.iter_mut().filter(|car| !car.is_cyclist()) {
        let lane = &network.driving_lanes[car.lane_index];
        if car.planned_change(network).is_some() {
            // The current lane's turn queue cannot carry over to the new approach.
            car.carla_tm.get_or_insert_default().arrival = None;
            continue;
        }
        let tm = car.carla_tm.get_or_insert_default();
        if tm
            .route
            .front()
            .is_some_and(|next| !lane.successors.contains(next))
        {
            tm.route.clear();
            tm.manual = 0;
        }
        let mut approach = car.approach;
        let mut last = lane;
        let mut distance = lane.length - car.s_along_lane;
        let horizon = (car.speed * if car.speed > 60.0 / 3.6 { 4.0 } else { 2.0 }).max(15.0);
        for &index in &tm.route {
            approach = network.next_approach(approach, last.index, index);
            last = &network.driving_lanes[index];
            distance += last.length;
            if distance >= horizon {
                break;
            }
        }
        while distance < horizon && tm.route.len() < 64 {
            let options = network.usable_successors(last, false, approach);
            let count = options.clone().count();
            if count == 0 {
                break;
            }
            let index = if tm.route.is_empty()
                && car
                    .planned_successor
                    .is_some_and(|n| options.clone().any(|i| i == n))
            {
                car.planned_successor.unwrap()
            } else {
                let mut rng =
                    DeterministicRng::from_seed_and_entity(seed ^ last.index as u64, car.id);
                options
                    .into_iter()
                    .nth((rng.next_u64() % count as u64) as usize)
                    .unwrap()
            };
            tm.route.push_back(index);
            approach = network.next_approach(approach, last.index, index);
            last = &network.driving_lanes[index];
            distance += last.length;
        }
        if let Some(next) = tm.route.front() {
            car.planned_successor = Some(*next);
        }

        let Some((junction, entry_s)) = queue_entry(network, crossings, lane, car.s_along_lane, tm)
        else {
            tm.arrival = None;
            continue;
        };
        if tm.arrival.as_ref().is_none_or(|a| a.junction != junction) {
            tm.arrival = Some(Arrival {
                junction,
                entered: time,
                entry_s,
                stopped: None,
                released: false,
            });
        }
        let arrival = tm.arrival.as_mut().unwrap();
        arrival.entry_s = entry_s;
        if !arrival.released {
            if car.speed < 0.001 {
                arrival.stopped.get_or_insert(time);
            } else {
                arrival.stopped = None;
            }
        }
        let rank = (arrival.entered, car.id);
        let first = heads.entry(junction).or_insert(rank);
        if rank < *first {
            *first = rank;
        }
    }
    for car in cars {
        if let Some(a) = car.carla_tm.as_mut().and_then(|tm| tm.arrival.as_mut()) {
            a.released =
                heads[&a.junction].1 == car.id && a.stopped.is_some_and(|t| time - t + 1e-9 >= 2.0);
        }
    }
}
