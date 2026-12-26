use super::{Result, encode};
use movara_core::{Command, ControlMode, EgoControl, Session};
use movara_runtime::{
    project::Project,
    protocol::{
        ClientMessage, Frame, Mode, Request, ResetRequest, ServerMessage, SessionInfo,
        SessionRequest,
    },
    scenario::InitialState,
};
use serde_json::from_str;
use uuid::Uuid;

pub struct Live {
    pub info: SessionInfo,
    session: Session,
    initial: InitialState,
}

impl Live {
    pub fn new(p: &Project, req: SessionRequest) -> Result<Self> {
        let dt = req.dt.unwrap_or(0.05);
        movara_core::math::validate_dt(dt)?;
        let mode = req.mode.unwrap_or(Mode::Realtime);
        let initial = req.initial(p, None)?;
        let session = initial.start(p.map()?.clone())?;
        Ok(Self {
            info: SessionInfo::new(
                Uuid::new_v4(),
                req.project_id,
                p.info.revision,
                mode,
                dt,
                &session,
            ),
            session,
            initial,
        })
    }

    pub fn frame(&mut self) -> Frame {
        self.info.frame(&self.session)
    }

    fn reset(&mut self, run: Uuid) -> Result<Frame> {
        if run != self.info.run_id {
            return Err("Stale run_id".into());
        }
        self.info.restart(&self.initial, &mut self.session)?;
        Ok(self.frame())
    }

    pub fn request(&mut self, method: &str, tail: &[&str], body: &str) -> Result<String> {
        let world = self.session.traffic();
        match (method, tail) {
            ("GET", []) => encode(self.frame()),
            ("GET", ["network-view"]) => encode(&world.compiled_map().network().view),
            ("GET", ["events"]) => encode(world.event_definitions().collect::<Vec<_>>()),
            ("GET", ["wait-trace", id]) => encode(world.wait_trace(id.parse()?)?),
            ("POST", ["reset"]) => encode(self.reset(from_str::<ResetRequest>(body)?.run_id)?),
            ("POST", ["detach"]) => {
                self.info.waiting_for_view = false;
                if let Some(entity_id) = self.info.ego_entity_id
                    && world.entity_snapshots().iter().any(|e| {
                        e.id == entity_id && e.control_mode == ControlMode::ExternalControl
                    })
                {
                    self.session.submit_command(Command::SetEgoControl {
                        entity_id,
                        control: EgoControl::default(),
                    })?;
                }
                encode(())
            }
            ("POST", ["tick"]) => {
                if self.info.running()
                    && let Err(error) = self.session.step(self.info.dt)
                {
                    self.info.faulted = true;
                    return encode(ServerMessage::Faulted {
                        frame: &self.frame(),
                        reason: &error.to_string(),
                    });
                }
                encode(ServerMessage::Snapshot {
                    frame: &self.frame(),
                    result: None,
                    request_id: None,
                })
            }
            ("POST", ["message"]) => self.message(from_str(body)?),
            _ => Err("Unknown session operation".into()),
        }
    }
    fn message(
        &mut self,
        Request {
            message,
            request_id,
        }: Request,
    ) -> Result<String> {
        let result = match message {
            ClientMessage::GetSnapshot => None,
            ClientMessage::Reset { run_id } => {
                return encode(ServerMessage::Reset {
                    frame: &self.reset(run_id)?,
                    request_id,
                });
            }
            _ if self.info.faulted => return Err("Session faulted. Reset required".into()),
            ClientMessage::Step { run_id, dt }
                if run_id == self.info.run_id && self.info.mode == Mode::Lockstep =>
            {
                self.session.step(dt.unwrap_or(self.info.dt))?;
                None
            }
            ClientMessage::SetPaused { run_id, paused }
                if run_id == self.info.run_id && self.info.mode == Mode::Realtime =>
            {
                self.info.paused = paused;
                None
            }
            ClientMessage::SetViewLoading { run_id, loading }
                if run_id == self.info.run_id && self.info.mode == Mode::Realtime =>
            {
                self.info.waiting_for_view = loading;
                None
            }
            ClientMessage::SubmitCommand { run_id, command } if run_id == self.info.run_id => {
                Some(self.session.submit_command(command)?)
            }
            _ => return Err("Stale run_id or incompatible clock mode".into()),
        };
        encode(ServerMessage::Snapshot {
            frame: &self.frame(),
            request_id,
            result,
        })
    }
}
