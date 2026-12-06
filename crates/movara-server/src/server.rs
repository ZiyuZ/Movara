//! Single-core TCP server hosting one `movara-core::Simulation` instance on `127.0.0.1`.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use movara_core::{CommandResult, Simulation, SimulationConfig};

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
        let sim = Simulation::new_standard_intersection(config.sim_config)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        let listener = TcpListener::bind(&config.bind_addr)?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;

        let state = Arc::new(Mutex::new(ServerState {
            sim,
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
    sim: Simulation,
    sim_config: SimulationConfig,
    realtime: bool,
    mode: RunMode,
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
    fn command_ack(&self) -> ServerMessage {
        ServerMessage::CommandAck {
            result: CommandResult {
                effective_tick: self.sim.tick(),
                state_version: self.sim.state_version(),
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
        let result = match (&self.mode, request) {
            (_, ClientMessage::Hello { .. }) => {
                return self.halt(
                    "ProtocolError",
                    "Hello is only allowed as the first message".to_owned(),
                );
            }
            (_, ClientMessage::GetMap) => {
                return ServerMessage::Map {
                    map: self.sim.map().clone(),
                };
            }
            (_, ClientMessage::GetSnapshot) => {
                return ServerMessage::Snapshot {
                    snapshot: self.sim.snapshot(),
                };
            }
            (_, ClientMessage::Reset) => Simulation::new_standard_intersection(self.sim_config)
                .map(|sim| {
                    self.sim = sim;
                    self.mode = RunMode::initial(self.realtime);
                    ServerMessage::Snapshot {
                        snapshot: self.sim.snapshot(),
                    }
                }),
            (RunMode::Faulted(reason), _) => {
                return halted_error("ServerHalted", reason.clone());
            }
            (_, ClientMessage::SubmitCommand { command }) => self
                .sim
                .submit_command(command)
                .map(|result| ServerMessage::CommandAck { result }),
            (_, ClientMessage::SetSignalController { config }) => self
                .sim
                .set_signal_controller(config)
                .map(|result| ServerMessage::CommandAck { result }),
            (
                _,
                ClientMessage::SetJunctionSignal {
                    junction_id,
                    timing,
                    override_mode,
                },
            ) => self
                .sim
                .set_junction_signal(junction_id, timing, override_mode)
                .map(|result| ServerMessage::CommandAck { result }),
            (_, ClientMessage::AdvanceJunctionSignalPhase { junction_id }) => self
                .sim
                .advance_junction_signal_phase(junction_id)
                .map(|result| ServerMessage::CommandAck { result }),
            (_, ClientMessage::SetEnvironment { environment }) => self
                .sim
                .set_environment(environment)
                .map(|()| self.command_ack()),
            (
                _,
                ClientMessage::SpawnHazard {
                    kind,
                    position,
                    yaw,
                },
            ) => self
                .sim
                .spawn_road_hazard(kind, position, yaw)
                .map(|id| ServerMessage::HazardSpawned { id }),
            (_, ClientMessage::SpawnHazardAheadOfEgo { kind, distance_m }) => self
                .sim
                .spawn_hazard_ahead_of_ego(kind, distance_m)
                .map(|id| ServerMessage::HazardSpawned { id }),
            (_, ClientMessage::ClearHazards) => {
                self.sim.clear_road_hazards();
                return self.command_ack();
            }
            (_, ClientMessage::Step { dt }) => match dt {
                Some(dt) => self.sim.step_with_dt(dt),
                None => self.sim.step(),
            }
            .map(|result| ServerMessage::StepAck { result }),
            (_, ClientMessage::SetPaused { paused }) => {
                self.mode = if paused {
                    RunMode::Paused
                } else {
                    RunMode::Running
                };
                return ServerMessage::Snapshot {
                    snapshot: self.sim.snapshot(),
                };
            }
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
            ego_entity_id: state.sim.ego_entity_id(),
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
            && let Err(err) = state.sim.step()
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
