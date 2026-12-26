//! A single task owns the simulation clock, the world and publication order.
use crate::{protocol::*, scenario::InitialState, ws::Output};
use axum::extract::ws::Utf8Bytes;
use movara_core::{Command, CompiledMap, ControlMode, EgoControl, Session};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{self, Instant, MissedTickBehavior},
};
use uuid::Uuid;

pub(crate) type Snapshot = Arc<Frame>;

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct SessionSpec {
    pub session_id: Uuid,
    pub project_id: Uuid,
    pub revision: u64,
    pub mode: Mode,
    pub dt: f64,
    pub initial: InitialState,
}

#[derive(Clone)]
pub(crate) struct Handle {
    pub spec: Arc<SessionSpec>,
    pub view: axum::body::Bytes,
    pub tx: mpsc::Sender<Action>,
    pub latest: watch::Receiver<Snapshot>,
    pub departures: mpsc::UnboundedSender<Uuid>,
}

pub(crate) enum Action {
    Tick,
    Leave(Uuid),
    EventDefinitions(oneshot::Sender<Vec<movara_core::ScenarioEvent>>),
    WaitTrace {
        entity: u64,
        reply: oneshot::Sender<Result<movara_core::simulation::WaitTrace, movara_core::CoreError>>,
    },
    Join {
        id: Uuid,
        role: ClientRole,
        output: Output,
    },
    Input {
        id: Uuid,
        message: Result<Request, String>,
    },
    Reset {
        run_id: Uuid,
        reply: oneshot::Sender<Result<Snapshot, String>>,
    },
    Close(oneshot::Sender<()>),
}

#[derive(Clone, Copy)]
struct ReplyTo {
    client: Uuid,
    request_id: Option<Uuid>,
}

struct Client {
    loading: bool,
    role: ClientRole,
    output: Output,
}

struct Runtime {
    workspace: crate::workspace::Workspace,
    info: SessionInfo,
    spec: Arc<SessionSpec>,
    session: Session,
    clients: HashMap<Uuid, Client>,
    input_owner: Option<Uuid>,
    latest: watch::Sender<Snapshot>,
}

pub(crate) fn period(dt: f64) -> Result<Duration, String> {
    movara_core::math::validate_dt(dt).map_err(|e| e.to_string())?;
    let duration = Duration::from_secs_f64(dt);
    if duration.is_zero() {
        return Err("dt rounds to zero on the host clock".into());
    }
    Ok(duration)
}

impl Handle {
    pub fn start(
        spec: Arc<SessionSpec>,
        view: axum::body::Bytes,
        map: Arc<CompiledMap>,
        workspace: crate::workspace::Workspace,
    ) -> Result<(Self, Snapshot), String> {
        let SessionSpec {
            session_id,
            project_id,
            revision,
            mode,
            dt,
            ..
        } = *spec;
        let interval = period(dt)?;
        let session = spec.initial.start(map).map_err(|e| e.to_string())?;
        let info = SessionInfo::new(session_id, project_id, revision, mode, dt, &session);
        let first = Arc::new(Frame {
            info: info.clone(),
            snapshot: session.snapshot(),
        });
        let (latest, rx) = watch::channel(first.clone());
        let (tx, input) = mpsc::channel(64);
        let (departures, left) = mpsc::unbounded_channel();
        let runtime = Runtime {
            workspace,
            info,
            spec: spec.clone(),
            session,
            clients: HashMap::new(),
            input_owner: None,
            latest,
        };
        tokio::spawn(runtime.run(input, left, interval));
        Ok((
            Self {
                spec,
                view,
                tx,
                latest: rx,
                departures,
            },
            first,
        ))
    }

    pub fn frame(&self) -> Snapshot {
        self.latest.borrow().clone()
    }
}

impl Runtime {
    async fn run(
        mut self,
        mut input: mpsc::Receiver<Action>,
        mut left: mpsc::UnboundedReceiver<Uuid>,
        interval: Duration,
    ) {
        let mut timer = time::interval_at(Instant::now() + interval, interval);
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            let previous_run = self.info.run_id;
            let was_running = self.info.running();
            // A disconnect has priority. Otherwise give the clock and the inbox
            // a fair turn even if computing a tick takes longer than the interval.
            let action = tokio::select! {
                biased;
                Some(id) = left.recv() => Some(Action::Leave(id)),
                action = async {
                    tokio::select! {
                        _ = timer.tick(), if self.info.running() => Some(Action::Tick),
                        action = input.recv() => action,
                    }
                } => action,
            };
            match action {
                Some(Action::EventDefinitions(reply)) => {
                    let _ = reply.send(
                        self.session
                            .traffic()
                            .event_definitions()
                            .cloned()
                            .collect(),
                    );
                }
                Some(Action::WaitTrace { entity, reply }) => {
                    let _ = reply.send(self.session.traffic().wait_trace(entity));
                }
                Some(Action::Tick) => self.step(self.info.dt, None),
                None => break,
                Some(Action::Close(done)) => {
                    self.clients.clear();
                    let _ = done.send(());
                    break;
                }
                Some(Action::Leave(id)) => {
                    if self
                        .clients
                        .remove(&id)
                        .is_some_and(|c| c.role == ClientRole::CriticalDriver)
                    {
                        self.fault("Critical driver disconnected");
                    }
                }
                Some(Action::Join { id, role, output }) => {
                    self.clients.insert(
                        id,
                        Client {
                            role,
                            output,
                            loading: false,
                        },
                    );
                    self.send_snapshot(id, None);
                }
                Some(Action::Input { id, message }) => {
                    let request_id = message.as_ref().ok().and_then(|m| m.request_id);
                    if let Err(e) = message.and_then(|m| self.process(id, m)) {
                        self.send(
                            id,
                            ServerMessage::Error {
                                request_id,
                                message: &e,
                            },
                        );
                    }
                }
                Some(Action::Reset { run_id, reply }) => {
                    let _ = reply.send(self.reset(run_id, None));
                }
            }
            // A full outgoing channel can also evict a controller.
            self.release_disconnected_driver();
            // A departing window must release only its own hold, including
            // when it was evicted during publication rather than by Leave.
            if self.info.waiting_for_view && !self.clients.values().any(|c| c.loading) {
                self.info.waiting_for_view = false;
                self.publish(None, None, false);
            }
            if previous_run != self.info.run_id || (!was_running && self.info.running()) {
                timer.reset();
            }
        }
    }

    fn release_disconnected_driver(&mut self) {
        let Some(owner) = self.input_owner else {
            return;
        };
        if self.clients.contains_key(&owner) {
            return;
        }
        self.input_owner = None;
        if self.info.faulted {
            return;
        }
        let Some(entity_id) = self.info.ego_entity_id else {
            return;
        };
        if self
            .latest
            .borrow()
            .snapshot
            .entities
            .iter()
            .any(|e| e.id == entity_id && e.control_mode == ControlMode::ExternalControl)
        {
            match self.session.submit_command(Command::SetEgoControl {
                entity_id,
                control: EgoControl::default(),
            }) {
                Ok(_) => self.publish(None, None, false),
                Err(e) => self.fault(&e.to_string()),
            }
        }
    }

    fn step(&mut self, dt: f64, reply: Option<ReplyTo>) {
        match self.session.step(dt) {
            Ok(_) => self.publish(reply, None, false),
            Err(e) => self.fault(&e.to_string()),
        }
    }

    fn process(&mut self, id: Uuid, input: Request) -> Result<(), String> {
        let Some(client) = self.clients.get(&id) else {
            return Ok(());
        };
        let Request {
            request_id,
            message,
        } = input;
        let run_id = match &message {
            ClientMessage::GetSnapshot => {
                self.send_snapshot(id, request_id);
                return Ok(());
            }
            ClientMessage::Step { run_id, .. }
            | ClientMessage::SetPaused { run_id, .. }
            | ClientMessage::SetViewLoading { run_id, .. }
            | ClientMessage::Reset { run_id }
            | ClientMessage::SubmitCommand { run_id, .. } => *run_id,
        };
        if client.role == ClientRole::Observer {
            return Err("Observer is read-only".into());
        }
        let reply = Some(ReplyTo {
            client: id,
            request_id,
        });
        if matches!(message, ClientMessage::Reset { .. }) {
            return self.reset(run_id, reply).map(|_| ());
        }
        self.check_run(run_id)?;
        if self.info.faulted {
            return Err("Session faulted. Reset required".into());
        }
        let result = match message {
            ClientMessage::Step { dt, .. } => {
                if self.info.mode != Mode::Lockstep {
                    return Err("Step requires lockstep mode".into());
                }
                let dt = dt.unwrap_or(self.info.dt);
                period(dt)?;
                self.step(dt, reply);
                return Ok(());
            }
            ClientMessage::SetPaused { paused, .. } => {
                if self.info.mode != Mode::Realtime {
                    return Err("SetPaused requires realtime mode".into());
                }
                self.info.paused = paused;
                None
            }
            ClientMessage::SetViewLoading { loading, .. } => {
                if self.info.mode != Mode::Realtime {
                    return Err("SetViewLoading requires realtime mode".into());
                }
                self.clients.get_mut(&id).unwrap().loading = loading;
                self.info.waiting_for_view = self.clients.values().any(|c| c.loading);
                None
            }
            ClientMessage::SubmitCommand { command, .. } => {
                let owner = match &command {
                    Command::SetEgoControl { .. } => Some(id),
                    Command::SetEgoControlMode { mode, .. }
                        if *mode != ControlMode::ExternalControl =>
                    {
                        None
                    }
                    _ => self.input_owner,
                };
                let result = self
                    .session
                    .submit_command(command)
                    .map_err(|e| e.to_string())?;
                self.input_owner = owner;
                Some(result)
            }
            _ => unreachable!(),
        };
        self.publish(reply, result, false);
        Ok(())
    }

    fn check_run(&self, expected: Uuid) -> Result<(), String> {
        if self.info.run_id != expected {
            return Err("Stale run_id".into());
        }
        Ok(())
    }

    fn reset(&mut self, run_id: Uuid, reply: Option<ReplyTo>) -> Result<Snapshot, String> {
        self.check_run(run_id)?;
        self.info
            .restart(&self.spec.initial, &mut self.session)
            .map_err(|e| e.to_string())?;
        self.input_owner = None;
        for client in self.clients.values_mut() {
            client.loading = false;
        }
        self.publish(reply, None, true);
        self.workspace
            .publish(crate::workspace::WorkspaceEvent::SessionListChanged);
        Ok(self.latest.borrow().clone())
    }

    fn update(&mut self) -> Snapshot {
        let frame = Arc::new(self.info.frame(&self.session));
        self.latest.send_replace(frame.clone());
        frame
    }

    fn publish(
        &mut self,
        reply: Option<ReplyTo>,
        result: Option<movara_core::CommandResult>,
        reset: bool,
    ) {
        let frame = self.update();
        if self.clients.is_empty() {
            return;
        }
        let message = |request_id, result| {
            if reset {
                ServerMessage::Reset {
                    request_id,
                    frame: &frame,
                }
            } else {
                ServerMessage::Snapshot {
                    request_id,
                    frame: &frame,
                    result,
                }
            }
        };
        let private = reply.map(|r| (r.client, encode(message(r.request_id, result))));
        if self.broadcast(message(None, None), private) {
            self.fault("Critical driver output unavailable");
        }
    }

    fn fault(&mut self, reason: &str) {
        if self.info.faulted {
            return;
        }
        self.info.faulted = true;
        self.info.paused = true;
        let frame = self.update();
        self.broadcast(
            ServerMessage::Faulted {
                frame: &frame,
                reason,
            },
            None,
        );
    }

    // A slow socket may skip intermediate positions, never receipts or events.
    fn broadcast(
        &mut self,
        message: ServerMessage<'_>,
        private: Option<(Uuid, Utf8Bytes)>,
    ) -> bool {
        // Each lockstep Step is an explicit synchronization point for all clients.
        let replaceable = self.info.mode == Mode::Realtime
            && matches!(&message, ServerMessage::Snapshot { frame, .. }
            if frame.snapshot.events.is_empty() && frame.snapshot.impacts.is_empty());
        let bytes = encode(message);
        let mut critical_lost = false;
        self.clients.retain(|id, c| {
            let sent = match &private {
                Some((sender, receipt)) if sender == id => c.output.reliable(receipt.clone()),
                _ if replaceable => c.output.latest(bytes.clone()),
                _ => c.output.reliable(bytes.clone()),
            };
            critical_lost |= !sent && c.role == ClientRole::CriticalDriver;
            sent
        });
        critical_lost
    }

    fn send_snapshot(&mut self, id: Uuid, request_id: Option<Uuid>) {
        let frame = self.latest.borrow().clone();
        self.send(
            id,
            ServerMessage::Snapshot {
                request_id,
                frame: &frame,
                result: None,
            },
        );
    }

    fn send(&mut self, id: Uuid, message: ServerMessage<'_>) {
        let Some(client) = self.clients.get(&id) else {
            return;
        };
        let sent = if matches!(message, ServerMessage::Error { .. }) {
            client.output.receipt(encode(message))
        } else {
            client.output.reliable(encode(message))
        };
        if !sent {
            let critical = client.role == ClientRole::CriticalDriver;
            self.clients.remove(&id);
            if critical {
                self.fault("Critical driver output unavailable");
            }
        }
    }
}

fn encode(message: ServerMessage<'_>) -> Utf8Bytes {
    serde_json::to_string(&message)
        .expect("serializable session frame")
        .into()
}
