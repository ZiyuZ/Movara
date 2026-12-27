//! Entity identity, footprint, control modes, and read-only snapshot types.

use serde::{Deserialize, Serialize};

use crate::math::{Pose3, Vec2, Vec3};

/// Stable entity identifier (monotonically allocated, never reused within a run).
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EntityId(pub u64);

/// Stable contact process identifier.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContactId(pub u64);

/// Semantic entity category.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ControlMode {
    /// Driven by built-in `movara-core` rules and kinematic models.
    CoreRuleCruise,
    /// The core integrates normalized driver input.
    ExternalControl,
    /// Pose and velocity are synced from external physics (ego vehicle only).
    ExternalPhysics,
}

/// Operational motion status of an entity.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotionStatus {
    Active,
    AccidentStopped { contact_id: ContactId },
}

/// 2D horizontal footprint centered on the entity's ground-projected geometric origin.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PedestrianBehaviorState {
    SidewalkWalk { waypoint_index: usize },
    WaitingAtCrosswalk { crosswalk_id: u32 },
    Crossing { crosswalk_id: u32, target: Vec2 },
    SuddenCross { target: Vec2, speed: f64 },
    SidewalkRide { waypoint_index: usize },
}

/// Physical body assigned to a mixed urban fleet vehicle.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VehicleBody {
    CityBus,
    GarbageTruck,
    DeliveryVan,
    Pickup,
    Taxi,
    Estate,
    Mixer,
    Ambulance,
    Motorcycle,
    ElectricMotorcycle,
}

impl VehicleBody {
    /// Length, width and height in metres.
    pub fn dimensions(self) -> (f64, f64, f64) {
        match self {
            Self::Motorcycle => (2.1, 0.82, 1.57),
            Self::ElectricMotorcycle => (1.93, 0.76, 1.55),
            Self::CityBus => (11.9, 2.55, 3.1),
            Self::GarbageTruck => (9.8, 2.5, 3.55),
            Self::DeliveryVan => (5.95, 2.08, 2.55),
            Self::Pickup => (5.3, 1.98, 1.82),
            Self::Taxi => (4.7, 1.75, 1.72),
            Self::Estate => (4.7, 1.87, 1.5),
            Self::Mixer => (9.5, 2.5, 3.9),
            Self::Ambulance => (7.2, 2.3, 2.95),
        }
    }
}

/// Flat read-only entity snapshot shared by local and remote sessions.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EntitySnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub vehicle_body: Option<VehicleBody>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub rider: Option<crate::RiderSnapshot>,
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
    pub reverse_light: bool,
    /// Present only for pedestrians.
    pub pedestrian_behavior: Option<PedestrianBehaviorState>,
}
