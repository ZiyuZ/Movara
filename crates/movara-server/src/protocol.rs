//! JSON protocol. Every published frame includes the run and its complete snapshot.
use movara_core::{Command, CommandResult, EntityId, WorldSnapshot};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 3;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientRole {
    Controller,
    Observer,
    CriticalDriver,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Lockstep,
    Realtime,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize, Serialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum ClientMessage {
    GetSnapshot,
    Step {
        run_id: Uuid,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        dt: Option<f64>,
    },
    SetPaused {
        run_id: Uuid,
        paused: bool,
    },
    Reset {
        run_id: Uuid,
    },
    SubmitCommand {
        run_id: Uuid,
        command: Command,
    },
}

/// Only the sender sees this correlation ID. Writes always name their run.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize, Serialize)]
pub struct Request {
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub request_id: Option<Uuid>,
    #[serde(flatten)]
    pub message: ClientMessage,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct SessionInfo {
    pub session_id: Uuid,
    pub project_id: Uuid,
    pub revision: u64,
    pub run_id: Uuid,
    pub mode: Mode,
    pub dt: f64,
    pub paused: bool,
    pub faulted: bool,
    pub ego_entity_id: Option<EntityId>,
    pub tick: u64,
    pub sim_time: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct Frame {
    #[serde(flatten)]
    pub info: SessionInfo,
    pub snapshot: WorldSnapshot,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
#[serde(tag = "type")]
pub enum ServerMessage<'a> {
    Snapshot {
        #[cfg_attr(feature = "ts-export", ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        request_id: Option<Uuid>,
        #[serde(flatten)]
        frame: &'a Frame,
        #[cfg_attr(feature = "ts-export", ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<CommandResult>,
    },
    Reset {
        #[cfg_attr(feature = "ts-export", ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        request_id: Option<Uuid>,
        #[serde(flatten)]
        frame: &'a Frame,
    },
    Faulted {
        #[serde(flatten)]
        frame: &'a Frame,
        reason: &'a str,
    },
    Error {
        #[cfg_attr(feature = "ts-export", ts(optional))]
        #[serde(skip_serializing_if = "Option::is_none")]
        request_id: Option<Uuid>,
        message: &'a str,
    },
}
