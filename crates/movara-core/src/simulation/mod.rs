//! Mutable traffic world, participant models and runtime decisions.
mod actors;
mod braking;
mod compiled;
mod cyclists;
pub mod demand;
mod impacts;
mod indications;
mod lane_change;
mod lateral;
pub mod models;
mod native;
mod pedestrians;
pub mod population;
mod riding;
mod routing;
mod scenario;
mod signs;
mod spatial;
mod traffic;
mod visibility;
mod waiting;
mod world;

pub use actors::{
    AgentAction, LaneChange, LongitudinalStep, Pedestrian, StopReason, TrafficStepStats, Vehicle,
    WalkingPolicy, WorldConfig,
};
use actors::{lane_velocity, walking_velocity};
pub use compiled::CompiledMap;
pub use world::{EgoControl, TurnSignal, World};

pub use braking::BrakeConfig;
pub use impacts::ContactImpact;
pub use indications::SignalIndications;
pub use native::{NativeDriverConfig, NativeDriverObservation, NativeDriverStep};
pub use navigation::{SidewalkPosition, WalkExit, WalkLeg, WalkRoute};
pub use riding::{CycleKind, CyclingPolicy, RiderSnapshot, RidingAction};
pub use routing::{MotorRoute, MotorTrip, RoutePolicy, TripEvent};
pub use visibility::PerceptionConfig;
pub use waiting::{WaitCause, WaitStep, WaitTrace};
pub use walking::{PedestrianModel, PedestrianPace};

use crate::ConflictGraph;
use crate::contact::ActiveContact;
use crate::entity::{
    ControlMode, EntityId, EntityKind, EntitySnapshot, Footprint, MotionStatus,
    PedestrianBehaviorState,
};
use crate::environment::{EnvironmentState, HazardKind, RoadHazard, SurfacePatch};
use crate::error::{CoreError, ensure_finite};
use crate::math::{DeterministicRng, Pose3, Vec3};
use crate::network::walk::WalkingPath;
use crate::network::*;
use crate::road_layout::map_error;
use crate::signal::{
    JunctionSignalController, JunctionSignalOverride, JunctionSignalSnapshot, JunctionTiming,
    SignalControllerConfig,
};
use crate::signal::{SignalGroup, SignalSnapshot};
use crate::simulation::models::{DriverProfile, TrafficModelParams, TrafficModelPreset};
use geometry::{curve_speed_limits, positive_parameter};
use models::carla_driver;
use pedestrians::{PedestrianCrossing, connect_crosswalk, spawn_pedestrians};
use pedestrians::{navigation, walk_area, walking};
use population::Population;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use traffic::{FOLLOW_MARGIN_M, spawn_is_clear, spawn_vehicle, validate_heterogeneity};
const CROSS_LANE_RANGE_M: f64 = 12.5;
use world::ego_transition_error;
