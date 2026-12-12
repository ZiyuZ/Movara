//! Single-world deterministic simulation engine (`Send`, zero global state).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

mod scenario;

use crate::behavior::{decide_pedestrian_behavior, decide_vehicle_rule_cruise};
use crate::contact::{
    ActiveContact, ContactHit, SweptEntity, detect_earliest_contact, footprints_overlap,
    interpolate_pose,
};
use crate::entity::{
    ContactId, ControlMode, Entity, EntityId, EntityKind, EntityMotionModel, EntitySnapshot,
    Footprint, MotionStatus, PedestrianBehaviorState,
};
use crate::environment::{EnvironmentState, HazardKind, RoadHazard, SurfacePatch};
use crate::error::{CoreError, ensure_finite};
use crate::events::{EventEngine, VehicleIntent};
use crate::map::{CardinalDirection, IntersectionConfig, StandardIntersection};
use crate::math::{DeterministicRng, Pose3, Vec2, Vec3};
use crate::motion::{
    PedestrianControl, PedestrianMotionParams, PedestrianMotionState, PoseSample, VehicleControl,
    VehicleKinematicsParams, VehicleMotionState, step_pedestrian_motion, step_vehicle_kinematics,
    validate_dt, validate_pedestrian_control, validate_pedestrian_state, validate_substeps,
    validate_vehicle_control, validate_vehicle_state, vehicle_velocity,
};
use crate::schema::{Command, CommandResult, DomainEvent, StepResult, WorldSnapshot};
use crate::signal::{SignalController, SignalGroup, SignalSnapshot, SignalTimingConfig};
use crate::signal_control::{
    JunctionDemand, JunctionSignalController, JunctionSignalOverride, JunctionTiming,
    SignalControllerConfig,
};

/// Top-level simulation configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimulationConfig {
    /// Fixed logic step duration in seconds (default: `0.02`, i.e., 50 Hz).
    pub dt: f64,
    /// Deterministic run seed.
    pub seed: u64,
    /// Number of internal kinematic integration substeps per logic step (default: `4`).
    pub motion_substeps: u32,
    /// Built-in 4-way intersection parameters.
    pub intersection: IntersectionConfig,
    /// Traffic signal cycle timings.
    pub signal_timing: SignalTimingConfig,
}

impl Default for SimulationConfig {
    fn default() -> Self {
        Self {
            dt: 0.02,
            seed: 42,
            motion_substeps: 4,
            intersection: IntersectionConfig::default(),
            signal_timing: SignalTimingConfig::default(),
        }
    }
}

/// Specification for spawning a vehicle entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VehicleSpawnSpec {
    pub kind: EntityKind,
    pub control_mode: ControlMode,
    pub pose: Pose3,
    pub initial_speed: f64,
    pub initial_steering_angle: f64,
    pub length: f64,
    pub width: f64,
    pub height: f64,
    pub params: VehicleKinematicsParams,
    pub lane_id: Option<u32>,
}

/// Specification for spawning a pedestrian entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PedestrianSpawnSpec {
    pub control_mode: ControlMode,
    pub pose: Pose3,
    pub initial_velocity: Vec2,
    pub height: f64,
    pub params: PedestrianMotionParams,
    pub patrol_waypoints: Vec<Vec2>,
}

fn validate_dimension(field: &str, value: f64) -> Result<(), CoreError> {
    ensure_finite(field, value)?;
    if value <= 0.0 {
        return Err(CoreError::InvalidParameter {
            field: field.to_owned(),
            reason: "must be > 0".to_owned(),
        });
    }
    Ok(())
}

fn invalid_transition(id: EntityId, reason: &str) -> CoreError {
    CoreError::InvalidStateTransition {
        entity_id: Some(id),
        reason: reason.to_owned(),
    }
}

fn kind_error(entity: &Entity, expected: EntityKind) -> CoreError {
    CoreError::InvalidEntityKind {
        entity_id: entity.id,
        expected,
        actual: entity.kind,
    }
}

fn require_kind(entity: &Entity, expected: EntityKind) -> Result<(), CoreError> {
    if entity.kind == expected {
        Ok(())
    } else {
        Err(kind_error(entity, expected))
    }
}

fn require_active(entity: &Entity) -> Result<(), CoreError> {
    if entity.motion_status != MotionStatus::Active {
        return Err(invalid_transition(entity.id, "entity is accident-stopped"));
    }
    Ok(())
}

fn require_mode(entity: &Entity, mode: ControlMode) -> Result<(), CoreError> {
    require_active(entity)?;
    if entity.control_mode != mode {
        return Err(CoreError::InvalidStateTransition {
            entity_id: Some(entity.id),
            reason: format!("command requires {mode:?} control mode"),
        });
    }
    Ok(())
}

fn longitudinal_speed(pose: Pose3, velocity: Vec3) -> f64 {
    let (sin, cos) = pose.yaw.sin_cos();
    velocity.x * cos + velocity.y * sin
}

fn append_signal_events(
    events: &mut Vec<DomainEvent>,
    previous: SignalSnapshot,
    current: SignalSnapshot,
) {
    for (group, from, to) in [
        (
            SignalGroup::NorthSouth,
            previous.north_south,
            current.north_south,
        ),
        (SignalGroup::EastWest, previous.east_west, current.east_west),
    ] {
        if from != to {
            events.push(DomainEvent::SignalChanged { group, from, to });
        }
    }
}

/// Build a continuous right-hand-traffic closed loop connecting all 4 arms through the center
/// intersection and clockwise along the inner ring lane (1 cross + 4 T-junctions).
fn build_clover_ring_route(ring_r_in: f64, d: f64) -> Vec<Vec2> {
    let mut pts = Vec::new();
    let end_coord = (ring_r_in * ring_r_in - d * d).max(1.0).sqrt();
    let turn_inset = 5.5_f64.min((end_coord - d) * 0.25);

    // Helper: sample straight segment in ~4m steps (excluding final point to avoid duplicates)
    let push_line = |pts: &mut Vec<Vec2>, a: Vec2, b: Vec2| {
        let dist = (b.x - a.x).hypot(b.y - a.y);
        let steps = (dist / 4.0).ceil().max(1.0) as usize;
        for i in 0..steps {
            let t = i as f64 / steps as f64;
            pts.push(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    };
    // Helper: sample clockwise arc on radius `ring_r_in` from angle `a0` down to `a1`
    let push_cw_arc = |pts: &mut Vec<Vec2>, a0: f64, a1: f64| {
        let steps = 12usize;
        for i in 0..steps {
            let t = i as f64 / steps as f64;
            let a = a0 + (a1 - a0) * t;
            pts.push(Vec2::new(ring_r_in * a.cos(), ring_r_in * a.sin()));
        }
    };

    let delta_angle = (d + turn_inset).atan2(end_coord - turn_inset);

    // 1. South->North straight (x = +d), then clockwise arc North->East
    push_line(
        &mut pts,
        Vec2::new(d, -(end_coord - turn_inset)),
        Vec2::new(d, end_coord - turn_inset),
    );
    push_cw_arc(
        &mut pts,
        std::f64::consts::FRAC_PI_2 - delta_angle,
        delta_angle,
    );

    // 2. East->West straight (y = +d), then clockwise arc West->North
    push_line(
        &mut pts,
        Vec2::new(end_coord - turn_inset, d),
        Vec2::new(-(end_coord - turn_inset), d),
    );
    push_cw_arc(
        &mut pts,
        std::f64::consts::PI - delta_angle,
        std::f64::consts::FRAC_PI_2 + delta_angle,
    );

    // 3. North->South straight (x = -d), then clockwise arc South->West
    push_line(
        &mut pts,
        Vec2::new(-d, end_coord - turn_inset),
        Vec2::new(-d, -(end_coord - turn_inset)),
    );
    push_cw_arc(
        &mut pts,
        -std::f64::consts::FRAC_PI_2 - delta_angle,
        -std::f64::consts::PI + delta_angle,
    );

    // 4. West->East straight (y = -d), then clockwise arc East->South
    push_line(
        &mut pts,
        Vec2::new(-(end_coord - turn_inset), -d),
        Vec2::new(end_coord - turn_inset, -d),
    );
    push_cw_arc(
        &mut pts,
        -delta_angle,
        -std::f64::consts::FRAC_PI_2 + delta_angle,
    );

    pts
}

/// Pending external pose sync submitted for the next logic step.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PendingExternalPose {
    pose: Pose3,
    linear_velocity: Vec3,
    angular_velocity: Vec3,
}

/// Single-world deterministic Movara simulation instance.
///
/// Must remain `Send` with zero global mutable state so callers can run multiple
/// independent instances concurrently in outer threads or processes.
#[derive(Debug, Clone)]
pub struct Simulation {
    event_engine: EventEngine,
    scenario_events: Vec<DomainEvent>,
    event_cutins: BTreeMap<EntityId, scenario::CutIn>,
    event_braking: std::collections::BTreeSet<EntityId>,
    config: SimulationConfig,
    map: StandardIntersection,
    signals: JunctionSignalController,
    tick: u64,
    sim_time: f64,
    state_version: u64,
    next_entity_id: u64,
    next_contact_id: u64,
    ego_entity_id: Option<EntityId>,
    entities: BTreeMap<EntityId, Entity>,
    active_contacts: Vec<ActiveContact>,
    environment: EnvironmentState,
    surface_patches: Vec<SurfacePatch>,
    hazards: Vec<RoadHazard>,
    /// Pairs explicitly cleared by `ClearContact` that have not yet separated.
    cleared_contact_pairs: Vec<(EntityId, EntityId)>,
    pending_external_poses: BTreeMap<EntityId, PendingExternalPose>,
    pending_vehicle_controls: BTreeMap<EntityId, VehicleControl>,
    pending_pedestrian_controls: BTreeMap<EntityId, PedestrianControl>,
    pending_events: Vec<DomainEvent>,
}

impl Simulation {
    /// Start a road-normal crossing on an arm of the standard intersection.
    pub fn trigger_sudden_cross(&mut self) -> bool {
        let Some(ego) = self.ego_entity_id.and_then(|id| self.entities.get(&id)) else {
            return false;
        };
        let half = self.map.roadway_half_width;
        let selected = self
            .entities
            .values()
            .filter_map(|entity| {
                let EntityMotionModel::Pedestrian {
                    params, behavior, ..
                } = &entity.model
                else {
                    return None;
                };
                if entity.control_mode != ControlMode::CoreRuleCruise
                    || entity.motion_status != MotionStatus::Active
                    || !matches!(
                        behavior,
                        PedestrianBehaviorState::SidewalkWalk { .. }
                            | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                    )
                    || params.speed_max < 2.8
                {
                    return None;
                }
                let p = entity.pose.position;
                if !self
                    .map
                    .sidewalks
                    .iter()
                    .any(|zone| zone.bounds.contains(p.xy()))
                {
                    return None;
                }
                let target = if p.x.abs() > p.y.abs().max(half) {
                    Vec2::new(p.x, -p.y)
                } else if p.y.abs() > p.x.abs().max(half) {
                    Vec2::new(-p.x, p.y)
                } else {
                    return None;
                };
                self.map
                    .sidewalks
                    .iter()
                    .any(|zone| zone.bounds.contains(target))
                    .then(|| {
                        let (fallback, distance) =
                            crate::road_network::sudden_cross_priority(ego.pose, p);
                        (
                            fallback,
                            distance,
                            entity.id,
                            target,
                            params.speed_max.min(3.15),
                        )
                    })
            })
            .min_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| a.1.total_cmp(&b.1))
                    .then(a.2.cmp(&b.2))
            });
        let Some((_, _, id, target, speed)) = selected else {
            return false;
        };
        let EntityMotionModel::Pedestrian { behavior, .. } = &mut self
            .entities
            .get_mut(&id)
            .expect("selected pedestrian exists")
            .model
        else {
            unreachable!("selected entity is a pedestrian");
        };
        *behavior = PedestrianBehaviorState::SuddenCross { target, speed };
        self.state_version += 1;
        true
    }

    /// Create an empty simulation on the built-in parametric 4-way intersection.
    pub fn new_empty(config: SimulationConfig) -> Result<Self, CoreError> {
        validate_dt(config.dt)?;
        validate_substeps(config.motion_substeps)?;
        let mut signals = JunctionSignalController::new([(0, 0.0, 0.0)]);
        if config.signal_timing != SignalTimingConfig::default() {
            SignalController::new(config.signal_timing)?;
            signals = signals.with_defaults(JunctionTiming {
                ns_green_s: config.signal_timing.green_duration,
                ew_green_s: config.signal_timing.green_duration,
                yellow_s: config.signal_timing.yellow_duration,
                all_red_s: config.signal_timing.all_red_duration,
                offset_s: 0.0,
                ..Default::default()
            });
        }
        Ok(Self {
            event_engine: EventEngine::new(config.seed),
            scenario_events: Vec::new(),
            event_cutins: BTreeMap::new(),
            event_braking: Default::default(),
            config,
            map: StandardIntersection::build(config.intersection)?,
            signals,
            tick: 0,
            sim_time: 0.0,
            state_version: 0,
            next_entity_id: 1,
            next_contact_id: 1,
            ego_entity_id: None,
            entities: BTreeMap::new(),
            active_contacts: Vec::new(),
            environment: EnvironmentState::default(),
            surface_patches: Vec::new(),
            hazards: Vec::new(),
            cleared_contact_pairs: Vec::new(),
            pending_external_poses: BTreeMap::new(),
            pending_vehicle_controls: BTreeMap::new(),
            pending_pedestrian_controls: BTreeMap::new(),
            pending_events: Vec::new(),
        })
    }

    /// Create the default Phase 0 standard intersection scenario:
    /// - 1 ego vehicle (starts in `CoreRuleCruise`, switchable to `ExternalPhysics`)
    /// - Several rule-based background vehicles across arms
    /// - 12 to 16 core-driven pedestrians walking sidewalks and crossing at crosswalks
    /// - Guaranteed zero initial overlap
    pub fn new_standard_intersection(config: SimulationConfig) -> Result<Self, CoreError> {
        let mut simulation = Self::new_empty(config)?;
        let lane_offset = 0.5 * config.intersection.lane_width;
        let ring_r_in = simulation.map.ring_radius - lane_offset;
        let closed_loop = build_clover_ring_route(ring_r_in, lane_offset);

        for arm in [
            CardinalDirection::South,
            CardinalDirection::North,
            CardinalDirection::East,
            CardinalDirection::West,
        ] {
            let lane = simulation
                .map
                .lanes
                .iter()
                .find(|lane| lane.arm == arm && lane.is_incoming)
                .expect("standard map has one or more incoming lanes on every arm");
            let params = VehicleKinematicsParams::default();
            let spawn_dist = (config.intersection.arm_length * 0.62).max(20.0);
            let (hs, hc) = lane.heading.sin_cos();
            // Place each vehicle on its incoming lane at `spawn_dist` from origin
            let start_pos = Vec2::new(
                lane.end.x - hc * (spawn_dist - simulation.map.roadway_half_width),
                lane.end.y - hs * (spawn_dist - simulation.map.roadway_half_width),
            );
            let id = simulation.spawn_vehicle(VehicleSpawnSpec {
                kind: if arm == CardinalDirection::South {
                    EntityKind::EgoVehicle
                } else {
                    EntityKind::BackgroundVehicle
                },
                control_mode: ControlMode::CoreRuleCruise,
                pose: Pose3::planar(start_pos.x, start_pos.y, lane.heading),
                initial_speed: config
                    .intersection
                    .speed_limit
                    .min(params.speed_max)
                    .min(8.0),
                initial_steering_angle: 0.0,
                length: 4.4,
                width: 1.9_f64.min(config.intersection.lane_width * 0.8),
                height: 1.5,
                params,
                lane_id: Some(lane.id),
            })?;
            if let Some(entity) = simulation.entities.get_mut(&id)
                && let EntityMotionModel::Vehicle {
                    route_waypoints, ..
                } = &mut entity.model
            {
                *route_waypoints = closed_loop.clone();
            }
        }
        let half = simulation.map.roadway_half_width;
        let side = half + config.intersection.sidewalk_width * 0.5;
        let middle = half
            + config.intersection.crosswalk_setback
            + config.intersection.crosswalk_width * 0.5;
        let route = [
            Vec2::new(middle, -side),
            Vec2::new(middle, side),
            Vec2::new(side, middle),
            Vec2::new(-side, middle),
            Vec2::new(-middle, side),
            Vec2::new(-middle, -side),
            Vec2::new(-side, -middle),
            Vec2::new(side, -middle),
        ];
        let rotate = |point: Vec2, corner| match corner {
            0 => point,
            1 => Vec2::new(-point.y, point.x),
            2 => Vec2::new(-point.x, -point.y),
            _ => Vec2::new(point.y, -point.x),
        };
        let params = PedestrianMotionParams::default();
        for corner in 0..4 {
            for index in 0..3 {
                let point = rotate(
                    Vec2::new(middle + 1.5 + f64::from(index) * 2.4, side),
                    corner,
                );
                let mut waypoints: Vec<Vec2> = (0..route.len())
                    .map(|step| route[(2 * corner + 1 + step) % route.len()])
                    .collect();
                // Alternate clockwise and counter-clockwise patrol directions for natural diversity
                if (corner + index as usize) % 2 == 1 {
                    // Both directions first reach the same curb on the spawn sidewalk.
                    waypoints[1..].reverse();
                }
                simulation.spawn_pedestrian(PedestrianSpawnSpec {
                    control_mode: ControlMode::CoreRuleCruise,
                    pose: Pose3::planar(point.x, point.y, 0.0),
                    initial_velocity: Vec2::ZERO,
                    height: 1.7,
                    params,
                    patrol_waypoints: waypoints,
                })?;
            }
        }
        Ok(simulation)
    }

    /// Spawn a vehicle entity after validating parameters, initial bounds, and zero initial overlap.
    pub fn spawn_vehicle(&mut self, mut spec: VehicleSpawnSpec) -> Result<EntityId, CoreError> {
        let id = EntityId(self.next_entity_id);
        if spec.kind == EntityKind::Pedestrian {
            return Err(CoreError::InvalidEntityKind {
                entity_id: id,
                expected: EntityKind::BackgroundVehicle,
                actual: spec.kind,
            });
        }
        if spec.kind == EntityKind::EgoVehicle && self.ego_entity_id.is_some() {
            return Err(invalid_transition(
                id,
                "the simulation already has an ego vehicle",
            ));
        }
        if spec.control_mode == ControlMode::ExternalPhysics && spec.kind != EntityKind::EgoVehicle
        {
            return Err(invalid_transition(
                id,
                "external physics requires an ego vehicle",
            ));
        }
        if let Some(lane_id) = spec.lane_id
            && self.map.lane(lane_id).is_none()
        {
            return Err(CoreError::InvalidParameter {
                field: "lane_id".to_owned(),
                reason: format!("unknown lane {lane_id}"),
            });
        }
        spec.params.validate()?;
        if spec.kind == EntityKind::Cyclist {
            use crate::entity::{CYCLIST_HEIGHT, CYCLIST_LENGTH, CYCLIST_MAX_SPEED, CYCLIST_WIDTH};
            spec.length = CYCLIST_LENGTH;
            spec.width = CYCLIST_WIDTH;
            spec.height = CYCLIST_HEIGHT;
            spec.params.wheelbase = 1.08;
            spec.params.rear_axle_offset_x = -0.54;
            spec.params.speed_min = 0.0;
            spec.params.speed_max = spec.params.speed_max.min(CYCLIST_MAX_SPEED);
            spec.params.acceleration_max = spec.params.acceleration_max.min(1.35);
            spec.params.turning_radius_min = None;
        }
        let state = VehicleMotionState {
            longitudinal_speed: spec.initial_speed,
            steering_angle: spec.initial_steering_angle,
        };
        validate_vehicle_state(state, &spec.params)?;
        for (field, value) in [
            ("length", spec.length),
            ("width", spec.width),
            ("height", spec.height),
        ] {
            validate_dimension(field, value)?;
        }
        spec.pose.validate_finite("pose")?;
        let (linear_velocity, angular_velocity) =
            vehicle_velocity(spec.pose.yaw, state, &spec.params);
        self.insert_entity(Entity {
            id,
            kind: spec.kind,
            control_mode: spec.control_mode,
            motion_status: MotionStatus::Active,
            footprint: Footprint::Rectangle {
                length: spec.length,
                width: spec.width,
            },
            height: spec.height,
            pose: spec.pose,
            linear_velocity: linear_velocity.validate_finite("linear_velocity")?,
            angular_velocity: angular_velocity.validate_finite("angular_velocity")?,
            acceleration: Vec3::ZERO,
            model: EntityMotionModel::Vehicle {
                params: spec.params,
                state,
                lane_id: spec.lane_id,
                route_waypoints: Vec::new(),
                ring_stop_wait: 0.,
            },
            rng: DeterministicRng::from_seed_and_entity(self.config.seed, id.0),
        })
    }

    /// Spawn a pedestrian entity after validating parameters, initial bounds, and zero initial overlap.
    pub fn spawn_pedestrian(&mut self, spec: PedestrianSpawnSpec) -> Result<EntityId, CoreError> {
        let id = EntityId(self.next_entity_id);
        if spec.control_mode == ControlMode::ExternalPhysics {
            return Err(invalid_transition(
                id,
                "external physics requires an ego vehicle",
            ));
        }
        spec.params.validate()?;
        let state = PedestrianMotionState {
            velocity: spec.initial_velocity,
        };
        validate_pedestrian_state(state, &spec.params)?;
        validate_dimension("height", spec.height)?;
        spec.pose.validate_finite("pose")?;
        for waypoint in &spec.patrol_waypoints {
            waypoint.validate_finite("patrol_waypoint")?;
        }
        self.insert_entity(Entity {
            id,
            kind: EntityKind::Pedestrian,
            control_mode: spec.control_mode,
            motion_status: MotionStatus::Active,
            footprint: Footprint::Circle {
                radius: spec.params.radius,
            },
            height: spec.height,
            pose: spec.pose,
            linear_velocity: Vec3::new(state.velocity.x, state.velocity.y, 0.0),
            angular_velocity: Vec3::ZERO,
            acceleration: Vec3::ZERO,
            model: EntityMotionModel::Pedestrian {
                params: spec.params,
                state,
                behavior: PedestrianBehaviorState::SidewalkWalk { waypoint_index: 0 },
                patrol_waypoints: spec.patrol_waypoints,
            },
            rng: DeterministicRng::from_seed_and_entity(self.config.seed, id.0),
        })
    }

    pub fn set_signal_controller(
        &mut self,
        config: SignalControllerConfig,
    ) -> Result<CommandResult, CoreError> {
        let previous = self.signals.snapshot();
        self.signals.set_signal_controller(config)?;
        Ok(self.commit_signal_change(previous))
    }

    pub fn set_junction_signal(
        &mut self,
        junction_id: u64,
        timing: JunctionTiming,
        override_mode: JunctionSignalOverride,
    ) -> Result<CommandResult, CoreError> {
        let previous = self.signals.snapshot();
        self.signals
            .set_junction_signal(junction_id, timing, override_mode)?;
        Ok(self.commit_signal_change(previous))
    }

    pub fn advance_junction_signal_phase(
        &mut self,
        junction_id: u64,
    ) -> Result<CommandResult, CoreError> {
        let previous = self.signals.snapshot();
        self.signals.advance_junction_signal_phase(junction_id)?;
        Ok(self.commit_signal_change(previous))
    }

    fn commit_signal_change(&mut self, previous: SignalSnapshot) -> CommandResult {
        append_signal_events(&mut self.pending_events, previous, self.signals.snapshot());
        self.state_version += 1;
        CommandResult {
            effective_tick: self.tick,
            state_version: self.state_version,
        }
    }

    fn junction_demand(&self) -> JunctionDemand {
        let mut demand = JunctionDemand::default();
        for entity in self.entities.values() {
            let EntityMotionModel::Vehicle { state, .. } = &entity.model else {
                continue;
            };
            let (sin, cos) = entity.pose.yaw.sin_cos();
            let pos = entity.pose.position.xy();
            let approach = self
                .map
                .lanes
                .iter()
                .filter_map(|lane| {
                    let (ls, lc) = lane.heading.sin_cos();
                    let alignment = lc * cos + ls * sin;
                    let line = lane.stop_line.unwrap_or(lane.start);
                    let (x, y) = (pos.x - line.x, pos.y - line.y);
                    let lateral = (-x * ls + y * lc).abs();
                    let distance = x * lc + y * ls;
                    (alignment >= 0.7
                        && lateral <= lane.width * 0.75
                        && if lane.is_incoming {
                            (-35.0..=0.0).contains(&distance)
                        } else {
                            (0.0..=35.0).contains(&distance)
                        })
                    .then_some((lane, lateral, distance))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((lane, _, distance)) = approach {
                let speed = state.longitudinal_speed.abs();
                if let Some(group) = lane.signal_group {
                    demand.observe_approach(group, -distance, speed);
                } else if speed < 1.5 {
                    // Lane headings are axis-aligned on the built-in map.
                    let direction =
                        usize::from(lane.heading.cos().abs() > lane.heading.sin().abs());
                    demand.downstream[direction] += 1.0;
                }
            }
        }
        demand
    }

    /// Validate and stage/apply a command at the current tick boundary.
    ///
    /// Hard-abort rule: invalid entity ID, kind mismatch, non-finite values, out-of-range controls,
    /// or illegal state transitions (e.g., driving an `AccidentStopped` entity, syncing external pose
    /// for an entity not in `ExternalPhysics`) must return `Err(CoreError)` without mutating state.
    pub fn submit_command(&mut self, command: Command) -> Result<CommandResult, CoreError> {
        match command {
            Command::RegisterScenarioEvents { events } => {
                self.event_engine.register(events, self.sim_time, false)?
            }
            Command::TriggerScenarioEventNow { event_id } => {
                self.event_engine.trigger_now(&event_id)?
            }
            Command::CancelScenarioEvent { event_id } => self.event_engine.cancel(&event_id)?,
            Command::SetSignalController { config } => {
                return self.set_signal_controller(config);
            }
            Command::SetJunctionSignal {
                junction_id,
                timing,
                override_mode,
            } => {
                return self.set_junction_signal(junction_id, timing, override_mode);
            }
            Command::AdvanceJunctionSignalPhase { junction_id } => {
                return self.advance_junction_signal_phase(junction_id);
            }
            Command::SetEgoControlMode { entity_id, mode } => {
                let entity = self.entity(entity_id)?;
                require_kind(entity, EntityKind::EgoVehicle)?;
                require_active(entity)?;
                let from = entity.control_mode;
                if from == mode {
                    return Ok(CommandResult {
                        effective_tick: self.tick,
                        state_version: self.state_version,
                    });
                }
                let entity_mut = self.entities.get_mut(&entity_id).expect("validated entity");
                if from == ControlMode::ExternalPhysics
                    && let EntityMotionModel::Vehicle { params, state, .. } = &mut entity_mut.model
                {
                    ensure_finite("longitudinal_speed", state.longitudinal_speed)?;
                    ensure_finite("steering_angle", state.steering_angle)?;
                    state.longitudinal_speed = state
                        .longitudinal_speed
                        .clamp(params.speed_min, params.speed_max);
                    state.steering_angle = state
                        .steering_angle
                        .clamp(-params.steering_angle_max, params.steering_angle_max);
                }
                entity_mut.control_mode = mode;
                self.pending_external_poses.remove(&entity_id);
                self.pending_vehicle_controls.remove(&entity_id);
                self.pending_events.push(DomainEvent::ControlModeChanged {
                    entity_id,
                    from,
                    to: mode,
                });
            }
            Command::SyncExternalPose {
                entity_id,
                pose,
                linear_velocity,
                angular_velocity,
            } => {
                let entity = self.entity(entity_id)?;
                require_mode(entity, ControlMode::ExternalPhysics)?;
                pose.validate_finite("pose")?;
                linear_velocity.validate_finite("linear_velocity")?;
                angular_velocity.validate_finite("angular_velocity")?;
                ensure_finite(
                    "longitudinal_speed",
                    longitudinal_speed(pose, linear_velocity),
                )?;
                self.pending_external_poses.insert(
                    entity_id,
                    PendingExternalPose {
                        pose,
                        linear_velocity,
                        angular_velocity,
                    },
                );
            }
            Command::SetVehicleControl { entity_id, control } => {
                let entity = self.entity(entity_id)?;
                let EntityMotionModel::Vehicle { params, .. } = &entity.model else {
                    return Err(kind_error(entity, EntityKind::BackgroundVehicle));
                };
                require_mode(entity, ControlMode::ExternalControl)?;
                validate_vehicle_control(entity_id, control, params)?;
                self.pending_vehicle_controls.insert(entity_id, control);
            }
            Command::SetPedestrianControl { entity_id, control } => {
                let entity = self.entity(entity_id)?;
                let EntityMotionModel::Pedestrian { params, .. } = &entity.model else {
                    return Err(kind_error(entity, EntityKind::Pedestrian));
                };
                require_mode(entity, ControlMode::ExternalControl)?;
                validate_pedestrian_control(entity_id, control, params)?;
                self.pending_pedestrian_controls.insert(entity_id, control);
            }
            Command::TriggerPedestrianJaywalk {
                entity_id,
                target,
                speed,
            } => {
                let entity = self.entity(entity_id)?;
                require_kind(entity, EntityKind::Pedestrian)?;
                require_active(entity)?;
                target.validate_finite("target")?;
                ensure_finite("speed", speed)?;
                let entity = self.entities.get_mut(&entity_id).expect("validated entity");
                let EntityMotionModel::Pedestrian {
                    params, behavior, ..
                } = &mut entity.model
                else {
                    unreachable!("pedestrian has a pedestrian motion model");
                };
                if speed <= 0.0 || speed > params.speed_max {
                    return Err(CoreError::ControlOutOfRange {
                        entity_id,
                        field: "speed".to_owned(),
                        value: speed,
                        min: 0.0,
                        max: params.speed_max,
                    });
                }
                *behavior = PedestrianBehaviorState::Jaywalking { target, speed };
                self.pending_events
                    .push(DomainEvent::PedestrianJaywalkTriggered {
                        entity_id,
                        target,
                        speed,
                    });
            }
            Command::SetSignalOverride { group, color } => {
                let previous = self.signals.snapshot();
                self.signals.set_override(group, color);
                append_signal_events(&mut self.pending_events, previous, self.signals.snapshot());
            }
            Command::ClearContact { entity_id } => {
                let entity = self.entity(entity_id)?;
                let MotionStatus::AccidentStopped { contact_id } = entity.motion_status else {
                    return Err(invalid_transition(
                        entity_id,
                        "entity is not stopped by a contact",
                    ));
                };
                let index = self
                    .active_contacts
                    .iter()
                    .position(|contact| contact.id == contact_id)
                    .expect("stopped entity references an active contact");
                let contact = self.active_contacts.remove(index);
                let pair = (contact.first, contact.second);
                if !self.cleared_contact_pairs.contains(&pair) {
                    self.cleared_contact_pairs.push(pair);
                }
                self.finish_contact(contact);
            }
        }
        self.state_version += 1;
        Ok(CommandResult {
            effective_tick: self.tick,
            state_version: self.state_version,
        })
    }

    /// Advance the world by the configured fixed `dt`.
    pub fn step(&mut self) -> Result<StepResult, CoreError> {
        self.step_with_dt(self.config.dt)
    }

    /// Advance the world by an explicit `dt` (must be finite and `> 0`).
    ///
    /// Five-stage synchronous pipeline:
    /// 1. Validate `dt` and apply staged commands / advance signal controller.
    /// 2. Capture committed read-only snapshot for policies.
    /// 3. Resolve built-in policies & external controls for all `Active` entities.
    /// 4. Integrate kinematics / apply external poses, then run iterative swept interval contact
    ///    detection across `[0, dt]`, stopping colliding entities at earliest contact time.
    /// 5. Commit new tick, `sim_time`, `state_version`, and return `StepResult`.
    pub fn step_with_dt(&mut self, dt: f64) -> Result<StepResult, CoreError> {
        if !self.event_engine.needs_step() {
            return self.step_inner(dt);
        }
        // Commit scenario mutations together with the ordinary movement and contact update.
        let mut staged = self.clone();
        let result = staged.step_inner(dt)?;
        *self = staged;
        Ok(result)
    }

    fn step_inner(&mut self, dt: f64) -> Result<StepResult, CoreError> {
        validate_dt(dt)?;
        let sim_time = ensure_finite("sim_time", self.sim_time + dt)?;
        let mut scenario_events = Vec::new();
        let intents = if !self.event_engine.needs_step() {
            self.event_engine.observe(
                self.entities
                    .values()
                    .map(|entity| (entity.id, entity.pose.position)),
            );
            BTreeMap::new()
        } else {
            let mut engine = std::mem::take(&mut self.event_engine);
            let intents = engine.update(self, self.sim_time, dt, &mut scenario_events);
            self.event_engine = engine;
            intents
        };
        let mut signals = self.signals.clone();
        let previous = signals.snapshot();
        signals.advance(dt, &BTreeMap::from([(0, self.junction_demand())]))?;
        let current = signals.snapshot();
        let mut events = self.pending_events.clone();
        events.extend(scenario_events.iter().cloned());
        append_signal_events(&mut events, previous, current);

        let snapshots: Vec<_> = self.entities.values().map(Entity::to_snapshot).collect();
        let mut entities = self.entities.clone();
        let mut sweeps = Vec::with_capacity(entities.len());
        for entity in entities.values_mut() {
            let start = entity.pose;
            let samples = if entity.motion_status == MotionStatus::Active {
                self.integrate_entity(
                    entity,
                    &snapshots,
                    &current,
                    dt,
                    intents.get(&entity.id),
                    &mut events,
                )?
            } else {
                None
            };
            sweeps.push(SweptEntity {
                id: entity.id,
                footprint: entity.footprint,
                samples: samples.unwrap_or_else(|| {
                    vec![
                        PoseSample {
                            t: 0.0,
                            pose: start,
                        },
                        PoseSample {
                            t: dt,
                            pose: entity.pose,
                        },
                    ]
                }),
            });
        }

        let mut active_contacts = self.active_contacts.clone();
        let mut ignored_contacts = active_contacts.clone();
        for &(first, second) in &self.cleared_contact_pairs {
            ignored_contacts.push(ActiveContact {
                id: ContactId(0),
                first,
                second,
                contact_point: None,
            });
        }
        let mut next_contact_id = self.next_contact_id;
        let mut cursor = 0.0;
        let external_ego = self.ego_entity_id.and_then(|id| {
            let entity = entities.get(&id)?;
            (entity.control_mode == ControlMode::ExternalPhysics).then_some((id, entity.height))
        });
        loop {
            let vehicle_hit = detect_earliest_contact(&sweeps, &ignored_contacts, cursor, dt);
            let hazard_hit = external_ego.and_then(|(id, height)| {
                let vehicle = sweeps.iter().find(|sweep| sweep.id == id)?;
                self.first_hazard_contact(vehicle, height, &ignored_contacts, cursor, dt)
            });
            let hit = match (vehicle_hit, hazard_hit) {
                (Some(vehicle), Some(hazard)) => earlier_contact(vehicle, hazard),
                (Some(hit), None) | (None, Some(hit)) => hit,
                (None, None) => break,
            };
            let contact_id = ContactId(next_contact_id);
            next_contact_id += 1;
            cursor = hit.time_in_step;
            for id in [hit.first, hit.second] {
                let Some(entity) = entities.get_mut(&id) else {
                    continue;
                };
                if entity.motion_status == MotionStatus::Active {
                    let index = sweeps
                        .binary_search_by_key(&id, |sweep| sweep.id)
                        .expect("entity has a sweep");
                    let samples = &mut sweeps[index].samples;
                    entity.pose = interpolate_pose(samples, cursor);
                    entity.motion_status = MotionStatus::AccidentStopped { contact_id };
                    entity.linear_velocity = Vec3::ZERO;
                    entity.angular_velocity = Vec3::ZERO;
                    entity.acceleration = Vec3::ZERO;
                    match &mut entity.model {
                        EntityMotionModel::Vehicle { state, .. } => state.longitudinal_speed = 0.0,
                        EntityMotionModel::Pedestrian { state, .. } => state.velocity = Vec2::ZERO,
                    }
                    samples.truncate(samples.partition_point(|sample| sample.t < cursor));
                    samples.push(PoseSample {
                        t: cursor,
                        pose: entity.pose,
                    });
                    if cursor < dt {
                        samples.push(PoseSample {
                            t: dt,
                            pose: entity.pose,
                        });
                    }
                }
            }
            let position = |id| {
                entities.get(&id).map_or_else(
                    || {
                        self.hazards
                            .iter()
                            .find(|hazard| hazard.id == id.0)
                            .expect("detected hazard exists")
                            .pose
                            .position
                    },
                    |entity| entity.pose.position,
                )
            };
            let first_position = position(hit.first);
            let second_position = position(hit.second);
            let new_contact = ActiveContact {
                id: contact_id,
                first: hit.first,
                second: hit.second,
                contact_point: Some(Vec3::new(
                    first_position.x.midpoint(second_position.x),
                    first_position.y.midpoint(second_position.y),
                    first_position.z.midpoint(second_position.z),
                )),
            };
            active_contacts.push(new_contact);
            ignored_contacts.push(new_contact);
            events.push(DomainEvent::ContactStarted {
                contact_id,
                tick: self.tick,
                time_in_step: cursor,
                first: hit.first,
                second: hit.second,
            });
        }

        let mut cleared_contact_pairs = self.cleared_contact_pairs.clone();
        cleared_contact_pairs.retain(|&(first, second)| {
            match (entities.get(&first), entities.get(&second)) {
                (Some(a), Some(b)) => footprints_overlap(a.footprint, a.pose, b.footprint, b.pose),
                (Some(entity), None) | (None, Some(entity)) => self
                    .hazards
                    .iter()
                    .find(|hazard| {
                        hazard.id
                            == if entity.id == first {
                                second.0
                            } else {
                                first.0
                            }
                    })
                    .is_some_and(|hazard| {
                        hazard.overlaps(entity.pose, entity.footprint, entity.height)
                    }),
                (None, None) => false,
            }
        });

        let from_tick = self.tick;
        self.tick += 1;
        self.sim_time = sim_time;
        self.state_version += 1;
        self.entities = entities;
        self.finish_event_cutins();
        self.event_braking = intents
            .into_iter()
            .filter_map(|(id, intent)| intent.decel.is_some().then_some(id))
            .collect();
        self.signals = signals;
        self.active_contacts = active_contacts;
        self.cleared_contact_pairs = cleared_contact_pairs;
        self.next_contact_id = next_contact_id;
        self.pending_external_poses.clear();
        self.pending_vehicle_controls.clear();
        self.pending_pedestrian_controls.clear();
        self.pending_events.clear();
        if self.event_engine.needs_step() {
            let prior_count = scenario_events.len();
            let mut engine = std::mem::take(&mut self.event_engine);
            engine.finish_step(self, sim_time, &mut scenario_events);
            self.event_engine = engine;
            events.extend(scenario_events[prior_count..].iter().cloned());
        }
        self.scenario_events = scenario_events;
        Ok(StepResult {
            from_tick,
            to_tick: self.tick,
            dt,
            sim_time,
            state_version: self.state_version,
            events,
        })
    }

    fn entity(&self, id: EntityId) -> Result<&Entity, CoreError> {
        self.entities
            .get(&id)
            .ok_or(CoreError::EntityNotFound { entity_id: id })
    }

    fn finish_contact(&mut self, contact: ActiveContact) {
        for id in [contact.first, contact.second] {
            if let Some(entity) = self.entities.get_mut(&id) {
                entity.motion_status = self
                    .active_contacts
                    .iter()
                    .find(|active| active.first == id || active.second == id)
                    .map_or(MotionStatus::Active, |active| {
                        MotionStatus::AccidentStopped {
                            contact_id: active.id,
                        }
                    });
            }
        }
        self.pending_events.push(DomainEvent::ContactEnded {
            contact_id: contact.id,
            tick: self.tick,
            first: contact.first,
            second: contact.second,
        });
    }

    fn first_hazard_contact(
        &self,
        vehicle: &SweptEntity,
        height: f64,
        ignored: &[ActiveContact],
        start: f64,
        end: f64,
    ) -> Option<ContactHit> {
        let mut first = None;
        for hazard in self
            .hazards
            .iter()
            .filter(|hazard| hazard.kind.locks_external_ego())
        {
            let stationary = SweptEntity {
                id: EntityId(hazard.id),
                footprint: hazard.footprint(),
                samples: vec![
                    PoseSample {
                        t: start,
                        pose: hazard.pose,
                    },
                    PoseSample {
                        t: end,
                        pose: hazard.pose,
                    },
                ],
            };
            let pair = [vehicle.clone(), stationary];
            let lower = hazard.pose.position.z - height;
            let upper = hazard.pose.position.z + hazard.height;
            for segment in vehicle.samples.windows(2) {
                let (a, b) = (segment[0], segment[1]);
                let dz = b.pose.position.z - a.pose.position.z;
                let (mut from, mut to) = (a.t.max(start), b.t.min(end));
                if dz == 0.0 {
                    if !(lower..=upper).contains(&a.pose.position.z) {
                        continue;
                    }
                } else {
                    let at_height = |z: f64| a.t + (b.t - a.t) * ((z - a.pose.position.z) / dz);
                    let (c, d) = (at_height(lower), at_height(upper));
                    from = from.max(c.min(d));
                    to = to.min(c.max(d));
                }
                if from <= to
                    && let Some(hit) = detect_earliest_contact(&pair, ignored, from, to)
                {
                    first = Some(first.map_or(hit, |previous| earlier_contact(previous, hit)));
                    break;
                }
            }
        }
        first
    }

    fn insert_entity(&mut self, entity: Entity) -> Result<EntityId, CoreError> {
        let id = entity.id;
        for other in self.entities.values() {
            if footprints_overlap(other.footprint, other.pose, entity.footprint, entity.pose) {
                return Err(CoreError::InitialOverlap {
                    first: other.id,
                    second: id,
                });
            }
        }
        if entity.kind == EntityKind::EgoVehicle {
            self.ego_entity_id = Some(id);
        }
        self.entities.insert(id, entity);
        self.next_entity_id += 1;
        self.state_version += 1;
        Ok(id)
    }

    fn integrate_entity(
        &self,
        entity: &mut Entity,
        snapshots: &[EntitySnapshot],
        signals: &SignalSnapshot,
        dt: f64,
        intent: Option<&VehicleIntent>,
        events: &mut Vec<DomainEvent>,
    ) -> Result<Option<Vec<PoseSample>>, CoreError> {
        let id = entity.id;
        if entity.control_mode == ControlMode::ExternalPhysics {
            if let Some(sync) = self.pending_external_poses.get(&id) {
                let previous = entity.linear_velocity;
                entity.pose = sync.pose;
                entity.linear_velocity = sync.linear_velocity;
                entity.angular_velocity = sync.angular_velocity;
                entity.acceleration = Vec3::new(
                    (sync.linear_velocity.x - previous.x) / dt,
                    (sync.linear_velocity.y - previous.y) / dt,
                    (sync.linear_velocity.z - previous.z) / dt,
                )
                .validate_finite("acceleration")?;
                let EntityMotionModel::Vehicle { state, .. } = &mut entity.model else {
                    unreachable!("external physics requires an ego vehicle");
                };
                state.longitudinal_speed = longitudinal_speed(sync.pose, sync.linear_velocity);
            }
            return Ok(None);
        }
        match &entity.model {
            EntityMotionModel::Vehicle {
                params,
                state,
                lane_id,
                route_waypoints,
                ..
            } => {
                let mut control = match entity.control_mode {
                    ControlMode::CoreRuleCruise => {
                        decide_vehicle_rule_cruise(entity, &self.map, signals, snapshots)
                    }
                    ControlMode::ExternalControl => self
                        .pending_vehicle_controls
                        .get(&id)
                        .copied()
                        .unwrap_or(VehicleControl {
                            acceleration: 0.0,
                            target_steering_angle: state.steering_angle,
                        }),
                    ControlMode::ExternalPhysics => unreachable!("handled above"),
                };
                let waited = crate::behavior::apply_ring_stop(entity, &self.map, &mut control, dt);
                if entity.control_mode == ControlMode::CoreRuleCruise
                    && let Footprint::Rectangle { length, width } = entity.footprint
                    && let Some(distance) = self
                        .hazards
                        .iter()
                        .filter_map(|hazard| {
                            hazard.stop_distance(entity.pose, length, width, entity.height)
                        })
                        .min_by(f64::total_cmp)
                {
                    let braking = 3.0 * self.effective_friction_at(entity.pose.position);
                    // Ease out to zero near the stop boundary so acceleration
                    // lag does not carry the vehicle into the obstacle.
                    let target_speed = (2.0 * braking * distance).sqrt().min(distance);
                    let speed = state.longitudinal_speed;
                    let mut acceleration = 4.0 * (target_speed - speed);
                    if speed >= target_speed && speed > 0.0 {
                        acceleration =
                            acceleration.min(-speed * speed / (2.0 * distance.max(0.05)));
                    }
                    control.acceleration = control
                        .acceleration
                        .min(acceleration)
                        .max(params.acceleration_min);
                }
                if let Some(steering) =
                    self.event_steering(id, entity.pose, state.longitudinal_speed)
                {
                    control.target_steering_angle =
                        steering.clamp(-params.steering_angle_max, params.steering_angle_max);
                }
                if let Some(intent) = intent {
                    let brake = intent.decel.unwrap_or(-params.acceleration_min);
                    let acceleration = ((intent.speed - state.longitudinal_speed) / dt).max(-brake);
                    control.acceleration = control
                        .acceleration
                        .min(acceleration)
                        .max(params.acceleration_min);
                }
                let result = step_vehicle_kinematics(
                    id,
                    entity.pose,
                    *state,
                    params,
                    control,
                    dt,
                    self.config.motion_substeps,
                )?;
                entity.pose = result.pose;
                entity.linear_velocity = result.linear_velocity;
                entity.angular_velocity = result.angular_velocity;
                entity.acceleration = result.acceleration;
                let route_waypoints = route_waypoints.clone();
                entity.model = EntityMotionModel::Vehicle {
                    params: *params,
                    state: result.state,
                    lane_id: *lane_id,
                    route_waypoints,
                    ring_stop_wait: waited,
                };
                Ok(Some(result.samples))
            }
            EntityMotionModel::Pedestrian {
                params,
                state,
                behavior,
                ..
            } => {
                let (next, control, completed) = match entity.control_mode {
                    ControlMode::CoreRuleCruise => {
                        decide_pedestrian_behavior(entity, &self.map, signals, snapshots)
                    }
                    ControlMode::ExternalControl => (
                        *behavior,
                        self.pending_pedestrian_controls
                            .get(&id)
                            .copied()
                            .unwrap_or(PedestrianControl::Acceleration(Vec2::ZERO)),
                        false,
                    ),
                    ControlMode::ExternalPhysics => unreachable!("handled above"),
                };
                let result = step_pedestrian_motion(id, entity.pose, *state, params, control, dt)?;
                entity.pose = result.pose;
                entity.linear_velocity = result.linear_velocity;
                entity.acceleration = result.acceleration;
                let EntityMotionModel::Pedestrian {
                    state, behavior, ..
                } = &mut entity.model
                else {
                    unreachable!("pedestrian has a pedestrian motion model");
                };
                *state = result.state;
                *behavior = next;
                if completed {
                    events.push(DomainEvent::PedestrianJaywalkCompleted { entity_id: id });
                }
                Ok(Some(result.samples))
            }
        }
    }

    /// Read a committed read-only snapshot of the current world state.
    pub fn snapshot(&self) -> WorldSnapshot {
        WorldSnapshot {
            events: self.scenario_events.clone(),
            tick: self.tick,
            sim_time: self.sim_time,
            state_version: self.state_version,
            signals: self.signals.snapshot(),
            junction_signals: self.signals.snapshots(),
            signal_controller: self.signals.config(),
            entities: self
                .entities
                .values()
                .map(|entity| self.scenario_snapshot_entity(entity))
                .collect(),
            active_contacts: self.active_contacts.clone(),
            environment: self.environment,
            hazards: self.hazards.clone(),
        }
    }

    pub fn environment(&self) -> &EnvironmentState {
        &self.environment
    }

    pub fn set_environment(&mut self, environment: EnvironmentState) -> Result<(), CoreError> {
        environment.validate()?;
        if self.environment != environment {
            self.environment = environment;
            self.state_version += 1;
        }
        Ok(())
    }

    pub fn set_surface_patches(&mut self, patches: Vec<SurfacePatch>) -> Result<(), CoreError> {
        for patch in &patches {
            patch.validate()?;
        }
        if self.surface_patches != patches {
            self.surface_patches = patches;
            self.state_version += 1;
        }
        Ok(())
    }

    pub fn effective_friction_at(&self, pos: Vec3) -> f64 {
        self.environment
            .effective_friction_at(pos, &self.surface_patches)
    }

    pub fn hazards(&self) -> &[RoadHazard] {
        &self.hazards
    }

    pub fn spawn_road_hazard(
        &mut self,
        kind: HazardKind,
        position: Vec3,
        yaw: f64,
    ) -> Result<u64, CoreError> {
        let id = self.next_entity_id;
        let hazard = RoadHazard::new(id, kind, position, yaw)?;
        self.hazards.push(hazard);
        self.next_entity_id += 1;
        self.state_version += 1;
        Ok(id)
    }

    pub fn spawn_hazard_ahead_of_ego(
        &mut self,
        kind: HazardKind,
        distance_m: f64,
    ) -> Result<u64, CoreError> {
        let id = self
            .ego_entity_id
            .ok_or_else(|| CoreError::InvalidStateTransition {
                entity_id: None,
                reason: "no ego vehicle".to_owned(),
            })?;
        let pose = self.entity(id)?.pose;
        self.spawn_road_hazard(
            kind,
            RoadHazard::position_ahead(pose, distance_m)?,
            pose.yaw,
        )
    }

    pub fn clear_road_hazards(&mut self) {
        if self.hazards.is_empty() {
            return;
        }
        let is_hazard = |id: EntityId| self.hazards.iter().any(|hazard| hazard.id == id.0);
        let ended: Vec<_> = self
            .active_contacts
            .extract_if(.., |contact| {
                is_hazard(contact.first) || is_hazard(contact.second)
            })
            .collect();
        self.cleared_contact_pairs
            .retain(|&(first, second)| !is_hazard(first) && !is_hazard(second));
        for contact in ended {
            self.finish_contact(contact);
        }
        self.hazards.clear();
        self.state_version += 1;
    }

    pub fn config(&self) -> &SimulationConfig {
        &self.config
    }

    pub fn map(&self) -> &StandardIntersection {
        &self.map
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn sim_time(&self) -> f64 {
        self.sim_time
    }

    pub fn state_version(&self) -> u64 {
        self.state_version
    }

    pub fn ego_entity_id(&self) -> Option<EntityId> {
        self.ego_entity_id
    }

    pub fn entity_footprint(&self, entity_id: EntityId) -> Option<Footprint> {
        self.entities.get(&entity_id).map(|e| e.footprint)
    }
}

fn earlier_contact(a: ContactHit, b: ContactHit) -> ContactHit {
    if b.time_in_step < a.time_in_step - 1e-6
        || ((a.time_in_step - b.time_in_step).abs() <= 1e-6
            && (b.first, b.second) < (a.first, a.second))
    {
        b
    } else {
        a
    }
}
