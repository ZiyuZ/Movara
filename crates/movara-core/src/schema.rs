//! Road network session commands, events and snapshots.

use serde::{Deserialize, Serialize};

use crate::contact::ActiveContact;
use crate::entity::{ControlMode, EntityId, EntitySnapshot};
use crate::environment::{EnvironmentState, RoadHazard};
use crate::math::{Pose3, Vec3};
use crate::signal::{SignalColor, SignalGroup, SignalSnapshot};

use crate::signal::{
    JunctionSignalOverride, JunctionSignalSnapshot, JunctionTiming, SignalControllerConfig,
};

/// Session command evaluated at a tick boundary.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    SetSignCalendar {
        calendar: crate::network::SignCalendar,
    },
    SetWalkingPolicy {
        policy: crate::WalkingPolicy,
    },
    SetEnvironment {
        environment: EnvironmentState,
    },
    SetTrafficModel {
        preset: crate::TrafficModelPreset,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        params: Option<crate::simulation::models::TrafficModelParams>,
    },
    SetTrafficHeterogeneity {
        value: f64,
    },
    SetNativeDriverConfig {
        config: crate::NativeDriverConfig,
    },
    SetPedestrianModel {
        model: crate::PedestrianModel,
    },
    TriggerSuddenCross,
    TriggerPedestrianCross {
        pedestrian_id: u64,
    },
    SpawnSizedHazard {
        kind: crate::HazardKind,
        position: Vec3,
        yaw: f64,
        dimensions: [f64; 3],
    },
    SpawnHazard {
        kind: crate::HazardKind,
        position: Vec3,
        yaw: f64,
    },
    SpawnHazardAheadOfEgo {
        kind: crate::HazardKind,
        distance_m: f64,
    },
    ClearHazards,
    RegisterScenarioEvents {
        events: Vec<crate::ScenarioEvent>,
    },
    TriggerScenarioEventNow {
        event_id: String,
    },
    CancelScenarioEvent {
        event_id: String,
    },
    /// Select a participant. External physics is restricted to motor vehicles.
    SetEgoControlMode {
        entity_id: EntityId,
        mode: ControlMode,
    },
    SetEgoControl {
        entity_id: EntityId,
        control: crate::EgoControl,
    },
    /// Operate a passenger door while stopped under ExternalControl.
    SetEgoDoor {
        entity_id: EntityId,
        door: crate::VehicleDoor,
        open: bool,
    },
    /// Sync pose and velocities from external physics (requires `ExternalPhysics` mode).
    SyncExternalPose {
        entity_id: EntityId,
        pose: Pose3,
        linear_velocity: Vec3,
    },
    /// Override or release a traffic signal group's lamp color.
    SetSignalOverride {
        group: SignalGroup,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        color: Option<SignalColor>,
    },
    SetSignalController {
        #[cfg_attr(
            feature = "ts-export",
            ts(type = "Partial<import('./SignalControllerConfig').SignalControllerConfig>")
        )]
        config: SignalControllerConfig,
    },
    SetJunctionSignal {
        junction_id: u64,
        #[cfg_attr(
            feature = "ts-export",
            ts(type = "Partial<import('./JunctionTiming').JunctionTiming>")
        )]
        timing: JunctionTiming,
        override_mode: JunctionSignalOverride,
    },
    AdvanceJunctionSignalPhase {
        junction_id: u64,
    },
    /// Explicitly clear an accident contact involving `entity_id`, restoring active motion
    /// for all entities locked by that contact process.
    ClearContact {
        entity_id: EntityId,
    },
}

/// Data returned by commands with a domain-specific result.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandOutcome {
    Applied,
    HazardSpawned { id: u64 },
    SuddenCross { triggered: bool },
}

/// Immediate outcome of submitting a command.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandResult {
    pub outcome: CommandOutcome,
    pub effective_tick: u64,
    pub state_version: u64,
}

/// Domain events emitted during a logic step or command application.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DomainEvent {
    ScenarioEventTriggered {
        event_id: String,
        target_id: Option<EntityId>,
        spawned_ephemeral: bool,
    },
    ScenarioEventSkipped {
        event_id: String,
        reason: String,
    },
    ScenarioEventCompleted {
        event_id: String,
    },
}

/// Outcome of advancing one fixed logic step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepResult {
    pub from_tick: u64,
    pub to_tick: u64,
    pub dt: f64,
    pub sim_time: f64,
    pub state_version: u64,
    pub events: Vec<DomainEvent>,
}

/// Committed read-only snapshot of the entire simulation world.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSnapshot {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub event_statuses: Vec<crate::events::EventStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<DomainEvent>,
    pub tick: u64,
    pub sim_time: f64,
    pub state_version: u64,
    pub signals: SignalSnapshot,
    #[serde(default)]
    pub junction_signals: Vec<JunctionSignalSnapshot>,
    #[serde(default)]
    pub signal_controller: SignalControllerConfig,
    /// Entities ordered by ascending [`EntityId`].
    pub entities: Vec<EntitySnapshot>,
    /// Active accident contacts ordered by ascending [`crate::ContactId`].
    pub active_contacts: Vec<ActiveContact>,
    /// A blocking solid at the controlled participant, cleared on separation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub static_contact: Option<crate::StaticContact>,
    /// Contact onsets during the last completed step, including resolved contacts.
    pub impacts: Vec<crate::ContactImpact>,
    #[serde(default)]
    pub walking_policy: crate::WalkingPolicy,
    #[serde(default)]
    pub environment: EnvironmentState,
    #[serde(default)]
    pub hazards: Vec<RoadHazard>,
}
