use super::*;
use crate::events::{ActiveAction, EventWorld, LaneRelation, VehicleIntent, relative};
use crate::{
    EventAction, JunctionSignalSnapshot, LaneSegment, LaneSide, ScenarioEvent, TargetResolution,
    TargetRole,
};

#[derive(Debug, Clone, Copy)]
pub(super) struct CutIn {
    lane: u32,
    side: LaneSide,
    steer_at: f64,
}

impl Simulation {
    fn nearest_event_lane(&self, pose: Pose3) -> Option<&LaneSegment> {
        self.map
            .lanes
            .iter()
            .filter_map(|lane| {
                let start = Pose3::planar(lane.start.x, lane.start.y, lane.heading);
                let (along, side, _) = relative(start, pose.position);
                let length = (lane.end.x - lane.start.x).hypot(lane.end.y - lane.start.y);
                let alignment = (pose.yaw - lane.heading).cos();
                (along >= -0.1
                    && along <= length + 0.1
                    && side.abs() <= lane.width * 0.5
                    && pose.position.z.abs() <= 1.0
                    && alignment >= 0.8)
                    .then_some((side.abs(), lane))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, lane)| lane)
    }

    fn event_pose(&self, id: EntityId) -> Option<Pose3> {
        self.pending_external_poses
            .get(&id)
            .map(|sync| sync.pose)
            .or_else(|| self.entities.get(&id).map(|e| e.pose))
    }

    fn cross_target(&self, p: Vec2) -> Option<Vec2> {
        let half = self.map.roadway_half_width;
        let sidewalk = |p| {
            self.map
                .sidewalks
                .iter()
                .any(|zone| zone.bounds.contains(p))
        };
        if !sidewalk(p) {
            return None;
        }
        let target = if p.x.abs() > p.y.abs().max(half) {
            Vec2::new(p.x, -p.y)
        } else if p.y.abs() > p.x.abs().max(half) {
            Vec2::new(-p.x, p.y)
        } else {
            return None;
        };
        sidewalk(target).then_some(target)
    }

    fn activate_event_cross(
        &mut self,
        event: &ScenarioEvent,
        candidates: &[EntityId],
        rng: &mut DeterministicRng,
        speed: Option<f64>,
    ) -> Option<(EntityId, bool, ActiveAction)> {
        let existing = candidates.iter().find_map(|id| {
            let e = self.entities.get(id)?;
            let EntityMotionModel::Pedestrian {
                params, behavior, ..
            } = &e.model
            else {
                return None;
            };
            if e.control_mode != ControlMode::CoreRuleCruise
                || !matches!(
                    behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                        | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                )
            {
                return None;
            }
            Some((
                *id,
                self.cross_target(e.pose.position.xy())?,
                params.speed_max,
            ))
        });
        let (id, target, max_speed, spawned) = if let Some((id, target, max)) = existing {
            (id, target, max, false)
        } else if event.target.resolution == TargetResolution::ExistingOrSpawn
            && event.target.role == TargetRole::RoadsidePedestrianOrCyclist
        {
            let pose = self.event_pose(self.ego_entity_id?)?;
            let lane = self.nearest_event_lane(pose)?;
            let (sin, cos) = lane.heading.sin_cos();
            let lateral = self.map.roadway_half_width + self.map.config.sidewalk_width * 0.5;
            let start = 15.0 + rng.next_range_f64(0.0, 2.0);
            let mut selected = None;
            for step in 0..9 {
                let forward = start + 3.0 * f64::from(step);
                let at = pose.position;
                for side in [-1.0, 1.0] {
                    let center = if cos.abs() > sin.abs() {
                        Vec2::new(at.x + cos * forward, side * lateral)
                    } else {
                        Vec2::new(side * lateral, at.y + sin * forward)
                    };
                    let spawn = Pose3::planar(center.x, center.y, lane.heading);
                    if let Some(target) = self.cross_target(center)
                        && event.target.filter.accepts(pose, spawn.position)
                        && self.spawn_pose_clear(spawn, Footprint::Circle { radius: 0.35 }, 1.7)
                    {
                        selected = Some((spawn, target));
                        break;
                    }
                }
                if selected.is_some() {
                    break;
                }
            }
            let (pose, target) = selected?;
            let params = PedestrianMotionParams::default();
            let id = self
                .spawn_pedestrian(PedestrianSpawnSpec {
                    control_mode: ControlMode::CoreRuleCruise,
                    pose,
                    initial_velocity: Vec2::ZERO,
                    height: 1.7,
                    params,
                    patrol_waypoints: vec![target],
                })
                .ok()?;
            (id, target, params.speed_max, true)
        } else {
            return None;
        };
        let EntityMotionModel::Pedestrian { behavior, .. } = &mut self.entities.get_mut(&id)?.model
        else {
            return None;
        };
        *behavior = PedestrianBehaviorState::SuddenCross {
            target,
            speed: speed
                .unwrap_or_else(|| rng.next_range_f64(2.8, 3.5))
                .min(max_speed),
        };
        Some((id, spawned, ActiveAction::Crossing(id)))
    }

    fn spawn_scenario_car(
        &mut self,
        event: &ScenarioEvent,
        side: Option<LaneSide>,
        rng: &mut DeterministicRng,
    ) -> Option<EntityId> {
        let ego = self.ego_entity_id?;
        let pose = self.event_pose(ego)?;
        let lane = self.nearest_event_lane(pose)?;
        let start = 14.0 + rng.next_range_f64(0.0, 2.0);
        let mut selected = None;
        for step in 0..12 {
            let advance = start + 3.0 * f64::from(step);
            for dest in self
                .map
                .lanes
                .iter()
                .filter(|dest| dest.arm == lane.arm && dest.is_incoming == lane.is_incoming)
            {
                let (_, lateral, _) = relative(
                    Pose3::planar(lane.start.x, lane.start.y, lane.heading),
                    Vec3::new(dest.start.x, dest.start.y, 0.0),
                );
                let relation = if lateral > 0.0 {
                    LaneSide::Left
                } else {
                    LaneSide::Right
                };
                let fits = side.map_or(lane.id == dest.id, |side| {
                    (lateral.abs() - lane.width).abs() < 0.2 && side.allows(relation)
                });
                if !fits {
                    continue;
                }
                let (s, c) = dest.heading.sin_cos();
                let span = (dest.end.x - dest.start.x).hypot(dest.end.y - dest.start.y);
                let progress = (pose.position.x - dest.start.x) * c
                    + (pose.position.y - dest.start.y) * s
                    + advance;
                if progress < 4.0 || progress > span - if side.is_some() { 19.0 } else { 5.0 } {
                    continue;
                }
                let candidate = Pose3::planar(
                    dest.start.x + progress * c,
                    dest.start.y + progress * s,
                    dest.heading,
                );
                if self.spawn_pose_clear(
                    candidate,
                    Footprint::Rectangle {
                        length: 18.0,
                        width: 1.9,
                    },
                    1.5,
                ) && event.target.filter.accepts(pose, candidate.position)
                {
                    selected = Some((dest.id, candidate, dest.speed_limit.min(8.0)));
                    break;
                }
            }
            if selected.is_some() {
                break;
            }
        }
        let (lane_id, pose, initial_speed) = selected?;
        let id = self
            .spawn_vehicle(VehicleSpawnSpec {
                kind: EntityKind::BackgroundVehicle,
                control_mode: ControlMode::CoreRuleCruise,
                pose,
                initial_speed,
                initial_steering_angle: 0.0,
                length: 4.4,
                width: 1.9,
                height: 1.5,
                params: VehicleKinematicsParams::default(),
                lane_id: Some(lane_id),
            })
            .ok()?;
        if side.is_none() {
            let route = self.scenario_ego_route();
            if let EntityMotionModel::Vehicle {
                route_waypoints, ..
            } = &mut self.entities.get_mut(&id)?.model
            {
                *route_waypoints = route;
            }
        }
        Some(id)
    }

    fn scenario_ego_route(&self) -> Vec<Vec2> {
        let Some(ego) = self.ego_entity_id.and_then(|id| self.entities.get(&id)) else {
            return Vec::new();
        };
        match &ego.model {
            EntityMotionModel::Vehicle {
                route_waypoints, ..
            } => route_waypoints.clone(),
            _ => Vec::new(),
        }
    }

    pub(super) fn event_steering(&self, id: EntityId, pose: Pose3, speed: f64) -> Option<f64> {
        let cut = self.event_cutins.get(&id)?;
        let lane = self.map.lane(cut.lane)?;
        let center = Pose3::planar(lane.start.x, lane.start.y, lane.heading);
        let (_, offset, _) = relative(center, pose.position);
        let offset = if self.sim_time < cut.steer_at {
            0.0
        } else {
            offset
        };
        let heading = lane.heading - offset.atan2(4.0 + speed * 0.45);
        Some(1.4 * crate::math::normalize_angle(heading - pose.yaw))
    }

    pub(super) fn finish_event_cutins(&mut self) {
        if self.event_cutins.is_empty() {
            return;
        }
        let route = self.scenario_ego_route();
        self.event_cutins.retain(|id, cut| {
            let Some(entity) = self.entities.get_mut(id) else {
                return false;
            };
            let Some(lane) = self.map.lane(cut.lane) else {
                return false;
            };
            let (forward, offset, _) = relative(
                Pose3::planar(lane.start.x, lane.start.y, lane.heading),
                entity.pose.position,
            );
            let span = (lane.end.x - lane.start.x).hypot(lane.end.y - lane.start.y);
            if entity.motion_status != MotionStatus::Active || forward > span {
                return false;
            }
            if offset.abs() > 0.23
                || crate::math::normalize_angle(entity.pose.yaw - lane.heading).abs() > 0.12
            {
                return true;
            }
            if let EntityMotionModel::Vehicle {
                lane_id,
                route_waypoints,
                ..
            } = &mut entity.model
            {
                *lane_id = Some(cut.lane);
                route_waypoints.clone_from(&route);
            }
            false
        });
    }

    pub(super) fn scenario_snapshot_entity(&self, entity: &Entity) -> EntitySnapshot {
        let mut snapshot = entity.to_snapshot();
        if self.event_braking.contains(&entity.id) {
            snapshot.brake_light = true;
        }
        if let Some(cut) = self.event_cutins.get(&entity.id) {
            snapshot.left_blinker = cut.side == LaneSide::Left;
            snapshot.right_blinker = cut.side == LaneSide::Right;
        }
        snapshot
    }
}

impl EventWorld for Simulation {
    fn event_entities(&self) -> Vec<EntitySnapshot> {
        self.entities
            .values()
            .map(|entity| {
                let mut e = self.scenario_snapshot_entity(entity);
                if let Some(sync) = self.pending_external_poses.get(&e.id) {
                    e.pose = sync.pose;
                    e.linear_velocity = sync.linear_velocity;
                    e.speed = sync.linear_velocity.xy().length();
                }
                e
            })
            .collect()
    }
    fn event_ego(&self) -> Option<EntityId> {
        self.ego_entity_id
    }
    fn event_signals(&self) -> Vec<JunctionSignalSnapshot> {
        self.signals.snapshots()
    }
    fn event_environment(&self) -> EnvironmentState {
        self.environment
    }
    fn apply_weather(&mut self, state: EnvironmentState, patch: Option<SurfacePatch>) {
        self.environment = state;
        self.surface_patches.extend(patch);
    }
    fn apply_signal(&mut self, junction: u64, mode: JunctionSignalOverride) -> bool {
        self.signals.set_event_override(junction, mode).is_ok()
    }
    fn lane_relation(&self, ego: EntityId, other: EntityId) -> Option<LaneRelation> {
        let a = self.nearest_event_lane(self.event_pose(ego)?)?;
        let b = self.nearest_event_lane(self.event_pose(other)?)?;
        if a.id == b.id {
            return Some(LaneRelation::Same);
        }
        if a.arm != b.arm || a.is_incoming != b.is_incoming {
            return None;
        }
        let (_, side, _) = relative(
            Pose3::planar(a.start.x, a.start.y, a.heading),
            Vec3::new(b.start.x, b.start.y, 0.0),
        );
        ((side.abs() - a.width).abs() < 0.2).then_some(LaneRelation::Adjacent(if side > 0.0 {
            LaneSide::Left
        } else {
            LaneSide::Right
        }))
    }
    fn activate_entity(
        &mut self,
        event: &ScenarioEvent,
        candidates: &[EntityId],
        rng: &mut DeterministicRng,
    ) -> Option<(EntityId, bool, ActiveAction)> {
        let may_spawn = event.target.resolution == TargetResolution::ExistingOrSpawn;
        let drivable = |id: &EntityId| {
            self.entities.get(id).is_some_and(|e| {
                matches!(e.model, EntityMotionModel::Vehicle { .. })
                    && e.control_mode != ControlMode::ExternalPhysics
            })
        };
        match event.action {
            EventAction::SuddenCross { speed_mps, .. } => {
                self.activate_event_cross(event, candidates, rng, speed_mps)
            }
            EventAction::HardBrake {
                decel_mps2,
                target_speed_mps,
                hold_s,
            } => {
                let (id, spawned) = if let Some(id) = candidates.iter().find(|id| drivable(id)) {
                    (*id, false)
                } else if may_spawn && event.target.role == TargetRole::LeadVehicle {
                    (self.spawn_scenario_car(event, None, rng)?, true)
                } else {
                    return None;
                };
                Some((
                    id,
                    spawned,
                    ActiveAction::Brake {
                        id,
                        intent: VehicleIntent {
                            speed: target_speed_mps,
                            decel: Some(decel_mps2),
                        },
                        hold: hold_s,
                        release: None,
                    },
                ))
            }
            EventAction::CutIn {
                side,
                target_speed_mps,
                post_brake_mps2,
            } => {
                let ego = self.ego_entity_id?;
                let lane = self.nearest_event_lane(self.event_pose(ego)?)?.id;
                let adjacent = |id| match self.lane_relation(ego, id) {
                    Some(LaneRelation::Adjacent(actual)) if side.allows(actual) => Some(actual),
                    _ => None,
                };
                let existing = candidates.iter().find_map(|id| {
                    drivable(id)
                        .then(|| adjacent(*id))
                        .flatten()
                        .map(|actual| (*id, actual))
                });
                let (id, actual, spawned) = if let Some((id, actual)) = existing {
                    (id, actual, false)
                } else if may_spawn
                    && let TargetRole::AdjacentVehicle { side: filter } = event.target.role
                {
                    let spawn_side = if side == LaneSide::Either {
                        filter
                    } else {
                        side
                    };
                    if !filter.allows(spawn_side) {
                        return None;
                    }
                    let id = self.spawn_scenario_car(event, Some(spawn_side), rng)?;
                    let Some(LaneRelation::Adjacent(actual)) = self.lane_relation(ego, id) else {
                        return None;
                    };
                    (id, actual, true)
                } else {
                    return None;
                };
                let toward = if actual == LaneSide::Left {
                    LaneSide::Right
                } else {
                    LaneSide::Left
                };
                self.event_cutins.insert(
                    id,
                    CutIn {
                        lane,
                        side: toward,
                        steer_at: self.sim_time + 0.3,
                    },
                );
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
            _ => None,
        }
    }
    fn cut_in_progress(&self, id: EntityId) -> bool {
        self.event_cutins.contains_key(&id)
    }
    fn cancel_cut_in(&mut self, id: EntityId) {
        self.event_cutins.remove(&id);
    }
    fn hazard_pose_ahead(&self, distance: f64) -> Option<Pose3> {
        let pose = self.event_pose(self.ego_entity_id?)?;
        let position = RoadHazard::position_ahead(pose, distance).ok()?;
        matches!(
            self.map.classify_point(position.xy()),
            crate::map::SurfaceKind::Roadway | crate::map::SurfaceKind::Crosswalk
        )
        .then_some(Pose3 { position, ..pose })
    }
    fn event_hazards(&self) -> &[RoadHazard] {
        &self.hazards
    }
    fn insert_event_hazard(&mut self, kind: HazardKind, pose: Pose3) -> bool {
        self.spawn_road_hazard(kind, pose.position, pose.yaw)
            .is_ok()
    }
}
