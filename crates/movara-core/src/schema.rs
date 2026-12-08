//! Isomorphic command, event, and snapshot schema shared by `movara-core`,
//! `movara-gdext`, `movara-py`, and `movara-server`.

use serde::{Deserialize, Serialize};

use crate::contact::ActiveContact;
use crate::entity::{ContactId, ControlMode, EntityId, EntitySnapshot};
use crate::environment::{EnvironmentState, RoadHazard};
use crate::math::{Pose3, Vec2, Vec3};
use crate::motion::{PedestrianControl, VehicleControl};
use crate::signal::{SignalColor, SignalGroup, SignalSnapshot};

use crate::signal_control::{
    JunctionSignalOverride, JunctionSignalSnapshot, JunctionTiming, SignalControllerConfig,
};

/// Unified command submitted to `Simulation` at a tick boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    RegisterScenarioEvents {
        events: Vec<crate::ScenarioEvent>,
    },
    TriggerScenarioEventNow {
        event_id: String,
    },
    CancelScenarioEvent {
        event_id: String,
    },
    /// Switch ego vehicle between `CoreRuleCruise`, `ExternalPhysics`, and `ExternalControl`.
    SetEgoControlMode {
        entity_id: EntityId,
        mode: ControlMode,
    },
    /// Sync pose and velocities from external Godot Jolt physics (requires `ExternalPhysics` mode).
    SyncExternalPose {
        entity_id: EntityId,
        pose: Pose3,
        linear_velocity: Vec3,
        angular_velocity: Vec3,
    },
    /// Submit direct kinematic control for a vehicle (requires `ExternalControl` mode).
    SetVehicleControl {
        entity_id: EntityId,
        control: VehicleControl,
    },
    /// Submit direct planar control for a pedestrian (requires `ExternalControl` mode).
    SetPedestrianControl {
        entity_id: EntityId,
        control: PedestrianControl,
    },
    /// Trigger an experimental pedestrian jaywalking stimulus across the roadway.
    TriggerPedestrianJaywalk {
        entity_id: EntityId,
        target: Vec2,
        speed: f64,
    },
    /// Override or release a traffic signal group's lamp color.
    SetSignalOverride {
        group: SignalGroup,
        color: Option<SignalColor>,
    },
    SetSignalController {
        config: SignalControllerConfig,
    },
    SetJunctionSignal {
        junction_id: u64,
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

impl Command {
    pub fn is_scenario_event_command(&self) -> bool {
        matches!(
            self,
            Self::RegisterScenarioEvents { .. }
                | Self::TriggerScenarioEventNow { .. }
                | Self::CancelScenarioEvent { .. }
        )
    }
}

/// Immediate outcome of submitting a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandResult {
    pub effective_tick: u64,
    pub state_version: u64,
}

/// Domain events emitted during a logic step or command application.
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
    ContactStarted {
        contact_id: ContactId,
        tick: u64,
        time_in_step: f64,
        first: EntityId,
        second: EntityId,
    },
    ContactEnded {
        contact_id: ContactId,
        tick: u64,
        first: EntityId,
        second: EntityId,
    },
    ControlModeChanged {
        entity_id: EntityId,
        from: ControlMode,
        to: ControlMode,
    },
    PedestrianJaywalkTriggered {
        entity_id: EntityId,
        target: Vec2,
        speed: f64,
    },
    PedestrianJaywalkCompleted {
        entity_id: EntityId,
    },
    SignalChanged {
        group: SignalGroup,
        from: SignalColor,
        to: SignalColor,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSnapshot {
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
    /// Active accident contacts ordered by ascending [`ContactId`].
    pub active_contacts: Vec<ActiveContact>,
    #[serde(default)]
    pub environment: EnvironmentState,
    #[serde(default)]
    pub hazards: Vec<RoadHazard>,
}
