//! JSON protocol. Every published frame includes the run and its complete snapshot.
use crate::{
    Error,
    project::Project,
    scenario::{InitialState, ScenarioConfig},
};
use movara_core::{Command, CommandResult, EntityId, WorldSnapshot};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 3;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(serde::Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub protocol_version: u32,
    pub projects: usize,
    pub sessions: usize,
    pub viewports: usize,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResetRequest {
    pub run_id: Uuid,
}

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
    SetViewLoading {
        run_id: Uuid,
        loading: bool,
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
    /// Temporary realtime hold, independent of the operator's pause switch.
    pub waiting_for_view: bool,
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

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRequest {
    pub project_id: Uuid,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub plan_index: Option<usize>,
    /// Keep a realtime session at tick zero until the operator is ready.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub start_paused: Option<bool>,
    /// Hold a realtime clock while no client is connected. This is independent
    /// of operator pause. Omit for unattended simulations and API sessions.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub wait_for_client: Option<bool>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub scenario: Option<ScenarioConfig>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub mode: Option<Mode>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub dt: Option<f64>,
}

impl SessionRequest {
    pub fn initial(
        &self,
        project: &Project,
        default: Option<&Arc<ScenarioConfig>>,
    ) -> Result<InitialState, Error> {
        let scenario = if let Some(custom) = &self.scenario {
            custom.validate().map_err(Error::invalid)?;
            InitialState::Scenario(Arc::new(custom.clone()))
        } else if let (None, Some(default)) = (self.plan_index, default) {
            InitialState::Scenario(default.clone())
        } else {
            let plans = project.traffic().traffic_plans();
            let plan = plans
                .plans
                .get(self.plan_index.unwrap_or(plans.active))
                .ok_or_else(|| Error::invalid("Unknown traffic plan"))?;
            InitialState::Plan(Box::new(plan.clone()))
        };

        Ok(scenario)
    }
}

impl SessionInfo {
    pub fn new(
        session_id: Uuid,
        project_id: Uuid,
        revision: u64,
        mode: Mode,
        dt: f64,
        session: &movara_core::Session,
        start_paused: bool,
    ) -> Self {
        Self {
            session_id,
            project_id,
            revision,
            run_id: Uuid::new_v4(),
            dt,
            mode,
            paused: start_paused || mode == Mode::Lockstep,
            waiting_for_view: false,
            faulted: false,
            ego_entity_id: session.ego_entity_id(),
            tick: 0,
            sim_time: 0.,
        }
    }

    pub fn running(&self) -> bool {
        !self.paused && !self.waiting_for_view && !self.faulted
    }

    fn check_run(&self, expected: Uuid) -> Result<(), String> {
        if self.run_id != expected {
            return Err("Stale run_id".into());
        }
        Ok(())
    }

    /// The host enforces client permissions. Both transports share the same clock rules.
    pub fn check_message(&self, message: &ClientMessage) -> Result<(), String> {
        use ClientMessage::*;
        let run = match message {
            GetSnapshot | Reset { .. } => return Ok(()), // restart checks its own run
            Step { run_id, .. }
            | SetPaused { run_id, .. }
            | SetViewLoading { run_id, .. }
            | SubmitCommand { run_id, .. } => *run_id,
        };
        self.check_run(run)?;
        if self.faulted {
            return Err("Session faulted. Reset required".into());
        }
        match message {
            Step { .. } if self.mode != Mode::Lockstep => Err("Step requires lockstep mode".into()),
            SetPaused { .. } if self.mode != Mode::Realtime => {
                Err("SetPaused requires realtime mode".into())
            }
            SetViewLoading { .. } if self.mode != Mode::Realtime => {
                Err("SetViewLoading requires realtime mode".into())
            }
            _ => Ok(()),
        }
    }

    pub fn restart(
        &mut self,
        run_id: Uuid,
        initial: &InitialState,
        session: &mut movara_core::Session,
    ) -> Result<(), String> {
        self.check_run(run_id)?;
        *session = initial
            .start(session.traffic().compiled_map().clone())
            .map_err(|e| e.to_string())?;
        self.run_id = Uuid::new_v4();
        self.paused = self.mode == Mode::Lockstep;
        self.faulted = false;
        self.waiting_for_view = false;
        Ok(())
    }

    pub fn frame(&mut self, session: &movara_core::Session) -> Frame {
        let snapshot = session.snapshot();
        self.tick = snapshot.tick;
        self.sim_time = snapshot.sim_time;
        self.ego_entity_id = session.ego_entity_id();
        Frame {
            info: self.clone(),
            snapshot,
        }
    }
}
