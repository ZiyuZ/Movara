//! TCP server for a shared road network session.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use movara_core::{Command, CoreError, OpenDriveSession, OpenWorldTraffic, RoadNetwork};

use crate::ScenarioConfig;
use crate::protocol::{
    ClientMessage, ClientRole, PROTOCOL_VERSION, ServerMessage, read_frame, write_frame,
};

/// Configuration for starting `movara-server`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: String,
    /// Default step in seconds, also used for real-time pacing.
    pub dt: f64,
    /// When true, a background pacing thread advances the simulation at fixed `dt` while unpaused.
    pub realtime: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:17890".to_owned(),
            dt: 0.02,
            realtime: false,
        }
    }
}

/// Handle to a running `movara-server` instance.
pub struct RunningServer {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
    realtime_thread: Option<JoinHandle<()>>,
}

impl RunningServer {
    /// Resolve scenario overrides and validate the entire initial world before binding.
    pub fn start_with_scenario(
        mut config: ServerConfig,
        scenario: ScenarioConfig,
        network: RoadNetwork,
    ) -> io::Result<Self> {
        config.dt = scenario.dt.unwrap_or(config.dt);
        let traffic = scenario
            .open_world(network)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        Self::start_opendrive(config, traffic)
    }

    pub fn start_opendrive(config: ServerConfig, traffic: OpenWorldTraffic) -> io::Result<Self> {
        if !config.dt.is_finite() || config.dt <= 0.0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "dt must be finite and positive",
            ));
        }
        let listener = TcpListener::bind(&config.bind_addr)?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;

        let state = Arc::new(Mutex::new(ServerState {
            initial: traffic.clone(),
            session: OpenDriveSession::new(traffic),
            dt: config.dt,
            realtime: config.realtime,
            mode: RunMode::initial(config.realtime),
        }));
        let mut server = Self {
            addr,
            shutdown: Arc::new(AtomicBool::new(false)),
            accept_thread: None,
            realtime_thread: None,
        };
        if config.realtime {
            let dt = Duration::try_from_secs_f64(config.dt)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
            if dt.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "realtime dt rounds to zero",
                ));
            }
            let state = Arc::clone(&state);
            let shutdown = Arc::clone(&server.shutdown);
            server.realtime_thread = Some(
                thread::Builder::new()
                    .name("movara-realtime".to_owned())
                    .spawn(move || run_realtime(&state, &shutdown, dt))?,
            );
        }
        let shutdown = Arc::clone(&server.shutdown);
        match thread::Builder::new()
            .name("movara-accept".to_owned())
            .spawn(move || accept_clients(listener, &state, &shutdown))
        {
            Ok(worker) => server.accept_thread = Some(worker),
            Err(err) => {
                server.shutdown();
                return Err(err);
            }
        }
        Ok(server)
    }

    /// Actual bound socket address (useful when binding to `127.0.0.1:0` in tests).
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stop accepting new connections and join server threads cleanly.
    pub fn shutdown(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(worker) = self.realtime_thread.take() {
            worker.thread().unpark();
            worker.join().expect("realtime thread panicked");
        }
        if let Some(worker) = self.accept_thread.take() {
            worker.join().expect("accept thread panicked");
        }
    }
}

struct ServerState {
    initial: OpenWorldTraffic,
    session: OpenDriveSession,
    dt: f64,
    realtime: bool,
    mode: RunMode,
}

impl ServerState {
    fn handle(&mut self, request: ClientMessage) -> Result<ServerMessage, CoreError> {
        let session = &mut self.session;
        match request {
            ClientMessage::GetMap => {
                return Ok(ServerMessage::OpenDriveMap {
                    network: session.traffic().network().clone(),
                });
            }
            ClientMessage::GetSnapshot => {
                return Ok(ServerMessage::Snapshot {
                    snapshot: session.snapshot(),
                });
            }
            ClientMessage::Reset => {
                *session = OpenDriveSession::new(self.initial.clone());
                self.mode = RunMode::initial(self.realtime);
                return Ok(ServerMessage::Snapshot {
                    snapshot: session.snapshot(),
                });
            }
            _ => {}
        }
        if let RunMode::Faulted(reason) = &self.mode {
            return Ok(halted_error("ServerHalted", reason.clone()));
        }
        let result = match request {
            ClientMessage::TriggerSuddenCross => {
                return Ok(ServerMessage::SuddenCrossTriggered {
                    triggered: session.trigger_sudden_cross(),
                });
            }
            ClientMessage::SetTrafficModel { preset, params } => {
                session.set_traffic_model(preset, params)?
            }
            ClientMessage::SetSignalController { config } => {
                session.submit_command(Command::SetSignalController { config })?
            }
            ClientMessage::SetJunctionSignal {
                junction_id,
                timing,
                override_mode,
            } => session.submit_command(Command::SetJunctionSignal {
                junction_id,
                timing,
                override_mode,
            })?,
            ClientMessage::AdvanceJunctionSignalPhase { junction_id } => {
                session.submit_command(Command::AdvanceJunctionSignalPhase { junction_id })?
            }
            ClientMessage::SetEnvironment { environment } => {
                session.set_environment(environment)?
            }
            ClientMessage::SpawnHazard {
                kind,
                position,
                yaw,
            } => {
                let id = session.spawn_road_hazard(kind, position, yaw)?;
                return Ok(ServerMessage::HazardSpawned { id });
            }
            ClientMessage::SpawnHazardAheadOfEgo { kind, distance_m } => {
                let id = session.spawn_hazard_ahead_of_ego(kind, distance_m)?;
                return Ok(ServerMessage::HazardSpawned { id });
            }
            ClientMessage::ClearHazards => session.clear_road_hazards(),
            ClientMessage::Step { dt } => {
                return session
                    .step(dt.unwrap_or(self.dt))
                    .map(|result| ServerMessage::StepAck { result });
            }
            ClientMessage::SetPaused { paused } => {
                self.mode = if paused {
                    RunMode::Paused
                } else {
                    RunMode::Running
                };
                return Ok(ServerMessage::Snapshot {
                    snapshot: session.snapshot(),
                });
            }
            ClientMessage::Hello { .. } => {
                return Err(CoreError::InvalidParameter {
                    field: "request".to_owned(),
                    reason: "Hello is only allowed as the first message".to_owned(),
                });
            }
            ClientMessage::SubmitCommand { command } if command.is_scenario_event_command() => {
                return Ok(match session.submit_command(command) {
                    Ok(result) => ServerMessage::CommandAck { result },
                    Err(err) => ServerMessage::Error {
                        code: "InvalidScenarioEvent".into(),
                        message: err.to_string(),
                        halted: false,
                    },
                });
            }
            ClientMessage::SubmitCommand { .. } => {
                return Ok(ServerMessage::Error {
                    code: "UnsupportedCommand".to_owned(),
                    message: "use OpenDRIVE request messages".to_owned(),
                    halted: false,
                });
            }
            ClientMessage::GetMap | ClientMessage::GetSnapshot | ClientMessage::Reset => {
                unreachable!()
            }
            ClientMessage::RegisterScenarioEvents { .. }
            | ClientMessage::TriggerScenarioEventNow { .. }
            | ClientMessage::CancelScenarioEvent { .. } => unreachable!("request was normalized"),
        };
        Ok(ServerMessage::CommandAck { result })
    }
}

enum RunMode {
    Running,
    Paused,
    Faulted(String),
}

impl RunMode {
    fn initial(realtime: bool) -> Self {
        if realtime {
            Self::Running
        } else {
            Self::Paused
        }
    }
}

impl ServerState {
    fn halt(&mut self, code: &str, message: String) -> ServerMessage {
        if !matches!(self.mode, RunMode::Faulted(_)) {
            self.mode = RunMode::Faulted(message.clone());
        }
        halted_error(code, message)
    }

    fn respond(&mut self, role: ClientRole, request: ClientMessage) -> ServerMessage {
        if role == ClientRole::Observer
            && !matches!(
                request,
                ClientMessage::Hello { .. } | ClientMessage::GetMap | ClientMessage::GetSnapshot
            )
        {
            return match &self.mode {
                RunMode::Faulted(reason) => halted_error("ServerHalted", reason.clone()),
                _ => ServerMessage::Error {
                    code: "ReadOnlyRole".to_owned(),
                    message: "observers can only read the map and snapshot".to_owned(),
                    halted: false,
                },
            };
        }
        self.handle(request.into_command_request())
            .unwrap_or_else(|err| self.halt("CoreError", err.to_string()))
    }

    fn advance(&mut self) -> Result<(), CoreError> {
        self.session.step(self.dt)?;
        Ok(())
    }
}

fn halted_error(code: &str, message: String) -> ServerMessage {
    ServerMessage::Error {
        code: code.to_owned(),
        message,
        halted: true,
    }
}

fn accept_clients(
    listener: TcpListener,
    state: &Arc<Mutex<ServerState>>,
    shutdown: &Arc<AtomicBool>,
) {
    let mut clients: Vec<JoinHandle<()>> = Vec::new();
    while !shutdown.load(Ordering::SeqCst) {
        let mut index = 0;
        while index < clients.len() {
            if clients[index].is_finished() {
                let worker = clients.swap_remove(index);
                worker.join().expect("client thread panicked");
            } else {
                index += 1;
            }
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let client_state = Arc::clone(state);
                let client_shutdown = Arc::clone(shutdown);
                let worker = (|| {
                    stream.set_nonblocking(false)?;
                    stream.set_nodelay(true)?;
                    let interval = Some(Duration::from_millis(50));
                    stream.set_read_timeout(interval)?;
                    stream.set_write_timeout(interval)?;
                    thread::Builder::new()
                        .name("movara-client".to_owned())
                        .spawn(move || serve_client(stream, &client_state, &client_shutdown))
                })();
                match worker {
                    Ok(client) => clients.push(client),
                    Err(err) => {
                        state.lock().expect("server state mutex poisoned").halt(
                            "ServerError",
                            format!("could not start client connection: {err}"),
                        );
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10))
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => {
                state.lock().expect("server state mutex poisoned").halt(
                    "ServerError",
                    format!("could not accept client connection: {err}"),
                );
                break;
            }
        }
    }
    for worker in clients {
        worker.join().expect("client thread panicked");
    }
}

// Check shutdown between socket calls while preserving partial reads and writes in the codec.
struct ClientConnection<'a> {
    stream: TcpStream,
    shutdown: &'a AtomicBool,
}

impl ClientConnection<'_> {
    fn socket_io(
        &self,
        mut operation: impl FnMut(&TcpStream) -> io::Result<usize>,
    ) -> io::Result<usize> {
        while !self.shutdown.load(Ordering::SeqCst) {
            match operation(&self.stream) {
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                result => return result,
            }
        }
        Err(io::ErrorKind::ConnectionAborted.into())
    }
}

impl Read for ClientConnection<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.socket_io(|mut stream| stream.read(buf))
    }
}

impl Write for ClientConnection<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.socket_io(|mut stream| stream.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn serve_client(stream: TcpStream, state: &Mutex<ServerState>, shutdown: &AtomicBool) {
    let mut stream = ClientConnection { stream, shutdown };
    let hello: ClientMessage = match read_frame(&mut stream) {
        Ok(hello) => hello,
        Err(err) => {
            if err.kind() == io::ErrorKind::InvalidData {
                reject_frame(&mut stream, state, shutdown, err.to_string());
            }
            return;
        }
    };
    let ClientMessage::Hello { role, .. } = hello else {
        reject_frame(
            &mut stream,
            state,
            shutdown,
            "expected Hello as the first message".to_owned(),
        );
        return;
    };
    let welcome = {
        let state = state.lock().expect("server state mutex poisoned");
        ServerMessage::Welcome {
            protocol_version: PROTOCOL_VERSION,
            ego_entity_id: state.session.ego_entity_id(),
            paused: !matches!(state.mode, RunMode::Running),
            faulted: match &state.mode {
                RunMode::Faulted(reason) => Some(reason.clone()),
                _ => None,
            },
        }
    };
    if write_frame(&mut stream, &welcome).is_ok() {
        while !shutdown.load(Ordering::SeqCst) {
            let request = match read_frame(&mut stream) {
                Ok(request) => request,
                Err(err) => {
                    if err.kind() == io::ErrorKind::InvalidData {
                        reject_frame(&mut stream, state, shutdown, err.to_string());
                        return;
                    }
                    break;
                }
            };
            let response = {
                let mut state = state.lock().expect("server state mutex poisoned");
                if shutdown.load(Ordering::SeqCst) {
                    break;
                }
                state.respond(role, request)
            };
            if write_frame(&mut stream, &response).is_err() {
                break;
            }
        }
    }
    if role == ClientRole::CriticalDriver {
        let mut state = state.lock().expect("server state mutex poisoned");
        if !shutdown.load(Ordering::SeqCst) {
            state.halt(
                "CriticalDriverDisconnected",
                "critical driver disconnected unexpectedly".to_owned(),
            );
        }
    }
}

fn reject_frame(
    stream: &mut ClientConnection<'_>,
    state: &Mutex<ServerState>,
    shutdown: &AtomicBool,
    mut message: String,
) {
    // Keep a malformed request's diagnostic small enough to send to other clients.
    message.truncate(message.floor_char_boundary(1024));
    let response = {
        let mut state = state.lock().expect("server state mutex poisoned");
        if shutdown.load(Ordering::SeqCst) {
            return;
        }
        state.halt("ProtocolError", message)
    };
    // The peer may have already disconnected after sending the invalid frame.
    let _ = write_frame(stream, &response);
}

fn run_realtime(state: &Mutex<ServerState>, shutdown: &AtomicBool, dt: Duration) {
    while !shutdown.load(Ordering::SeqCst) {
        let start = Instant::now();
        loop {
            let remaining = dt.saturating_sub(start.elapsed());
            if remaining.is_zero() || shutdown.load(Ordering::SeqCst) {
                break;
            }
            thread::park_timeout(remaining.min(Duration::from_millis(100)));
        }
        let mut state = state.lock().expect("server state mutex poisoned");
        if !shutdown.load(Ordering::SeqCst)
            && matches!(state.mode, RunMode::Running)
            && let Err(err) = state.advance()
        {
            state.halt("CoreError", err.to_string());
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}
