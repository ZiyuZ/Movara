//! Movara simulation kernel (`movara-core`).
//!
//! Pure-Rust, single-world, deterministic traffic & pedestrian simulation core.
//! Zero GUI, physics engine, or language-binding dependencies.

pub mod behavior;
pub mod carla_tm;
pub mod conflict_graph;
pub mod contact;
pub mod entity;
pub mod environment;
pub mod events;
pub use events::{
    EventAction, EventEngine, EventPhase, LaneSide, ScenarioEvent, TargetFilter, TargetResolution,
    TargetRole, TargetSelector, Trigger, TriggerEdge, ZoneShape,
};
pub mod error;
pub mod map;
pub mod math;
pub mod motion;
pub mod opendrive;
mod opendrive_session;
pub mod road_layout;
pub mod road_network;
pub mod schema;
pub mod sight;
pub mod signal;
pub mod signal_control;
pub mod simulation;
pub mod traffic_model;

pub use conflict_graph::{ConflictGraph, ConflictKind, ConflictZone};
pub use contact::{ActiveContact, ContactHit, SweptEntity};
pub use entity::{
    ContactId, ControlMode, Entity, EntityId, EntityKind, EntitySnapshot, Footprint, MotionStatus,
    PedestrianBehaviorState,
};
pub use environment::{
    EnvironmentState, HazardKind, Precipitation, RoadHazard, SurfacePatch, SurfacePatchShape,
};
pub use error::CoreError;
pub use map::{
    CardinalDirection, CrosswalkZone, IntersectionConfig, LaneSegment, Rect2, SidewalkZone,
    StandardIntersection, SurfaceKind, TrafficSignalDef,
};
pub use math::{DeterministicRng, Pose3, Quat, Vec2, Vec3};
pub use motion::{
    PedestrianControl, PedestrianMotionParams, PedestrianMotionState, PedestrianStepOutput,
    PoseSample, VehicleControl, VehicleKinematicsParams, VehicleMotionState, VehicleStepOutput,
};
pub use opendrive::{OpenDriveMap, parse_xodr, parse_xodr_file};
pub use opendrive_session::OpenDriveSession;
pub use road_layout::{
    ContactPoint, CubicPoly, CurveSample3D, JunctionConnection, JunctionLaneLink, JunctionSpec,
    LaneDirection, LaneLayer, LaneLinks, LaneSection, LaneSpec, LinkElementType, PlanGeometry,
    PlanGeometryKind, RoadLayout, RoadLinkTarget, RoadObjectSpec, RoadSpec, SignalSpec,
};
pub use road_network::{
    AgentAction, BrakeConfig, Crosswalk3D, DirectedLane, LaneChange, LaneKey, LongitudinalStep,
    NativeConfig, NativeImpact, NativeObservation, NativeStep, NetworkVehicle, OpenWorldTraffic,
    PedestrianModel, PerceptionConfig, RoadNetwork, SidewalkPosition, SignalMarker3D,
    SignalizedJunction, TrafficFlowConfig, TrafficSign, TrafficStepStats, WalkExit, WalkLeg,
    WalkRoute, are_vertically_separated,
};
pub use schema::{Command, CommandResult, DomainEvent, StepResult, WorldSnapshot};
pub use signal::{SignalColor, SignalController, SignalGroup, SignalSnapshot, SignalTimingConfig};
pub use signal_control::{
    ApproachDirection, JunctionDemand, JunctionPhase, JunctionSignalController,
    JunctionSignalOverride, JunctionSignalSnapshot, JunctionTiming, PhasingScheme, ProgressionAxis,
    SignalControlStrategy, SignalControllerConfig,
};
pub use simulation::{PedestrianSpawnSpec, Simulation, SimulationConfig, VehicleSpawnSpec};
pub use traffic_model::{IdmParameters, TrafficModelPreset};

// Compile-time guarantee: Simulation must be `Send` so outer callers can run multiple
// independent instances concurrently.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<Simulation>();
};
