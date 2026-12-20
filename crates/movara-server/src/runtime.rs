//! A single task owns the simulation clock, the world and publication order.
use crate::{ScenarioConfig, protocol::*};
use axum::extract::ws::Utf8Bytes;
use movara_core::{CompiledMap, CoreError, Session};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{self, Instant, MissedTickBehavior},
};
use uuid::Uuid;

pub(crate) type Snapshot = Arc<Frame>;

#[derive(Clone)]
pub(crate) struct Handle {
    pub tx: mpsc::Sender<Action>,
    pub latest: watch::Receiver<Snapshot>,
    pub departures: mpsc::UnboundedSender<Uuid>,
}

pub(crate) enum Action {
    Tick,
    Join {
        id: Uuid,
        role: ClientRole,
        output: mpsc::Sender<Utf8Bytes>,
    },
    Input {
        id: Uuid,
        message: Result<Request, String>,
    },
    Reset(oneshot::Sender<Result<Snapshot, CoreError>>),
    Close(oneshot::Sender<()>),
}

struct Client {
    role: ClientRole,
    output: mpsc::Sender<Utf8Bytes>,
}

struct Runtime {
    info: SessionInfo,
    initial: ScenarioConfig,
    session: Session,
    clients: HashMap<Uuid, Client>,
    latest: watch::Sender<Snapshot>,
}

pub(crate) fn period(dt: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(dt)
        .ok()
        .filter(|d| !d.is_zero() && Instant::now().checked_add(*d).is_some())
        .ok_or_else(|| "dt must be a positive representable clock interval".to_owned())
}

impl Handle {
    pub fn start(
        project_id: Uuid,
        map: Arc<CompiledMap>,
        initial: ScenarioConfig,
        mode: Mode,
        dt: f64,
    ) -> Result<(Self, Snapshot), String> {
        let interval = period(dt)?;
        let session = initial.start(map).map_err(|e| e.to_string())?;
        let info = SessionInfo {
            session_id: Uuid::new_v4(),
            project_id,
            run_id: Uuid::new_v4(),
            dt,
            mode,
            paused: mode == Mode::Lockstep,
            faulted: false,
            ego_entity_id: session.ego_entity_id(),
            tick: 0,
            sim_time: 0.,
        };
        let first = Arc::new(Frame {
            info: info.clone(),
            snapshot: session.snapshot(),
        });
        let (latest, rx) = watch::channel(first.clone());
        let (tx, input) = mpsc::channel(64);
        let (departures, left) = mpsc::unbounded_channel();
        let runtime = Runtime {
            info,
            initial,
            session,
            clients: HashMap::new(),
            latest,
        };
        tokio::spawn(runtime.run(input, left, interval));
        Ok((
            Self {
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
            let was_paused = self.info.paused;
            // A disconnect has priority. Otherwise give the clock and the inbox
            // a fair turn even if computing a tick takes longer than the interval.
            let action = tokio::select! {
                biased;
                Some(id) = left.recv() => {
                    if self.clients.remove(&id).is_some_and(|c| c.role == ClientRole::CriticalDriver) {
                        self.fault("Critical driver disconnected");
                    }
                    continue;
                }
                action = async {
                    tokio::select! {
                        _ = timer.tick(), if !self.info.paused => Some(Action::Tick),
                        action = input.recv() => action,
                    }
                } => action,
            };
            match action {
                Some(Action::Tick) => self.step(self.info.dt, None),
                None => break,
                Some(Action::Close(done)) => {
                    self.clients.clear();
                    let _ = done.send(());
                    break;
                }
                Some(Action::Join { id, role, output }) => {
                    self.clients.insert(id, Client { role, output });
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
                Some(Action::Reset(reply)) => {
                    let _ = reply.send(self.reset(None));
                }
            }
            if previous_run != self.info.run_id || (was_paused && !self.info.paused) {
                timer.reset();
            }
        }
    }

    fn step(&mut self, dt: f64, request_id: Option<Uuid>) {
        match self.session.step(dt) {
            Ok(_) => self.publish(request_id, None, false),
            Err(e) => self.fault(&e.to_string()),
        }
    }

    fn process(&mut self, id: Uuid, input: Request) -> Result<(), String> {
        let Some(client) = self.clients.get(&id) else {
            return Ok(());
        };
        let Request {
            request_id,
            run_id,
            message: request,
        } = input;
        if matches!(request, ClientMessage::GetSnapshot) {
            self.send_snapshot(id, request_id);
            return Ok(());
        }
        if client.role == ClientRole::Observer {
            return Err("Observer is read-only".into());
        }
        if run_id.is_some_and(|run| run != self.info.run_id) {
            return Err("Stale run_id".into());
        }
        if matches!(request, ClientMessage::Reset) {
            return self
                .reset(request_id)
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
        if self.info.faulted {
            return Err("Session faulted. Reset required".into());
        }
        let result = match request {
            ClientMessage::Step { dt } => {
                if self.info.mode != Mode::Lockstep {
                    return Err("Step requires lockstep mode".into());
                }
                let dt = dt.unwrap_or(self.info.dt);
                period(dt)?;
                self.step(dt, request_id);
                return Ok(());
            }
            ClientMessage::SetPaused { paused } => {
                if self.info.mode != Mode::Realtime {
                    return Err("SetPaused requires realtime mode".into());
                }
                self.info.paused = paused;
                None
            }
            ClientMessage::SubmitCommand { command } => Some(
                self.session
                    .submit_command(command)
                    .map_err(|e| e.to_string())?,
            ),
            _ => unreachable!(),
        };
        self.publish(request_id, result, false);
        Ok(())
    }

    fn reset(&mut self, request_id: Option<Uuid>) -> Result<Snapshot, CoreError> {
        self.session = self
            .initial
            .start(self.session.traffic().compiled_map().clone())?;
        self.info.run_id = Uuid::new_v4();
        self.info.paused = self.info.mode == Mode::Lockstep;
        self.info.faulted = false;
        self.publish(request_id, None, true);
        Ok(self.latest.borrow().clone())
    }

    fn update(&mut self) -> Snapshot {
        let snapshot = self.session.snapshot();
        self.info.tick = snapshot.tick;
        self.info.sim_time = snapshot.sim_time;
        self.info.ego_entity_id = self.session.ego_entity_id();
        let frame = Arc::new(Frame {
            info: self.info.clone(),
            snapshot,
        });
        self.latest.send_replace(frame.clone());
        frame
    }

    fn publish(
        &mut self,
        request_id: Option<Uuid>,
        result: Option<movara_core::CommandResult>,
        reset: bool,
    ) {
        let frame = self.update();
        if self.clients.is_empty() {
            return;
        }
        let message = if reset {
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
        };
        if self.broadcast(message) {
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
        self.broadcast(ServerMessage::Faulted {
            frame: &frame,
            reason,
        });
    }

    // Never let a blocked socket hold the clock. Drop a lagging subscriber,
    // treating loss of a critical driver's feed just like a disconnect.
    fn broadcast(&mut self, message: ServerMessage<'_>) -> bool {
        let bytes = encode(message);
        let mut critical_lost = false;
        self.clients.retain(|_, c| {
            let sent = c.output.try_send(bytes.clone()).is_ok();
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
        if let Some(c) = self.clients.get(&id)
            && c.output.try_send(encode(message)).is_err()
        {
            let critical = c.role == ClientRole::CriticalDriver;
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
