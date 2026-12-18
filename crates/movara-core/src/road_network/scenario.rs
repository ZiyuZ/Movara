use std::collections::BTreeMap;

use crate::events::{ActiveAction, EventWorld, LaneRelation, VehicleIntent, invalid, relative};
use crate::math::DeterministicRng;
use crate::{
    Command, CoreError, DomainEvent, EntityId, EntitySnapshot, EnvironmentState, EventAction,
    Footprint, HazardKind, JunctionSignalOverride, JunctionSignalSnapshot, LaneSide,
    PedestrianBehaviorState, Pose3, RoadHazard, ScenarioEvent, SurfacePatch, TargetResolution,
    TargetRole, Vec3,
};

use super::traffic::spawn_vehicle;
use super::{LaneChange, NetworkPedestrian, NetworkVehicle, OpenWorldTraffic, TrafficStepStats};

impl OpenWorldTraffic {
    pub fn submit_scenario_command(&mut self, command: Command) -> Result<(), CoreError> {
        match command {
            Command::RegisterScenarioEvents { events } => {
                self.event_engine.register(events, self.event_time, true)
            }
            Command::TriggerScenarioEventNow { event_id } => {
                self.event_engine.trigger_now(&event_id)
            }
            Command::CancelScenarioEvent { event_id } => self.event_engine.cancel(&event_id),
            _ => Err(invalid("expected a scenario event command")),
        }
    }

    pub fn scenario_events(&self) -> &[DomainEvent] {
        &self.scenario_events
    }

    pub fn step(&mut self, dt: f64) -> Result<TrafficStepStats, CoreError> {
        self.step_with_actions(dt, &[])
    }

    /// Validate the complete batch before consuming events or advancing time.
    /// Vehicles omitted from this tick continue under the native driver.
    pub fn step_with_actions(
        &mut self,
        dt: f64,
        actions: &[super::AgentAction],
    ) -> Result<TrafficStepStats, CoreError> {
        use crate::road_layout::parameter_error;
        crate::motion::validate_dt(dt)?;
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
                let lane = &self.network.driving_lanes[car.lane_index];
                if car.lane_change.is_some()
                    || !self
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
        let next = crate::error::ensure_finite("sim_time", self.event_time + dt)?;
        let mut events = Vec::new();
        let mut engine = std::mem::take(&mut self.event_engine);
        let intents = if !engine.needs_step() {
            engine.observe(
                self.road_users()
                    .map(|car| (EntityId(car.id), car.pose.position))
                    .chain(
                        self.pedestrians
                            .iter()
                            .chain(&self.sidewalk_cyclists)
                            .map(|user| (EntityId(user.id), user.pose.position)),
                    ),
            );
            BTreeMap::new()
        } else {
            engine.update(self, self.event_time, dt, &mut events)
        };
        let stats = self.step_traffic(dt, &intents, &proposals);
        if stats.is_ok() {
            engine.finish_step(self, next, &mut events);
        }
        self.event_engine = engine;
        let stats = stats?;
        self.event_time = next;
        self.refresh_signs();
        self.scenario_events = events;
        Ok(stats)
    }

    fn scenario_vehicle(&self, id: EntityId) -> Option<&NetworkVehicle> {
        (!self.ego_external_physics || self.vehicles.first().is_none_or(|ego| ego.id != id.0))
            .then(|| self.vehicles.iter().find(|car| car.id == id.0))
            .flatten()
    }

    fn scenario_ego_lane(&self) -> Option<(usize, f64)> {
        let ego = self.vehicles.first()?;
        if self.ego_external_physics {
            let (lane, station, _) = self.automatic_takeover_pose().ok()?;
            Some((lane, station))
        } else {
            Some((ego.lane_index, ego.s_along_lane))
        }
    }

    fn cut_in_lane(&self, car: &NetworkVehicle, side: LaneSide) -> Option<usize> {
        let ego = self.vehicles.first()?;
        let (ego_lane, ego_station) = self.scenario_ego_lane()?;
        let lane = &self.network.driving_lanes[ego_lane];
        let source = &self.network.driving_lanes[car.lane_index];
        if ego.id == car.id
            || car.lane_change.is_some()
            || lane.is_junction_lane
            || source.is_junction_lane
            || source.length - car.s_along_lane < 8.0 + car.speed * 2.0
        {
            return None;
        }
        let correct_side = (side.allows(LaneSide::Left)
            && lane.left_adjacent_lane == Some(car.lane_index))
            || (side.allows(LaneSide::Right) && lane.right_adjacent_lane == Some(car.lane_index));
        if !correct_side {
            return None;
        }
        let station = source.parallel_station(lane, car.s_along_lane);
        let gap = self.config.vehicle_length + 2.0;
        let change = event_lane_change(source.index, ego_lane);
        let horizon = change.duration_s + change.signal_lead_s;
        (lane.length - station >= 8. + car.speed * 2.
            && lane.can_traverse_from(station)
            && self.may_change_lane(car, ego_lane, horizon)
            && self.road_users().all(|other| {
                if other.id == ego.id {
                    return (ego_station - station).abs() >= gap;
                }
                other
                    .occupied_station(&self.network, ego_lane)
                    .is_none_or(|at| (at - station).abs() >= gap)
            }))
        .then_some(ego_lane)
    }

    fn spawn_event_car(
        &mut self,
        event: &ScenarioEvent,
        side: Option<LaneSide>,
        rng: &mut DeterministicRng,
    ) -> Option<EntityId> {
        let ego = self.vehicles.first()?;
        let (ego_index, ego_station) = self.scenario_ego_lane()?;
        let ego_lane = &self.network.driving_lanes[ego_index];
        let lanes = match side {
            None => [Some(ego_index), None],
            Some(side) => [
                ego_lane
                    .left_adjacent_lane
                    .filter(|_| side.allows(LaneSide::Left)),
                ego_lane
                    .right_adjacent_lane
                    .filter(|_| side.allows(LaneSide::Right)),
            ],
        };
        let clearance = self
            .config
            .min_spawn_clearance_m
            .max(self.config.vehicle_length + 3.0);
        let start = (clearance + ego.speed * 0.6)
            .max(event.target.filter.min_distance_m.unwrap_or(0.0))
            + rng.next_range_f64(0.0, 2.0);
        let end = event
            .target
            .filter
            .max_distance_m
            .unwrap_or(60.0)
            .min(100.0);
        let shape = Footprint::Rectangle {
            length: 2.0 * clearance - self.config.vehicle_length,
            width: self.config.vehicle_width,
        };
        for step in 0..=24 {
            let distance = start + 4.0 * f64::from(step);
            if distance > end {
                break;
            }
            for lane in lanes.into_iter().flatten() {
                let dest = &self.network.driving_lanes[lane];
                let station = ego_lane.parallel_station(dest, ego_station) + distance;
                if dest.is_junction_lane
                    || dest.bicycle_only
                    || !dest.can_traverse_from(station)
                    || !self.lane_permissions.can_spawn(lane, station)
                    || station > dest.length - clearance * 0.5
                    || self.network.lane_conflicts(lane).iter().any(|zone| {
                        station + clearance * 0.5 >= zone.my_s_enter
                            && station - clearance * 0.5 <= zone.my_s_exit
                    })
                {
                    continue;
                }
                let mut car = spawn_vehicle(
                    &self.network,
                    &self.curve_limits,
                    &self.lane_signs,
                    self.config,
                    self.driver_mix
                        .assign(self.next_entity_id, self.config.heterogeneity),
                    lane,
                    station,
                )
                .ok()?;
                if !event.target.filter.accepts(ego.pose, car.pose.position)
                    || !self.spawn_pose_clear(car.pose, shape, self.config.vehicle_height)
                {
                    continue;
                }
                if let Some(side) = side {
                    let Some(target_lane) = self.cut_in_lane(&car, side) else {
                        continue;
                    };
                    car.lane_change = Some(event_lane_change(lane, target_lane));
                }
                let id = EntityId(car.id);
                self.next_entity_id += 1;
                self.total_spawned += 1;
                self.vehicles.push(car);
                return Some(id);
            }
        }
        None
    }

    fn activate_crossing(
        &mut self,
        event: &ScenarioEvent,
        candidates: &[EntityId],
        rng: &mut DeterministicRng,
        speed: Option<f64>,
        allow_cyclist: bool,
    ) -> Option<(EntityId, bool, ActiveAction)> {
        if self
            .pedestrians
            .iter()
            .chain(&self.sidewalk_cyclists)
            .any(|p| p.sudden_cross.is_some())
        {
            return None;
        }
        for id in candidates {
            let Some(p) = self
                .pedestrians
                .iter()
                .chain(&self.sidewalk_cyclists)
                .find(|p| p.id == id.0)
            else {
                continue;
            };
            if (p.cyclist && !allow_cyclist)
                || !matches!(
                    p.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                        | PedestrianBehaviorState::SidewalkRide { .. }
                        | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                )
            {
                continue;
            }
            let Some(route) = self.sudden_cross_route(p) else {
                continue;
            };
            let p = self
                .pedestrians
                .iter_mut()
                .chain(&mut self.sidewalk_cyclists)
                .find(|p| p.id == id.0)?;
            start_crossing(p, route, speed, rng);
            return Some((*id, false, ActiveAction::Crossing(*id)));
        }
        if event.target.resolution != TargetResolution::ExistingOrSpawn
            || event.target.role != TargetRole::RoadsidePedestrianOrCyclist
        {
            return None;
        }
        let ego = self.vehicles.first()?;
        let safe = (12.0 + ego.speed * 0.8).max(event.target.filter.min_distance_m.unwrap_or(0.0));
        let far = event.target.filter.max_distance_m.unwrap_or(48.0);
        let offset = rng.next_range_f64(0.0, 2.0);
        let mut best = None;
        let mut best_distance = f64::INFINITY;
        for (index, path) in self.sidewalks.iter().enumerate() {
            let mut s = 1.0 + offset;
            while s < path.length() - 1.0 {
                let pose = path.pose(s, 1.0).ok()?;
                let (forward, lateral, distance) = relative(ego.pose, pose.position);
                if (safe..=far).contains(&forward)
                    && lateral.abs() <= 12.0
                    && (ego.pose.position.z - pose.position.z).abs() <= 1.0
                    && distance < best_distance
                    && event.target.filter.accepts(ego.pose, pose.position)
                {
                    let mut p = NetworkPedestrian {
                        planned: None,
                        accident: None,
                        id: self.next_entity_id,
                        pose,
                        speed: 0.0,
                        running: false,
                        behavior: PedestrianBehaviorState::SidewalkWalk {
                            waypoint_index: index,
                        },
                        sidewalk_index: index,
                        s_along_path: s,
                        direction: 1.0,
                        sudden_cross: None,
                        walk: Default::default(),
                        cyclist: false,
                    };
                    if let Some(route) = self.sudden_cross_route(&p)
                        && self.spawn_pose_clear(pose, p.footprint(), p.height())
                    {
                        start_crossing(&mut p, route, speed, rng);
                        best_distance = distance;
                        best = Some(p);
                    }
                }
                s += 2.0;
            }
        }
        let p = best?;
        let id = EntityId(p.id);
        self.pedestrians.push(p);
        self.next_entity_id += 1;
        Some((id, true, ActiveAction::Crossing(id)))
    }
}

fn event_lane_change(source: usize, target: usize) -> LaneChange {
    LaneChange {
        source_lane: source,
        target_lane: target,
        progress: 0.0,
        duration_s: 2.0,
        signal_lead_s: 0.3,
    }
}

fn start_crossing(
    p: &mut NetworkPedestrian,
    route: super::pedestrians::SuddenCrossing,
    speed: Option<f64>,
    rng: &mut DeterministicRng,
) {
    let speed = speed.unwrap_or_else(|| {
        if p.cyclist {
            rng.next_range_f64(4.0, 5.2)
        } else {
            rng.next_range_f64(2.8, 3.5)
        }
    });
    p.behavior = PedestrianBehaviorState::SuddenCross {
        target: route.end.xy(),
        speed,
    };
    p.sudden_cross = Some(route);
    p.walk.journey = None;
    p.running = !p.cyclist;
}

impl EventWorld for OpenWorldTraffic {
    fn event_entities(&self) -> Vec<EntitySnapshot> {
        self.entity_snapshots()
    }
    fn event_ego(&self) -> Option<EntityId> {
        self.vehicles.first().map(|car| EntityId(car.id))
    }
    fn event_signals(&self) -> Vec<JunctionSignalSnapshot> {
        self.junction_signals()
    }
    fn event_environment(&self) -> EnvironmentState {
        self.environment
    }
    fn apply_weather(&mut self, state: EnvironmentState, patch: Option<SurfacePatch>) {
        self.environment = state;
        self.refresh_signs();
        self.surface_patches.extend(patch);
    }
    fn apply_signal(&mut self, junction: u64, mode: JunctionSignalOverride) -> bool {
        self.signals.set_event_override(junction, mode).is_ok()
    }
    fn event_junction_distance(&self, id: u64, position: Vec3) -> Option<f64> {
        self.network
            .junction_centers
            .get(&id)
            .copied()
            .or_else(|| {
                self.network
                    .signalized_junctions
                    .iter()
                    .find(|j| j.junction_id == id)
                    .map(|j| j.center)
            })
            .map(|p| (position.x - p.x).hypot(position.y - p.y))
    }
    fn lane_relation(&self, ego: EntityId, other: EntityId) -> Option<LaneRelation> {
        let ego = self.vehicles.iter().find(|car| car.id == ego.0)?;
        let other = self.vehicles.iter().find(|car| car.id == other.0)?;
        let index = if self.vehicles[0].id == ego.id {
            self.scenario_ego_lane()?.0
        } else {
            ego.lane_index
        };
        let lane = &self.network.driving_lanes[index];
        if lane.index == other.lane_index || lane.successors.contains(&other.lane_index) {
            Some(LaneRelation::Same)
        } else if lane.left_adjacent_lane == Some(other.lane_index) {
            Some(LaneRelation::Adjacent(LaneSide::Left))
        } else if lane.right_adjacent_lane == Some(other.lane_index) {
            Some(LaneRelation::Adjacent(LaneSide::Right))
        } else {
            None
        }
    }
    fn road_station(&self, id: EntityId) -> Option<(&str, i32, f64)> {
        let car = self.road_users().find(|car| car.id == id.0)?;
        let (index, station) = if self.ego_external_physics && self.vehicles[0].id == id.0 {
            self.scenario_ego_lane()?
        } else {
            (car.lane_index, car.s_along_lane)
        };
        let lane = &self.network.driving_lanes[index];
        Some((
            &lane.key.road_id,
            lane.key.lane_id,
            lane.road_station(station).ok()?,
        ))
    }
    fn activate_entity(
        &mut self,
        event: &ScenarioEvent,
        candidates: &[EntityId],
        rng: &mut DeterministicRng,
    ) -> Option<(EntityId, bool, ActiveAction)> {
        let may_spawn = event.target.resolution == TargetResolution::ExistingOrSpawn;
        match event.action {
            EventAction::SuddenCross {
                speed_mps,
                allow_cyclist,
            } => self.activate_crossing(event, candidates, rng, speed_mps, allow_cyclist),
            EventAction::CutIn {
                side,
                target_speed_mps,
                post_brake_mps2,
            } => {
                let existing = candidates.iter().find_map(|id| {
                    let car = self.scenario_vehicle(*id)?;
                    Some((*id, self.cut_in_lane(car, side)?))
                });
                let selector_side = match event.target.role {
                    TargetRole::AdjacentVehicle {
                        side: selector_side,
                    } => selector_side,
                    _ => LaneSide::Either,
                };
                let spawn_side = if side == LaneSide::Either {
                    selector_side
                } else {
                    side
                };
                let (id, spawned) = if let Some((id, target)) = existing {
                    let car = self.vehicles.iter_mut().find(|car| car.id == id.0)?;
                    car.lane_change = Some(event_lane_change(car.lane_index, target));
                    (id, false)
                } else if may_spawn
                    && matches!(event.target.role, TargetRole::AdjacentVehicle { .. })
                    && selector_side.allows(spawn_side)
                {
                    (self.spawn_event_car(event, Some(spawn_side), rng)?, true)
                } else {
                    return None;
                };
                Some((
                    id,
                    spawned,
                    ActiveAction::CutIn {
                        id,
                        speed: target_speed_mps,
                        brake: post_brake_mps2,
                    },
                ))
            }
            EventAction::HardBrake {
                decel_mps2,
                target_speed_mps,
                hold_s,
            } => {
                let (id, spawned) = if let Some(id) = candidates
                    .iter()
                    .find(|id| self.scenario_vehicle(**id).is_some())
                {
                    (*id, false)
                } else if may_spawn && event.target.role == TargetRole::LeadVehicle {
                    (self.spawn_event_car(event, None, rng)?, true)
                } else {
                    return None;
                };
                let intent = VehicleIntent {
                    speed: target_speed_mps,
                    decel: Some(decel_mps2),
                };
                Some((
                    id,
                    spawned,
                    ActiveAction::Brake {
                        id,
                        intent,
                        hold: hold_s,
                        release: None,
                    },
                ))
            }
            _ => None,
        }
    }
    fn cut_in_progress(&self, id: EntityId) -> bool {
        self.scenario_vehicle(id)
            .is_some_and(|car| car.lane_change.is_some())
    }
    fn hazard_pose_ahead(&self, distance: f64) -> Option<Pose3> {
        let (mut index, station) = self.scenario_ego_lane()?;
        let mut approach = self.vehicles.first().and_then(|v| v.approach);
        let mut target = station + distance;
        let mut visited = std::collections::BTreeSet::new();
        while visited.insert(index) {
            let lane = &self.network.driving_lanes[index];
            if target <= lane.length {
                return self.network.sample_lane_pose(index, target).ok();
            }
            target -= lane.length;
            let mut successors = self.network.usable_successors(lane, false, approach);
            let next = successors.next()?;
            if successors.next().is_some() {
                return None;
            }
            approach = self.network.next_approach(approach, index, next);
            index = next;
        }
        None
    }
    fn event_hazards(&self) -> &[RoadHazard] {
        &self.hazards
    }
    fn insert_event_hazard(&mut self, kind: HazardKind, pose: Pose3) -> bool {
        self.spawn_road_hazard(kind, pose.position, pose.yaw)
            .is_ok()
    }
}
