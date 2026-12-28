use super::{Result, encode};
use movara_core::Session;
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
                req.start_paused.unwrap_or_default(),
            ),
            session,
            initial,
        })
    }

    pub fn frame(&mut self) -> Frame {
        self.info.frame(&self.session)
    }

    fn reset(&mut self, run: Uuid) -> Result<Frame> {
        self.info.restart(run, &self.initial, &mut self.session)?;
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
                if !self.info.faulted {
                    self.session.release_input()?;
                }
                encode(())
            }
            ("POST", ["tick"]) => self.advance(self.info.running().then_some(self.info.dt), None),
            ("POST", ["message"]) => self.message(from_str(body)?),
            _ => Err("Unknown session operation".into()),
        }
    }
    fn advance(&mut self, dt: Option<f64>, request_id: Option<Uuid>) -> Result<String> {
        if let Some(dt) = dt
            && let Err(error) = self.session.step(dt)
        {
            self.info.faulted = true;
            return encode(ServerMessage::Faulted {
                frame: &self.frame(),
                reason: &error.to_string(),
            });
        }
        encode(ServerMessage::Snapshot {
            frame: &self.frame(),
            request_id,
            result: None,
        })
    }

    fn message(
        &mut self,
        Request {
            message,
            request_id,
        }: Request,
    ) -> Result<String> {
        self.info.check_message(&message)?;
        let result = match message {
            ClientMessage::GetSnapshot => None,
            ClientMessage::Reset { run_id } => {
                return encode(ServerMessage::Reset {
                    frame: &self.reset(run_id)?,
                    request_id,
                });
            }
            ClientMessage::Step { dt, .. } => {
                let dt = dt.unwrap_or(self.info.dt);
                movara_core::math::validate_dt(dt)?;
                return self.advance(Some(dt), request_id);
            }
            ClientMessage::SetPaused { paused, .. } => {
                self.info.paused = paused;
                None
            }
            ClientMessage::SetViewLoading { loading, .. } => {
                self.info.waiting_for_view = loading;
                None
            }
            ClientMessage::SubmitCommand { command, .. } => {
                Some(self.session.submit_command(command)?)
            }
        };
        encode(ServerMessage::Snapshot {
            frame: &self.frame(),
            request_id,
            result,
        })
    }
}
