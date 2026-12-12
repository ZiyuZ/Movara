//! Entity identity, footprint, control modes, and read-only snapshot types.

use serde::{Deserialize, Serialize};

use crate::math::{DeterministicRng, Pose3, Vec2, Vec3};
use crate::motion::{
    PedestrianMotionParams, PedestrianMotionState, VehicleKinematicsParams, VehicleMotionState,
};

/// Stable entity identifier (monotonically allocated, never reused within a run).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EntityId(pub u64);

/// Stable contact process identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContactId(pub u64);

/// Semantic entity category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EntityKind {
    EgoVehicle,
    BackgroundVehicle,
    Pedestrian,
    Cyclist,
}

pub(crate) const CYCLIST_LENGTH: f64 = 1.85;
pub(crate) const CYCLIST_WIDTH: f64 = 0.72;
pub(crate) const CYCLIST_HEIGHT: f64 = 1.55;
pub(crate) const CYCLIST_MAX_SPEED: f64 = 7.5;

/// Control ownership mode of an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ControlMode {
    /// Driven by built-in `movara-core` rules and kinematic models.
    CoreRuleCruise,
    /// Pose and velocity are synced from external Godot Jolt physics (ego vehicle only).
    ExternalPhysics,
    /// Controlled via explicit per-step external control commands (e.g., Python/RL).
    ExternalControl,
}

/// Operational motion status of an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotionStatus {
    Active,
    AccidentStopped { contact_id: ContactId },
}

/// 2D horizontal footprint centered on the entity's ground-projected geometric origin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Footprint {
    /// Oriented bounding box (`length` along local +X, `width` along local +Y).
    Rectangle { length: f64, width: f64 },
    /// Circular footprint (used for pedestrians).
    Circle { radius: f64 },
}

impl Footprint {
    /// Conservative bounding radius for broad-phase checks.
    pub fn bounding_radius(&self) -> f64 {
        match *self {
            Self::Rectangle { length, width } => 0.5 * (length * length + width * width).sqrt(),
            Self::Circle { radius } => radius,
        }
    }
}

/// Pedestrian high-level behavior state managed inside `movara-core`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PedestrianBehaviorState {
    SidewalkWalk { waypoint_index: usize },
    WaitingAtCrosswalk { crosswalk_id: u32 },
    Crossing { crosswalk_id: u32, target: Vec2 },
    Jaywalking { target: Vec2, speed: f64 },
    SuddenCross { target: Vec2, speed: f64 },
    SidewalkRide { waypoint_index: usize },
}

/// Kind-specific kinematic configuration and runtime state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EntityMotionModel {
    Vehicle {
        params: VehicleKinematicsParams,
        state: VehicleMotionState,
        /// Assigned straight lane ID for built-in rule cruise.
        lane_id: Option<u32>,
        /// Optional closed loop of waypoints (center cross + outer ring) for continuous rule cruise.
        route_waypoints: Vec<Vec2>,
        #[serde(default)]
        ring_stop_wait: f64,
    },
    Pedestrian {
        params: PedestrianMotionParams,
        state: PedestrianMotionState,
        behavior: PedestrianBehaviorState,
        /// Closed loop of sidewalk corner/arm waypoints for routine walking.
        patrol_waypoints: Vec<Vec2>,
    },
}

/// Full internal entity state owned by `Simulation`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub id: EntityId,
    pub kind: EntityKind,
    pub control_mode: ControlMode,
    pub motion_status: MotionStatus,
    pub footprint: Footprint,
    pub height: f64,
    pub pose: Pose3,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub acceleration: Vec3,
    pub model: EntityMotionModel,
    pub rng: DeterministicRng,
}

/// Flat read-only entity snapshot shared across `movara-core`, `movara-gdext`, `movara-py`, and `movara-server`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EntitySnapshot {
    pub id: EntityId,
    pub kind: EntityKind,
    pub control_mode: ControlMode,
    pub motion_status: MotionStatus,
    pub footprint: Footprint,
    pub height: f64,
    pub pose: Pose3,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub acceleration: Vec3,
    /// Actual longitudinal speed for vehicles or planar speed for pedestrians (m/s).
    pub speed: f64,
    /// Actual steering angle for vehicles (rad); `0.0` for pedestrians.
    pub steering_angle: f64,
    /// Vehicle exterior light signals (always `false` for pedestrians).
    #[serde(default)]
    pub brake_light: bool,
    #[serde(default)]
    pub left_blinker: bool,
    #[serde(default)]
    pub right_blinker: bool,
    /// Present only for pedestrians.
    pub pedestrian_behavior: Option<PedestrianBehaviorState>,
}

impl Entity {
    /// Build a flat read-only snapshot of this entity.
    pub fn to_snapshot(&self) -> EntitySnapshot {
        let (speed, steering_angle, pedestrian_behavior) = match &self.model {
            EntityMotionModel::Vehicle { state, .. } => {
                (state.longitudinal_speed, state.steering_angle, None)
            }
            EntityMotionModel::Pedestrian {
                state, behavior, ..
            } => (state.velocity.length(), 0.0, Some(*behavior)),
        };

        let is_vehicle = matches!(&self.model, EntityMotionModel::Vehicle { .. });
        let (sin, cos) = self.pose.yaw.sin_cos();
        let longitudinal_acceleration = self.acceleration.x * cos + self.acceleration.y * sin;
        EntitySnapshot {
            id: self.id,
            kind: self.kind,
            control_mode: self.control_mode,
            motion_status: self.motion_status,
            footprint: self.footprint,
            height: self.height,
            pose: self.pose,
            linear_velocity: self.linear_velocity,
            angular_velocity: self.angular_velocity,
            acceleration: self.acceleration,
            speed,
            steering_angle,
            brake_light: is_vehicle
                && (speed.abs() < 0.2 || longitudinal_acceleration * speed.signum() < -0.4),
            left_blinker: is_vehicle && steering_angle > 0.18,
            right_blinker: is_vehicle && steering_angle < -0.18,
            pedestrian_behavior,
        }
    }
}
