use crate::events::{ActiveAction, EventWorld, LaneRelation, VehicleIntent, invalid, relative};
use crate::math::DeterministicRng;
use crate::{
    Command, CoreError, DomainEvent, EntityId, EntitySnapshot, EnvironmentState, EventAction,
    Footprint, HazardKind, JunctionSignalOverride, JunctionSignalSnapshot, LaneSide,
    PedestrianBehaviorState, Pose3, RoadHazard, ScenarioEvent, SurfacePatch, TargetResolution,
    TargetRole, Vec3,
};

use super::traffic::spawn_vehicle;
use super::{LaneChange, Pedestrian, Vehicle, World};

impl World {
    fn event_lane_change(&self, source_lane: usize, target_lane: usize) -> LaneChange {
        // A scripted cut-in is quicker than an ordinary pass, but still
        // gives a visible indication before the lateral sweep begins.
        let native = self.traffic_model() == crate::TrafficModelPreset::MovaraNative;
        LaneChange {
            source_lane,
            target_lane,
            progress: 0.,
            duration_s: if native { 2.9 } else { 2. },
            signal_lead_s: if native { 0.55 } else { 0.3 },
            sweep_m: super::lane_change::MIN_SWEEP_M,
            steering_bias: 0.,
        }
    }

    pub fn submit_scenario_command(&mut self, command: Command) -> Result<(), CoreError> {
        match command {
            Command::RegisterScenarioEvents { events } => self
                .scenario
                .event_engine
                .register(events, self.scenario.event_time),
            Command::TriggerScenarioEventNow { event_id } => {
                self.scenario.event_engine.trigger_now(&event_id)
            }
            Command::CancelScenarioEvent { event_id } => {
                if let Some(action) = self.scenario.event_engine.cancel(&event_id)? {
                    action.cancel(self);
                }
                Ok(())
            }
            _ => Err(invalid("expected a scenario event command")),
        }
    }

    pub(crate) fn event_statuses(&self) -> Vec<crate::events::EventStatus> {
        self.scenario.event_engine.statuses()
    }

    /// Registered instructions, including completed and cancelled events, in execution order.
    pub fn event_definitions(&self) -> impl Iterator<Item = &ScenarioEvent> {
        self.scenario.event_engine.definitions()
    }

    pub fn scenario_events(&self) -> &[DomainEvent] {
        &self.scenario.scenario_events
    }

    pub(super) fn scenario_vehicle(&self, id: EntityId) -> Option<&Vehicle> {
        (!self.ego.external() || self.ego_vehicle().is_none_or(|ego| ego.id != id.0))
            .then(|| self.traffic.vehicles.iter().find(|car| car.id == id.0))
            .flatten()
    }

    fn scenario_ego_lane(&self) -> Option<(usize, f64)> {
        let ego = self.ego_vehicle()?;
        if self.ego.external() {
            let (lane, station, _) = self.automatic_takeover_pose().ok()?;
            Some((lane, station))
        } else {
            Some((ego.lane_index, ego.s_along_lane))
        }
    }

    fn cut_in_lane(&self, car: &Vehicle, side: LaneSide) -> Option<usize> {
        let ego = self.ego_vehicle()?;
        let (ego_lane, ego_station) = self.scenario_ego_lane()?;
        let lane = &self.map.network.driving_lanes[ego_lane];
        let source = &self.map.network.driving_lanes[car.lane_index];
        if ego.id == car.id
            || car.lane_change.is_some()
            || lane.is_junction_lane
            || source.is_junction_lane
            || car.lateral.is_some()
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
        let change = self.event_lane_change(source.index, ego_lane);
        let horizon = change.duration_s + change.signal_lead_s;
        let room = if self.traffic_model() == crate::TrafficModelPreset::MovaraNative {
            8. + (car.speed * horizon).max(super::lane_change::MIN_SWEEP_M)
        } else {
            8. + car.speed * 2.
        };
        (lane.length - station >= room
            && source.length - car.s_along_lane >= room
            && lane.can_traverse_from(station)
            && self.may_change_lane(
                car,
                ego_lane,
                super::lane_change::Timing::fixed(change.duration_s, change.signal_lead_s),
            )
            && self.road_users().all(|other| {
                if other.id == ego.id {
                    return (ego_station - station).abs() >= gap;
                }
                other
                    .occupied_station(&self.map.network, ego_lane)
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
        let ego = self.ego_vehicle()?;
        let (ego_index, ego_station) = self.scenario_ego_lane()?;
        let ego_lane = &self.map.network.driving_lanes[ego_index];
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
                let dest = &self.map.network.driving_lanes[lane];
                let station = ego_lane.parallel_station(dest, ego_station) + distance;
                if dest.is_junction_lane
                    || dest.bicycle_only
                    || !dest.can_traverse_from(station)
                    || !self.map.lane_permissions.can_spawn(lane, station)
                    || station > dest.length - clearance * 0.5
                    || self
                        .map
                        .conflict_graph
                        .lane_conflicts(lane)
                        .iter()
                        .any(|zone| {
                            station + clearance * 0.5 >= zone.my_s_enter
                                && station - clearance * 0.5 <= zone.my_s_exit
                        })
                {
                    continue;
                }
                let mut car = spawn_vehicle(
                    &self.map.network,
                    &self.map.curve_limits,
                    &self.signals.lane_signs,
                    self.config,
                    self.traffic
                        .driver_mix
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
                    car.lane_change = Some(self.event_lane_change(lane, target_lane));
                }
                let id = EntityId(car.id);
                self.next_entity_id += 1;
                self.traffic.total_spawned += 1;
                self.traffic.vehicles.push(car);
                self.refresh_ego();
                return Some(id);
            }
        }
        None
    }

    pub(super) fn begin_crossing(
        &mut self,
        id: u64,
        route: super::pedestrians::SuddenCrossing,
        speed: Option<f64>,
        rng: &mut DeterministicRng,
    ) -> Option<()> {
        if self.ego.drives(id) {
            return None;
        }
        if let Some(p) = self.pedestrians.walkers.iter_mut().find(|p| p.id == id) {
            start_crossing(p, route, speed, rng);
        } else {
            let b = self.traffic.cyclists.iter_mut().find(|b| b.id == id)?;
            let mut p = b.path_user()?;
            start_crossing(&mut p, route, speed, rng);
            b.follow_path(&p);
        }
        Some(())
    }

    fn activate_crossing(
        &mut self,
        event: &ScenarioEvent,
        candidates: &[EntityId],
        rng: &mut DeterministicRng,
        speed: Option<f64>,
        allow_cyclist: bool,
    ) -> Option<(EntityId, bool, ActiveAction)> {
        let riders: Vec<_> = self.path_riders().collect();
        if self
            .pedestrians
            .walkers
            .iter()
            .chain(&riders)
            .any(|p| p.sudden_cross.is_some())
        {
            return None;
        }
        for id in candidates {
            let Some(p) = self
                .pedestrians
                .walkers
                .iter()
                .chain(&riders)
                .find(|p| p.id == id.0)
            else {
                continue;
            };
            if self.ego.drives(p.id)
                || (p.cyclist && !allow_cyclist)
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
            self.begin_crossing(id.0, route, speed, rng)?;
            return Some((*id, false, ActiveAction::Crossing(*id)));
        }
        let placement = match event.action {
            EventAction::CrossFromSide {
                side,
                cyclist,
                ahead_distance_m,
                ..
            } => Some((side, cyclist, ahead_distance_m)),
            _ => None,
        };
        if placement.is_none()
            && (event.target.resolution != TargetResolution::ExistingOrSpawn
                || event.target.role != TargetRole::RoadsidePedestrianOrCyclist)
        {
            return None;
        }
        let ego = self.ego_vehicle()?;
        let safe = (12.0 + ego.speed * 0.8).max(event.target.filter.min_distance_m.unwrap_or(0.0));
        let far = event.target.filter.max_distance_m.unwrap_or(48.0);
        let offset = rng.next_range_f64(0.0, 2.0);
        let mut best = None;
        let mut best_distance = f64::INFINITY;
        for (index, path) in self.map.sidewalks.iter().enumerate() {
            // Intersect the requested cross section with the actual walk path.
            // Do not snap to a different distance if no sidewalk is present.
            let exact = placement.into_iter().flat_map(|(_, _, ahead)| {
                path.points
                    .windows(2)
                    .enumerate()
                    .filter_map(move |(i, pair)| {
                        let a = relative(ego.pose, pair[0]).0;
                        let b = relative(ego.pose, pair[1]).0;
                        let t = (ahead - a) / (b - a);
                        (0.0..=1.).contains(&t).then(|| {
                            path.stations[i] + t * (path.stations[i + 1] - path.stations[i])
                        })
                    })
            });
            let automatic = (0..)
                .map(|i| 1. + offset + 2. * f64::from(i))
                .take_while(|s| placement.is_none() && *s < path.length() - 1.);
            for s in exact.chain(automatic) {
                if s < 1. || s > path.length() - 1. {
                    continue;
                }
                let pose = path.pose(s, 1.0).ok()?;
                let (forward, lateral, distance) = relative(ego.pose, pose.position);
                let at_site = match placement {
                    Some((side, _, ahead)) => {
                        (forward - ahead).abs() < 0.05
                            && side.allows(if lateral > 0. {
                                LaneSide::Left
                            } else {
                                LaneSide::Right
                            })
                    }
                    None => (safe..=far).contains(&forward),
                };
                if at_site
                    && lateral.abs() <= 12.0
                    && (ego.pose.position.z - pose.position.z).abs() <= 1.0
                    && distance < best_distance
                    && event.target.filter.accepts(ego.pose, pose.position)
                {
                    let mut p = Pedestrian {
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
                        cyclist: placement.is_some_and(|(_, bike, _)| bike),
                    };
                    if let Some(route) = self.sudden_cross_route(&p)
                        && (placement.is_none() || relative(ego.pose, route.end).1 * lateral < 0.)
                    {
                        // A newly introduced road user arrives facing the
                        // crossing. Check the oriented bicycle, not the
                        // sidewalk tangent used to locate the cross section.
                        p.pose.yaw = route.heading();
                        if !self.spawn_pose_clear(p.pose, p.footprint(), p.height()) {
                            continue;
                        }
                        start_crossing(&mut p, route, speed, rng);
                        best_distance = distance;
                        best = Some(p);
                    }
                }
            }
        }
        let p = best?;
        let id = EntityId(p.id);
        if p.cyclist {
            self.traffic.cyclists.push(self.path_bike(&p));
        } else {
            self.pedestrians.walkers.push(p);
        }
        self.next_entity_id += 1;
        Some((id, true, ActiveAction::Crossing(id)))
    }
}

fn start_crossing(
    p: &mut Pedestrian,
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
    p.running = !p.cyclist && speed >= 2.;
}

impl EventWorld for World {
    fn event_entities(&self) -> Vec<EntitySnapshot> {
        self.entity_snapshots()
    }
    fn event_ego(&self) -> Option<EntityId> {
        self.ego_entity_id()
    }
    fn event_signals(&self) -> Vec<JunctionSignalSnapshot> {
        self.junction_signals()
    }
    fn event_environment(&self) -> EnvironmentState {
        self.environment.state
    }
    fn apply_weather(&mut self, state: EnvironmentState, patch: Option<SurfacePatch>) {
        self.environment.state = state;
        self.refresh_signs();
        self.environment.surface_patches.extend(patch);
    }
    fn apply_signal(&mut self, junction: u64, mode: JunctionSignalOverride) -> bool {
        self.signals
            .controller
            .set_event_override(junction, mode)
            .is_ok()
    }
    fn event_junction_distance(&self, id: u64, position: Vec3) -> Option<f64> {
        self.map
            .network
            .view
            .junction_centers
            .get(&id)
            .copied()
            .or_else(|| {
                self.map
                    .network
                    .signalized_junctions
                    .iter()
                    .find(|j| j.junction_id == id)
                    .map(|j| j.center)
            })
            .map(|p| (position.x - p.x).hypot(position.y - p.y))
    }
    fn lane_relation(&self, ego: EntityId, other: EntityId) -> Option<LaneRelation> {
        let ego = self.traffic.vehicles.iter().find(|car| car.id == ego.0)?;
        let other = self.traffic.vehicles.iter().find(|car| car.id == other.0)?;
        let index = if self.ego.entity_id == Some(EntityId(ego.id)) {
            self.scenario_ego_lane()?.0
        } else {
            ego.lane_index
        };
        let lane = &self.map.network.driving_lanes[index];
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
        let (index, station) = if self.ego.drives(id.0) {
            self.scenario_ego_lane()?
        } else {
            (car.lane_index, car.s_along_lane)
        };
        let lane = &self.map.network.driving_lanes[index];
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
            EventAction::CrossFromSide { speed_mps, .. } => {
                self.activate_crossing(event, &[], rng, Some(speed_mps), false)
            }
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
                    let target = self.cut_in_lane(car, side)?;
                    Some((*id, self.event_lane_change(car.lane_index, target)))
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
                let (id, spawned) = if let Some((id, change)) = existing {
                    let car = self
                        .traffic
                        .vehicles
                        .iter_mut()
                        .find(|car| car.id == id.0)?;
                    car.lane_change = Some(change);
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
        let mut approach = self.ego_vehicle().and_then(|v| v.approach);
        let mut target = station + distance;
        let mut visited = std::collections::BTreeSet::new();
        while visited.insert(index) {
            let lane = &self.map.network.driving_lanes[index];
            if target <= lane.length {
                return self.map.network.sample_lane_pose(index, target).ok();
            }
            target -= lane.length;
            let mut successors = self.map.network.usable_successors(lane, false, approach);
            let next = successors.next()?;
            if successors.next().is_some() {
                return None;
            }
            approach = self.map.network.next_approach(approach, index, next);
            index = next;
        }
        None
    }
    fn event_hazards(&self) -> &[RoadHazard] {
        &self.environment.hazards
    }
    fn insert_event_hazard(&mut self, kind: HazardKind, pose: Pose3) -> bool {
        self.spawn_road_hazard(kind, pose.position, pose.yaw)
            .is_ok()
    }
}
