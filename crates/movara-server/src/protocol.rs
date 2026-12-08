//! Wire protocol shared between `movara-server`, Python `RemoteSession`, and Godot 4 clients.
//!
//! Framing: 4-byte big-endian unsigned payload length (`<= MAX_FRAME_BYTES`) followed by
//! UTF-8 JSON encoding of [`ClientMessage`] or [`ServerMessage`].

use std::io::{self, Read, Write};

use movara_core::traffic_model::TrafficModelParams;
use movara_core::{
    Command, CommandResult, EntityId, EnvironmentState, HazardKind, JunctionSignalOverride,
    JunctionTiming, RoadNetwork, SignalControllerConfig, StandardIntersection, StepResult,
    TrafficModelPreset, Vec3, WorldSnapshot,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Role declared by a client during handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientRole {
    /// Interactive controller (e.g., Python experiment script or 2D console).
    Controller,
    /// Read-only observer.
    Observer,
    /// Critical driving terminal; unexpected disconnect halts the server immediately.
    CriticalDriver,
}

/// Request message sent from client to `movara-server`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    #[serde(rename = "register_scenario_events", alias = "RegisterScenarioEvents")]
    RegisterScenarioEvents {
        events: Vec<movara_core::ScenarioEvent>,
    },
    #[serde(
        rename = "trigger_scenario_event_now",
        alias = "TriggerScenarioEventNow"
    )]
    TriggerScenarioEventNow {
        event_id: String,
    },
    #[serde(rename = "cancel_scenario_event", alias = "CancelScenarioEvent")]
    CancelScenarioEvent {
        event_id: String,
    },
    Hello {
        client_name: String,
        role: ClientRole,
    },
    GetMap,
    GetSnapshot,
    TriggerSuddenCross,
    #[serde(alias = "SetTrafficParams")]
    SetTrafficModel {
        preset: TrafficModelPreset,
        params: Option<TrafficModelParams>,
    },
    SubmitCommand {
        command: Command,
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
    SetEnvironment {
        environment: EnvironmentState,
    },
    SpawnHazard {
        kind: HazardKind,
        position: Vec3,
        yaw: f64,
    },
    SpawnHazardAheadOfEgo {
        kind: HazardKind,
        distance_m: f64,
    },
    ClearHazards,
    Step {
        dt: Option<f64>,
    },
    SetPaused {
        paused: bool,
    },
    Reset,
}

impl ClientMessage {
    pub(crate) fn into_command_request(self) -> Self {
        let command = match self {
            Self::RegisterScenarioEvents { events } => Command::RegisterScenarioEvents { events },
            Self::TriggerScenarioEventNow { event_id } => {
                Command::TriggerScenarioEventNow { event_id }
            }
            Self::CancelScenarioEvent { event_id } => Command::CancelScenarioEvent { event_id },
            request => return request,
        };
        Self::SubmitCommand { command }
    }
}

/// Response message sent from `movara-server` to client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Welcome {
        protocol_version: u32,
        ego_entity_id: Option<EntityId>,
        paused: bool,
        faulted: Option<String>,
    },
    Map {
        map: StandardIntersection,
    },
    OpenDriveMap {
        network: RoadNetwork,
    },
    Snapshot {
        snapshot: WorldSnapshot,
    },
    CommandAck {
        result: CommandResult,
    },
    HazardSpawned {
        id: u64,
    },
    SuddenCrossTriggered {
        triggered: bool,
    },
    StepAck {
        result: StepResult,
    },
    Error {
        code: String,
        message: String,
        halted: bool,
    },
}

/// Write a single length-prefixed JSON frame.
pub fn write_frame<W: Write, T: Serialize>(writer: &mut W, message: &T) -> io::Result<()> {
    let payload = serde_json::to_vec(message)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "frame length {} exceeds {MAX_FRAME_BYTES} bytes",
                payload.len()
            ),
        ));
    }
    writer.write_all(&(payload.len() as u32).to_be_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()
}

/// Read a single length-prefixed JSON frame.
///
/// Rejects zero-length or oversized frames and invalid JSON with an explicit `io::Error`.
pub fn read_frame<R: Read, T: DeserializeOwned>(reader: &mut R) -> io::Result<T> {
    let mut header = [0; 4];
    // EOF before a frame is a disconnect. EOF inside a frame is malformed data.
    reader.read_exact(&mut header[..1])?;
    reader
        .read_exact(&mut header[1..])
        .map_err(truncated_frame)?;
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid frame length {length} bytes"),
        ));
    }
    let mut payload = vec![0; length];
    reader.read_exact(&mut payload).map_err(truncated_frame)?;
    serde_json::from_slice(&payload).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

fn truncated_frame(err: io::Error) -> io::Error {
    if matches!(
        err.kind(),
        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
    ) {
        io::Error::new(io::ErrorKind::InvalidData, "truncated frame")
    } else {
        err
    }
}
