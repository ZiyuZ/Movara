//! Movara simulation kernel (`movara-core`).
//!
//! Deterministic Rust traffic and pedestrian simulation with shared maps.
//! Zero GUI, physics engine, or language-binding dependencies.
pub mod contact;
pub mod entity;
pub mod environment;
pub mod error;
pub mod events;
pub mod fleet;
pub mod math;
pub mod network;
pub mod opendrive;
pub mod road_layout;
pub mod scenery;
pub mod schema;
pub mod session;
pub mod sight;
pub mod signal;
pub mod simulation;

pub use contact::ActiveContact;
pub use entity::{
    ContactId, ControlMode, EntityId, EntityKind, EntitySnapshot, Footprint, MotionStatus,
    PedestrianBehaviorState, VehicleBody,
};
pub use environment::{
    EnvironmentState, HazardKind, Precipitation, RoadHazard, RoadHazardSpec, SurfacePatch,
    SurfacePatchShape,
};
pub use error::CoreError;
pub use events::{
    EventAction, EventEngine, EventPhase, LaneSide, ScenarioEvent, TargetFilter, TargetResolution,
    TargetRole, TargetSelector, Trigger, TriggerEdge, ZoneShape,
};
pub use fleet::{DoorState, FleetEntry, Headsign, VehicleDoor, VehicleModel};
pub use math::{DeterministicRng, Pose3, Vec2, Vec3};
pub use network::conflict_graph::{ConflictGraph, ConflictKind, ConflictZone};
pub use network::{
    Crosswalk3D, DirectedLane, GuardrailKind, GuardrailRun, LaneKey, NetworkView, RoadNetwork,
    SignalMarker3D, SignalMast, SignalizedJunction, StreetPosts, TrafficSign,
    are_vertically_separated,
};
pub use opendrive::{XodrDocument, parse_xodr, parse_xodr_file};
pub use road_layout::{
    ContactPoint, CubicPoly, CurveSample3D, JunctionConnection, JunctionLaneLink, JunctionSpec,
    LaneDirection, LaneLayer, LaneLinks, LaneSection, LaneSpec, LinkElementType, PlanGeometry,
    PlanGeometryKind, RoadLayout, RoadLinkTarget, RoadObjectSpec, RoadSpec, SignalSpec,
};
pub use scenery::{StaticContact, StaticKind, StaticObject};
pub use schema::{Command, CommandOutcome, CommandResult, DomainEvent, StepResult, WorldSnapshot};
pub use session::Session;
pub use signal::{
    ApproachDirection, JunctionDemand, JunctionPhase, JunctionSignalController,
    JunctionSignalOverride, JunctionSignalSnapshot, JunctionTiming, PhaseOrder, PhasingScheme,
    ProgressionAxis, SignalControlStrategy, SignalControllerConfig, SignalStage,
};
pub use signal::{SignalColor, SignalGroup, SignalSnapshot};
pub use simulation::models::{CarlaTmSettings, TrafficModelPreset};
pub use simulation::{
    AgentAction, BrakeConfig, CompiledMap, ContactImpact, CycleKind, CyclingPolicy, EgoControl,
    LaneChange, LongitudinalStep, NativeDriverConfig, NativeDriverObservation, NativeDriverStep,
    Pedestrian, PedestrianModel, PerceptionConfig, RiderSnapshot, RidingAction, SidewalkPosition,
    TrafficStepStats, TurnSignal, Vehicle, WalkExit, WalkLeg, WalkRoute, WalkingPolicy, World,
    WorldConfig,
};

const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<World>();
    assert_send::<Session>();
};
