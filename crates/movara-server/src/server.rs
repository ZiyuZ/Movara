//! Single-core TCP server hosting one `movara-core::Simulation` instance on `127.0.0.1`.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use movara_core::{
    Command, CommandResult, CoreError, EntityId, OpenWorldTraffic, ScenarioEvent, Simulation,
    SimulationConfig, StepResult, WorldSnapshot,
};

/// Scenario declarations read from an optional scenario.json file.
#[derive(Debug, Default, serde::Deserialize)]
pub struct ScenarioConfig {
    #[serde(default)]
    pub events: Vec<ScenarioEvent>,
    pub seed: Option<u64>,
    pub dt: Option<f64>,
    pub traffic_model: Option<movara_core::TrafficModelPreset>,
}

fn standard_world(
    config: SimulationConfig,
    events: &[ScenarioEvent],
) -> Result<Simulation, CoreError> {
    let mut sim = Simulation::new_standard_intersection(config)?;
    if !events.is_empty() {
        sim.submit_command(Command::RegisterScenarioEvents {
            events: events.to_vec(),
        })?;
    }
    Ok(sim)
}

use crate::protocol::{
    ClientMessage, ClientRole, PROTOCOL_VERSION, ServerMessage, read_frame, write_frame,
};

/// Configuration for starting `movara-server`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: String,
    pub sim_config: SimulationConfig,
    /// When true, a background pacing thread advances the simulation at fixed `dt` while unpaused.
    pub realtime: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:17890".to_owned(),
            sim_config: SimulationConfig::default(),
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
    /// Bind TCP listener, initialize `Simulation::new_standard_intersection`, and start serving clients.
    pub fn start(config: ServerConfig) -> io::Result<Self> {
        Self::start_with_scenario(config, ScenarioConfig::default())
    }

    pub fn start_with_scenario(config: ServerConfig, scenario: ScenarioConfig) -> io::Result<Self> {
        let sim = standard_world(config.sim_config, &scenario.events)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        Self::start_world(
            config,
            ServerWorld::Standard(Box::new(sim)),
            scenario.events,
        )
    }

    pub fn start_opendrive(config: ServerConfig, traffic: OpenWorldTraffic) -> io::Result<Self> {
        if !config.sim_config.dt.is_finite() || config.sim_config.dt <= 0.0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "dt must be finite and positive",
            ));
        }
        Self::start_world(
            config,
            ServerWorld::OpenDrive(Box::new(OpenDriveSession::new(traffic))),
            Vec::new(),
        )
    }

    fn start_world(
        config: ServerConfig,
        world: ServerWorld,
        scenario_events: Vec<ScenarioEvent>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(&config.bind_addr)?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;

        let state = Arc::new(Mutex::new(ServerState {
            world,
            scenario_events,
            sim_config: config.sim_config,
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
            let dt = Duration::try_from_secs_f64(config.sim_config.dt)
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
    world: ServerWorld,
    sim_config: SimulationConfig,
    realtime: bool,
    mode: RunMode,
    scenario_events: Vec<ScenarioEvent>,
}

enum ServerWorld {
    Standard(Box<Simulation>),
    OpenDrive(Box<OpenDriveSession>),
}

struct OpenDriveSession {
    initial: OpenWorldTraffic,
    traffic: OpenWorldTraffic,
    tick: u64,
    time: f64,
    version: u64,
}

impl OpenDriveSession {
    fn new(traffic: OpenWorldTraffic) -> Self {
        Self {
            initial: traffic.clone(),
            traffic,
            tick: 0,
            time: 0.0,
            version: 0,
        }
    }

    fn snapshot(&self) -> WorldSnapshot {
        let traffic = &self.traffic;
        WorldSnapshot {
            events: traffic.scenario_events().to_vec(),
            tick: self.tick,
            sim_time: self.time,
            state_version: self.version,
            signals: traffic.signal_snapshot(),
            junction_signals: traffic.junction_signals(),
            signal_controller: traffic.signal_controller_config(),
            entities: traffic.entity_snapshots(),
            active_contacts: traffic.ego_contact_record().into_iter().collect(),
            environment: *traffic.environment(),
            hazards: traffic.hazards().to_vec(),
        }
    }

    fn step(&mut self, dt: f64) -> Result<StepResult, CoreError> {
        let time = self.time + dt;
        if !time.is_finite() {
            return Err(CoreError::InvalidParameter {
                field: "sim_time".to_owned(),
                reason: "must be finite".to_owned(),
            });
        }
        self.traffic.step(dt)?;
        self.tick += 1;
        self.version += 1;
        self.time = time;
        Ok(StepResult {
            from_tick: self.tick - 1,
            to_tick: self.tick,
            dt,
            sim_time: self.time,
            state_version: self.version,
            events: self.traffic.scenario_events().to_vec(),
        })
    }

    fn command_ack(&mut self) -> ServerMessage {
        self.version += 1;
        ServerMessage::CommandAck {
            result: CommandResult {
                effective_tick: self.tick,
                state_version: self.version,
            },
        }
    }

    fn respond(
        &mut self,
        mode: &mut RunMode,
        config: SimulationConfig,
        realtime: bool,
        request: ClientMessage,
    ) -> Result<ServerMessage, CoreError> {
        let traffic = &mut self.traffic;
        match request {
            ClientMessage::GetMap => {
                return Ok(ServerMessage::OpenDriveMap {
                    network: traffic.network().clone(),
                });
            }
            ClientMessage::GetSnapshot => {
                return Ok(ServerMessage::Snapshot {
                    snapshot: self.snapshot(),
                });
            }
            ClientMessage::Reset => {
                traffic.clone_from(&self.initial);
                self.tick = 0;
                self.time = 0.0;
                self.version = 0;
                *mode = RunMode::initial(realtime);
                return Ok(ServerMessage::Snapshot {
                    snapshot: self.snapshot(),
                });
            }
            _ => {}
        }
        if let RunMode::Faulted(reason) = mode {
            return Ok(halted_error("ServerHalted", reason.clone()));
        }
        match request {
            ClientMessage::TriggerSuddenCross => {
                let triggered = traffic.trigger_sudden_cross();
                self.version += u64::from(triggered);
                return Ok(ServerMessage::SuddenCrossTriggered { triggered });
            }
            ClientMessage::SetTrafficModel { preset, params } => {
                traffic.set_traffic_model_with_params(
                    preset,
                    params.unwrap_or_else(|| preset.default_params()),
                )?;
                traffic.refresh_initial_traffic_speeds()?;
            }
            ClientMessage::SetSignalController { config } => {
                traffic.set_signal_controller(config)?;
            }
            ClientMessage::SetJunctionSignal {
                junction_id,
                timing,
                override_mode,
            } => {
                traffic.set_junction_signal(junction_id, timing, override_mode)?;
            }
            ClientMessage::AdvanceJunctionSignalPhase { junction_id } => {
                traffic.advance_junction_signal_phase(junction_id)?
            }
            ClientMessage::SetEnvironment { environment } => {
                traffic.set_environment(environment)?;
                traffic.refresh_initial_traffic_speeds()?;
            }
            ClientMessage::SpawnHazard {
                kind,
                position,
                yaw,
            } => {
                let id = traffic.spawn_road_hazard(kind, position, yaw)?;
                self.version += 1;
                return Ok(ServerMessage::HazardSpawned { id });
            }
            ClientMessage::SpawnHazardAheadOfEgo { kind, distance_m } => {
                let id = traffic.spawn_hazard_ahead_of_ego(kind, distance_m)?;
                self.version += 1;
                return Ok(ServerMessage::HazardSpawned { id });
            }
            ClientMessage::ClearHazards => traffic.clear_road_hazards(),
            ClientMessage::Step { dt } => {
                return self
                    .step(dt.unwrap_or(config.dt))
                    .map(|result| ServerMessage::StepAck { result });
            }
            ClientMessage::SetPaused { paused } => {
                *mode = if paused {
                    RunMode::Paused
                } else {
                    RunMode::Running
                };
                return Ok(ServerMessage::Snapshot {
                    snapshot: self.snapshot(),
                });
            }
            ClientMessage::Hello { .. } => {
                return Err(CoreError::InvalidParameter {
                    field: "request".to_owned(),
                    reason: "Hello is only allowed as the first message".to_owned(),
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
        }
        Ok(self.command_ack())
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
    fn ego_entity_id(&self) -> Option<EntityId> {
        match &self.world {
            ServerWorld::OpenDrive(session) => session
                .traffic
                .vehicles()
                .first()
                .map(|ego| EntityId(ego.id)),
            ServerWorld::Standard(sim) => sim.ego_entity_id(),
        }
    }

    fn step(&mut self) -> Result<StepResult, CoreError> {
        match &mut self.world {
            ServerWorld::OpenDrive(session) => session.step(self.sim_config.dt),
            ServerWorld::Standard(sim) => sim.step(),
        }
    }

    fn command_ack(sim: &Simulation) -> ServerMessage {
        ServerMessage::CommandAck {
            result: CommandResult {
                effective_tick: sim.tick(),
                state_version: sim.state_version(),
            },
        }
    }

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
        let request = match request.into_command_request() {
            ClientMessage::SubmitCommand { command } if command.is_scenario_event_command() => {
                if let RunMode::Faulted(reason) = &self.mode {
                    return halted_error("ServerHalted", reason.clone());
                }
                let outcome = match &mut self.world {
                    ServerWorld::Standard(sim) => sim
                        .submit_command(command)
                        .map(|result| ServerMessage::CommandAck { result }),
                    ServerWorld::OpenDrive(session) => session
                        .traffic
                        .submit_scenario_command(command)
                        .map(|()| session.command_ack()),
                };
                return outcome.unwrap_or_else(|err| ServerMessage::Error {
                    code: "InvalidScenarioEvent".into(),
                    message: err.to_string(),
                    halted: false,
                });
            }
            request => request,
        };
        let sim = match &mut self.world {
            ServerWorld::Standard(sim) => sim.as_mut(),
            ServerWorld::OpenDrive(session) => {
                return session
                    .respond(&mut self.mode, self.sim_config, self.realtime, request)
                    .unwrap_or_else(|err| self.halt("CoreError", err.to_string()));
            }
        };
        let result = match (&self.mode, request) {
            (_, ClientMessage::Hello { .. }) => {
                return self.halt(
                    "ProtocolError",
                    "Hello is only allowed as the first message".to_owned(),
                );
            }
            (_, ClientMessage::GetMap) => {
                return ServerMessage::Map {
                    map: sim.map().clone(),
                };
            }
            (_, ClientMessage::GetSnapshot) => {
                return ServerMessage::Snapshot {
                    snapshot: sim.snapshot(),
                };
            }
            (_, ClientMessage::Reset) => standard_world(self.sim_config, &self.scenario_events)
                .map(|fresh| {
                    *sim = fresh;
                    self.mode = RunMode::initial(self.realtime);
                    ServerMessage::Snapshot {
                        snapshot: sim.snapshot(),
                    }
                }),
            (RunMode::Faulted(reason), _) => {
                return halted_error("ServerHalted", reason.clone());
            }
            (_, ClientMessage::TriggerSuddenCross) => {
                return ServerMessage::SuddenCrossTriggered {
                    triggered: sim.trigger_sudden_cross(),
                };
            }
            (_, ClientMessage::SetTrafficModel { .. }) => {
                return ServerMessage::Error {
                    code: "UnsupportedCommand".to_owned(),
                    message: "traffic models require an OpenDRIVE map".to_owned(),
                    halted: false,
                };
            }
            (_, ClientMessage::SubmitCommand { command }) => sim
                .submit_command(command)
                .map(|result| ServerMessage::CommandAck { result }),
            (_, ClientMessage::SetSignalController { config }) => sim
                .set_signal_controller(config)
                .map(|result| ServerMessage::CommandAck { result }),
            (
                _,
                ClientMessage::SetJunctionSignal {
                    junction_id,
                    timing,
                    override_mode,
                },
            ) => sim
                .set_junction_signal(junction_id, timing, override_mode)
                .map(|result| ServerMessage::CommandAck { result }),
            (_, ClientMessage::AdvanceJunctionSignalPhase { junction_id }) => sim
                .advance_junction_signal_phase(junction_id)
                .map(|result| ServerMessage::CommandAck { result }),
            (_, ClientMessage::SetEnvironment { environment }) => sim
                .set_environment(environment)
                .map(|()| Self::command_ack(sim)),
            (
                _,
                ClientMessage::SpawnHazard {
                    kind,
                    position,
                    yaw,
                },
            ) => sim
                .spawn_road_hazard(kind, position, yaw)
                .map(|id| ServerMessage::HazardSpawned { id }),
            (_, ClientMessage::SpawnHazardAheadOfEgo { kind, distance_m }) => sim
                .spawn_hazard_ahead_of_ego(kind, distance_m)
                .map(|id| ServerMessage::HazardSpawned { id }),
            (_, ClientMessage::ClearHazards) => {
                sim.clear_road_hazards();
                return Self::command_ack(sim);
            }
            (_, ClientMessage::Step { dt }) => match dt {
                Some(dt) => sim.step_with_dt(dt),
                None => sim.step(),
            }
            .map(|result| ServerMessage::StepAck { result }),
            (_, ClientMessage::SetPaused { paused }) => {
                self.mode = if paused {
                    RunMode::Paused
                } else {
                    RunMode::Running
                };
                return ServerMessage::Snapshot {
                    snapshot: sim.snapshot(),
                };
            }
            (
                _,
                ClientMessage::RegisterScenarioEvents { .. }
                | ClientMessage::TriggerScenarioEventNow { .. }
                | ClientMessage::CancelScenarioEvent { .. },
            ) => unreachable!("request was normalized"),
        };
        result.unwrap_or_else(|err| self.halt("CoreError", err.to_string()))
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
            ego_entity_id: state.ego_entity_id(),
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
            && let Err(err) = state.step()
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
