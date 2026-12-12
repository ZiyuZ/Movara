//! Movara Godot 4 GDExtension bridge (`movara-gdext`).
//!
//! Responsibilities:
//! - Expose a single `MovaraBridge` Godot class supporting both in-process `movara-core`
//!   and localhost `movara-server` (`127.0.0.1`) backends via the exact same API.
//! - Centralize all Z-up <-> Y-up conversions through `movara_core::CoordTransform`.
//! - Catch all `Result` errors safely, log via `godot_error!`, and halt simulation without
//!   ever panicking across the FFI boundary.

mod inspection;
mod scene;

use std::net::TcpStream;
use std::path::Path;
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

use godot::prelude::*;
use movara_core::traffic_model::TrafficModelParams;
use movara_core::{
    Command, ControlMode, CoordTransform, CoreError, EntityId, EnvironmentState, GodotQuat,
    GodotVec3, HazardKind, JunctionSignalOverride, OpenDriveSession, OpenWorldTraffic, Pose3,
    Precipitation, Quat, SignalColor, SignalGroup, Simulation, SimulationConfig, TrafficFlowConfig,
    TrafficModelPreset, Vec2, Vec3,
};
use movara_server::protocol::{read_frame, write_frame};
use movara_server::{ClientMessage, ClientRole, ServerMessage};

struct MovaraExtension;

const TRIAL_SEED: u64 = 2026;
type RoadBuild = JoinHandle<Result<(OpenWorldTraffic, TrafficFlowConfig), CoreError>>;

fn build_trial(json: &str) -> Result<(OpenWorldTraffic, TrafficFlowConfig), CoreError> {
    let network = movara_scene::compile_road_project(json)?;
    let config = TrafficFlowConfig {
        target_vehicle_count: network.driving_lanes.len(),
        target_cyclist_count: Some(0),
        ..Default::default()
    };
    let traffic = OpenWorldTraffic::new(network, config, TRIAL_SEED)?;
    Ok((traffic, config))
}

#[test]
fn road_worker_builds_traffic_without_a_godot_runtime() {
    let json =
        r#"{"version":1,"roads":[{"id":1,"start":[0,0],"end":[80,0],"forward":2,"reverse":1}]}"#;
    let (traffic, config) = std::thread::spawn(move || build_trial(json))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(config.target_vehicle_count, 3);
    assert_eq!(traffic.vehicles().len(), 3);
    let mut session = OpenDriveSession::new(traffic);
    session.step(0.02).unwrap();
    assert_eq!(session.sim_time(), 0.02);
}

#[gdextension]
unsafe impl ExtensionLibrary for MovaraExtension {}

enum Backend {
    Uninitialized,
    Local {
        sim: Box<Simulation>,
        config: SimulationConfig,
    },
    OpenDrive {
        session: Box<OpenDriveSession>,
        inspection: inspection::History,
        flow_config: TrafficFlowConfig,
        dt: f64,
        seed: u64,
    },
    Remote {
        stream: TcpStream,
        ego_entity_id: Option<EntityId>,
    },
}

/// Unified Godot 4 bridge to `movara-core` (in-process) or `movara-server` (TCP).
#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct MovaraBridge {
    base: Base<RefCounted>,
    #[init(val = Backend::Uninitialized)]
    backend: Backend,
    #[init(val = CoordTransform::IDENTITY)]
    coord: CoordTransform,
    #[init(val = false)]
    halted: bool,
    #[init(val = String::new())]
    last_error: String,
    #[init(val = None)]
    road_build: Option<RoadBuild>,
}

impl Drop for MovaraBridge {
    fn drop(&mut self) {
        // A closing application must not unload the extension under a running worker.
        if let Some(worker) = self.road_build.take() {
            let _ = worker.join();
        }
    }
}

impl MovaraBridge {
    fn install_traffic(
        &mut self,
        traffic: OpenWorldTraffic,
        flow_config: TrafficFlowConfig,
        dt: f64,
        seed: u64,
    ) {
        self.backend = Backend::OpenDrive {
            session: Box::new(OpenDriveSession::new(traffic)),
            inspection: Default::default(),
            flow_config,
            dt,
            seed,
        };
        self.halted = false;
        self.last_error.clear();
    }

    fn configure_traffic_model(&mut self, model: &str, params: Option<TrafficModelParams>) -> bool {
        let preset = match model.parse::<TrafficModelPreset>() {
            Ok(preset) => preset,
            Err(err) => return self.fail_non_fatal(err.to_string()),
        };
        if matches!(self.backend, Backend::Remote { .. }) {
            return self.remote_mutation(&ClientMessage::SetTrafficModel { preset, params });
        }
        let Backend::OpenDrive { session, .. } = &mut self.backend else {
            return self.fail_non_fatal("Traffic model requires an OpenDRIVE map");
        };
        if let Err(err) = session.set_traffic_model(preset, params) {
            return self.fail_non_fatal(err.to_string());
        }
        self.last_error.clear();
        true
    }

    fn apply_environment(&mut self, environment: Result<EnvironmentState, CoreError>) -> bool {
        let environment = match environment {
            Ok(state) => state,
            Err(err) => return self.fail_non_fatal(err.to_string()),
        };
        let result = match &mut self.backend {
            Backend::Local { sim, .. } => sim.set_environment(environment),
            Backend::OpenDrive { session, .. } => session.set_environment(environment).map(|_| ()),
            Backend::Remote { .. } => {
                return self.remote_mutation(&ClientMessage::SetEnvironment { environment });
            }
            Backend::Uninitialized => {
                return self.fail_non_fatal("MovaraBridge is not initialized");
            }
        };
        match result {
            Ok(()) => true,
            Err(err) => self.fail_non_fatal(err.to_string()),
        }
    }

    fn hazard_id_or_error(&mut self, result: Result<u64, CoreError>) -> i64 {
        match result {
            Ok(id) => id as i64,
            Err(err) => {
                self.fail_non_fatal(err.to_string());
                -1
            }
        }
    }

    fn fail_non_fatal(&mut self, msg: impl Into<String>) -> bool {
        let text = msg.into();
        self.last_error = text.clone();
        godot_warn!("[MovaraBridge] {text}");
        false
    }

    fn fail(&mut self, msg: impl Into<String>) -> bool {
        let text = msg.into();
        self.halted = true;
        self.last_error = text.clone();
        godot_error!("[MovaraBridge] {text}");
        false
    }

    fn fail_string(&mut self, msg: impl Into<String>) -> GString {
        self.fail(msg);
        GString::new()
    }

    fn remote_request(&mut self, request: &ClientMessage) -> Option<ServerMessage> {
        let Backend::Remote { stream, .. } = &mut self.backend else {
            self.fail("not connected to a remote movara-server");
            return None;
        };
        if let Err(err) = write_frame(stream, request) {
            self.fail(format!("remote write failed: {err}"));
            return None;
        }
        match read_frame(stream) {
            Ok(ServerMessage::Error {
                code,
                message,
                halted,
            }) => {
                let error = format!("[{code}] {message} (halted={halted})");
                if halted {
                    self.fail(error);
                } else {
                    self.fail_non_fatal(error);
                }
                None
            }
            Ok(reply) => Some(reply),
            Err(err) => {
                self.fail(format!("remote read failed: {err}"));
                None
            }
        }
    }

    fn remote_mutation(&mut self, request: &ClientMessage) -> bool {
        match self.remote_request(request) {
            Some(ServerMessage::CommandAck { .. }) => true,
            Some(other) => self.fail(format!("unexpected remote command response: {other:?}")),
            None => false,
        }
    }

    fn remote_hazard_id(&mut self, request: &ClientMessage) -> i64 {
        match self.remote_request(request) {
            Some(ServerMessage::HazardSpawned { id }) => id as i64,
            Some(other) => {
                self.fail(format!("unexpected remote hazard response: {other:?}"));
                -1
            }
            None => -1,
        }
    }

    fn step_internal(&mut self, dt: Option<f64>) -> GString {
        if self.halted {
            return GString::new();
        }
        let result = match &mut self.backend {
            Backend::Uninitialized => Err("MovaraBridge is not initialized".to_owned()),
            Backend::Local { sim, .. } => match dt {
                Some(dt) => sim.step_with_dt(dt),
                None => sim.step(),
            }
            .map_err(|err| err.to_string()),
            Backend::OpenDrive {
                session,
                inspection,
                dt: fixed_dt,
                ..
            } => {
                let start = session.sim_time();
                session
                    .step(dt.unwrap_or(*fixed_dt))
                    .inspect(|_| inspection.record(session.traffic(), start))
                    .map_err(|err| err.to_string())
            }
            Backend::Remote { .. } => match self.remote_request(&ClientMessage::Step { dt }) {
                Some(ServerMessage::StepAck { result }) => Ok(result),
                Some(other) => Err(format!("unexpected step response: {other:?}")),
                None => return GString::new(),
            },
        };
        match result.and_then(|step| serde_json::to_string(&step).map_err(|err| err.to_string())) {
            Ok(json) => GString::from(&json),
            Err(err) => self.fail_string(err),
        }
    }

    fn submit_command_internal(&mut self, command: Command) -> bool {
        if self.halted {
            return false;
        }
        let scenario = command.is_scenario_event_command();
        match &mut self.backend {
            Backend::Uninitialized => self.fail("MovaraBridge is not initialized"),
            Backend::Local { sim, .. } => match sim.submit_command(command) {
                Ok(_) => true,
                Err(err) if scenario => self.fail_non_fatal(err.to_string()),
                Err(err) => self.fail(err.to_string()),
            },
            Backend::OpenDrive { session, .. } => {
                let sync = matches!(command, Command::SyncExternalPose { .. });
                match session.submit_command(command) {
                    Ok(_) => true,
                    Err(err) if sync => self.fail(err.to_string()),
                    Err(err) => self.fail_non_fatal(err.to_string()),
                }
            }
            Backend::Remote { .. } => {
                let request = match command {
                    Command::SetSignalController { config } => {
                        ClientMessage::SetSignalController { config }
                    }
                    Command::SetJunctionSignal {
                        junction_id,
                        timing,
                        override_mode,
                    } => ClientMessage::SetJunctionSignal {
                        junction_id,
                        timing,
                        override_mode,
                    },
                    Command::AdvanceJunctionSignalPhase { junction_id } => {
                        ClientMessage::AdvanceJunctionSignalPhase { junction_id }
                    }
                    command => ClientMessage::SubmitCommand { command },
                };
                self.remote_mutation(&request)
            }
        }
    }
}

#[godot_api]
impl MovaraBridge {
    /// Initialize an in-process `movara-core` standard intersection simulation.
    #[func]
    pub fn init_local(&mut self, dt: f64, seed: i64) -> bool {
        if seed < 0 {
            return self.fail(format!("invalid seed {seed}: must be >= 0"));
        }
        let config = SimulationConfig {
            dt,
            seed: seed as u64,
            ..SimulationConfig::default()
        };
        match Simulation::new_standard_intersection(config) {
            Ok(sim) => {
                self.backend = Backend::Local {
                    sim: Box::new(sim),
                    config,
                };
                self.halted = false;
                self.last_error.clear();
                true
            }
            Err(err) => self.fail(err.to_string()),
        }
    }

    /// Load road data from a Movara scene or an OpenDRIVE source.
    #[func]
    pub fn load_opendrive_map(
        &mut self,
        map_path: GString,
        target_vehicles: i64,
        dt: f64,
        seed: i64,
    ) -> bool {
        if seed < 0 || target_vehicles < 0 || !dt.is_finite() || dt <= 0.0 {
            return self.fail_non_fatal(format!(
                "invalid OpenDRIVE parameters: target_vehicles={target_vehicles}, dt={dt}, seed={seed}"
            ));
        }
        let path_str = map_path.to_string();
        let network = match movara_scene::load_network(Path::new(&path_str)) {
            Ok(n) => n,
            Err(err) => return self.fail_non_fatal(err.to_string()),
        };
        let flow_config = TrafficFlowConfig {
            target_vehicle_count: target_vehicles as usize,
            ..TrafficFlowConfig::default()
        };
        let traffic = match OpenWorldTraffic::new(network, flow_config, seed as u64) {
            Ok(t) => t,
            Err(err) => return self.fail_non_fatal(err.to_string()),
        };
        self.install_traffic(traffic, flow_config, dt, seed as u64);
        true
    }

    /// Convert the Godot string before dispatch. Only Rust data crosses the thread boundary.
    #[func]
    pub fn begin_road_project(&mut self, json: GString) -> GString {
        if self.road_build.is_some() {
            return GString::from("A road build is already pending");
        }
        let source = json.to_string();
        match Builder::new()
            .name("road-project".into())
            .spawn(move || build_trial(&source))
        {
            Ok(worker) => {
                self.road_build = Some(worker);
                self.last_error.clear();
                GString::new()
            }
            Err(err) => {
                self.last_error = err.to_string();
                GString::from(self.last_error.as_str())
            }
        }
    }

    /// Return "pending", an empty string on installation, or a diagnostic.
    #[func]
    pub fn poll_road_project(&mut self) -> GString {
        let Some(worker) = self.road_build.as_ref() else {
            return GString::from("No pending road build");
        };
        if !worker.is_finished() {
            return GString::from("pending");
        }
        let worker = self.road_build.take().unwrap();
        self.last_error = match worker.join() {
            Ok(Ok((traffic, config))) => {
                self.install_traffic(traffic, config, 0.02, TRIAL_SEED);
                return GString::new();
            }
            Ok(Err(error)) => error.to_string(),
            Err(_) => "Road build worker panicked".into(),
        };
        GString::from(self.last_error.as_str())
    }

    #[func]
    pub fn is_opendrive_mode(&self) -> bool {
        matches!(self.backend, Backend::OpenDrive { .. })
    }

    /// Change the walking law without respawning local pedestrians.
    #[func]
    pub fn set_pedestrian_model(&mut self, model: GString) -> bool {
        let Backend::OpenDrive { session, .. } = &mut self.backend else {
            return self.fail_non_fatal("Pedestrian models require a local OpenDRIVE map");
        };
        match model.to_string().parse::<movara_core::PedestrianModel>() {
            Ok(value) => {
                session.set_pedestrian_model(value);
            }
            Err(err) => return self.fail_non_fatal(err.to_string()),
        }
        self.last_error.clear();
        true
    }

    #[func]
    pub fn set_traffic_model(&mut self, preset: GString) -> bool {
        self.configure_traffic_model(&preset.to_string(), None)
    }

    /// Apply the full OpenDRIVE parameter object locally or over TCP.
    #[func]
    pub fn set_traffic_params(&mut self, model: GString, params_json: GString) -> bool {
        match serde_json::from_str(&params_json.to_string()) {
            Ok(params) => self.configure_traffic_model(&model.to_string(), Some(params)),
            Err(err) => self.fail_non_fatal(err.to_string()),
        }
    }

    /// Query only one local automatic vehicle. Diagnostics never halt a simulation.
    #[func]
    pub fn get_native_inspection_json(&mut self, id: i64, at_impact: bool) -> GString {
        if let Backend::OpenDrive {
            session,
            inspection,
            ..
        } = &self.backend
            && session.traffic().traffic_model() == TrafficModelPreset::MovaraNative
            && let Ok(id) = u64::try_from(id)
        {
            match inspection.read(session.traffic(), id, at_impact) {
                Ok(report) => return GString::from(report.to_string().as_str()),
                Err(err) => self.fail_non_fatal(err.to_string()),
            };
        } else {
            self.fail_non_fatal("Inspection requires a local Movara Native vehicle");
        }
        GString::new()
    }

    /// Set the fleet defaults for locally simulated automatic vehicles.
    #[func]
    pub fn set_native_config(&mut self, config_json: GString) -> bool {
        let Backend::OpenDrive { session, .. } = &mut self.backend else {
            return self.fail_non_fatal("Native settings require a local OpenDRIVE map");
        };
        if session.traffic().traffic_model() != TrafficModelPreset::MovaraNative {
            return self.fail_non_fatal("Select MovaraNative before applying native settings");
        }
        let config = match serde_json::from_str(&config_json.to_string()) {
            Ok(config) => config,
            Err(err) => return self.fail_non_fatal(err.to_string()),
        };
        if let Err(err) = session.set_native_config(config) {
            return self.fail_non_fatal(err.to_string());
        }
        self.last_error.clear();
        true
    }

    #[func]
    pub fn set_traffic_model_params(
        &mut self,
        model: GString,
        time_headway_s: f64,
        min_gap_m: f64,
        max_accel: f64,
        comfort_decel: f64,
        keep_clear: bool,
    ) -> bool {
        let model = model.to_string();
        let Ok(preset) = model.parse::<TrafficModelPreset>() else {
            return self.configure_traffic_model(&model, None);
        };
        self.configure_traffic_model(
            &model,
            Some(TrafficModelParams {
                time_headway_s,
                min_gap_m,
                max_accel,
                comfort_decel,
                keep_clear,
                ..preset.default_params()
            }),
        )
    }

    #[func]
    pub fn trigger_sudden_cross(&mut self) -> bool {
        if self.halted {
            return false;
        }
        match &mut self.backend {
            Backend::OpenDrive { session, .. } => session.trigger_sudden_cross(),
            Backend::Local { sim, .. } => sim.trigger_sudden_cross(),
            Backend::Remote { .. } => match self.remote_request(&ClientMessage::TriggerSuddenCross)
            {
                Some(ServerMessage::SuddenCrossTriggered { triggered }) => triggered,
                Some(other) => self.fail(format!("unexpected sudden crossing response: {other:?}")),
                None => false,
            },
            Backend::Uninitialized => false,
        }
    }

    #[func]
    pub fn set_traffic_heterogeneity(&mut self, heterogeneity: f64) -> bool {
        let Backend::OpenDrive { session, .. } = &mut self.backend else {
            return self.fail_non_fatal("Traffic heterogeneity requires an OpenDRIVE map");
        };
        if let Err(err) = session.set_traffic_heterogeneity(heterogeneity) {
            return self.fail_non_fatal(err.to_string());
        }
        self.last_error.clear();
        true
    }

    #[func]
    pub fn get_opendrive_network_json(&mut self) -> GString {
        match &self.backend {
            Backend::OpenDrive { session, .. } => {
                match serde_json::to_string(session.traffic().network()) {
                    Ok(json) => GString::from(&json),
                    Err(err) => self.fail_string(err.to_string()),
                }
            }
            _ => GString::new(),
        }
    }

    /// Connect to a running `movara-server` instance (e.g., `127.0.0.1:17890`).
    #[func]
    pub fn connect_remote(&mut self, addr: GString, client_name: GString, role: GString) -> bool {
        let parsed_role = match role.to_string().as_str() {
            "Controller" => ClientRole::Controller,
            "Observer" => ClientRole::Observer,
            "CriticalDriver" => ClientRole::CriticalDriver,
            other => return self.fail(format!("unknown client role `{other}`")),
        };
        let addr_str = addr.to_string();
        let mut stream = match TcpStream::connect_timeout(
            &match addr_str.parse() {
                Ok(sock_addr) => sock_addr,
                Err(err) => {
                    return self
                        .fail_non_fatal(format!("invalid server address `{addr_str}`: {err}"));
                }
            },
            Duration::from_millis(600),
        ) {
            Ok(s) => s,
            Err(err) => {
                return self.fail_non_fatal(format!(
                    "cannot connect to {addr_str} ({err}). Start server first: just run-server --realtime"
                ));
            }
        };
        if let Err(err) = stream.set_nodelay(true) {
            return self.fail(format!("set_nodelay failed: {err}"));
        }
        let timeout = Some(Duration::from_secs(3));
        let _ = stream.set_read_timeout(timeout);
        let _ = stream.set_write_timeout(timeout);

        let hello = ClientMessage::Hello {
            client_name: client_name.to_string(),
            role: parsed_role,
        };
        if let Err(err) = write_frame(&mut stream, &hello) {
            return self.fail(format!("handshake write failed: {err}"));
        }
        let reply: ServerMessage = match read_frame(&mut stream) {
            Ok(msg) => msg,
            Err(err) => return self.fail(format!("handshake read failed: {err}")),
        };
        match reply {
            ServerMessage::Welcome {
                ego_entity_id,
                faulted,
                ..
            } => {
                self.backend = Backend::Remote {
                    stream,
                    ego_entity_id,
                };
                if let Some(err) = faulted {
                    self.halted = true;
                    self.last_error = err;
                } else {
                    self.halted = false;
                    self.last_error.clear();
                }
                true
            }
            ServerMessage::Error { code, message, .. } => self.fail(format!("[{code}] {message}")),
            other => self.fail(format!("unexpected handshake response: {other:?}")),
        }
    }

    #[func]
    pub fn is_halted(&self) -> bool {
        self.halted
    }

    #[func]
    pub fn is_remote(&self) -> bool {
        matches!(self.backend, Backend::Remote { .. })
    }

    #[func]
    pub fn last_error(&self) -> GString {
        GString::from(&self.last_error)
    }

    /// Reset simulation (local or remote) and clear halted fault state.
    #[func]
    pub fn reset(&mut self) -> bool {
        match &mut self.backend {
            Backend::Uninitialized => self.fail("MovaraBridge is not initialized"),
            Backend::Local { sim, config } => {
                let cfg = *config;
                match Simulation::new_standard_intersection(cfg) {
                    Ok(fresh) => {
                        **sim = fresh;
                        self.halted = false;
                        self.last_error.clear();
                        true
                    }
                    Err(err) => self.fail(err.to_string()),
                }
            }
            Backend::OpenDrive {
                session,
                inspection,
                flow_config,
                seed,
                ..
            } => {
                let traffic = session.traffic();
                let net = traffic.network().clone();
                let preset = traffic.traffic_model();
                let params = traffic.traffic_model_params();
                let config = TrafficFlowConfig {
                    traffic_model: preset,
                    pedestrian_model: traffic.pedestrian_model(),
                    heterogeneity: traffic.traffic_heterogeneity(),
                    ..*flow_config
                };
                match OpenWorldTraffic::new(net, config, *seed).and_then(|mut fresh| {
                    fresh.set_traffic_model_with_params(preset, params)?;
                    if preset == TrafficModelPreset::MovaraNative {
                        fresh.set_native_config(None, traffic.native_config(None)?)?;
                    }
                    fresh.refresh_initial_traffic_speeds()?;
                    Ok(fresh)
                }) {
                    Ok(fresh) => {
                        **session = OpenDriveSession::new(fresh);
                        *inspection = Default::default();
                        self.halted = false;
                        self.last_error.clear();
                        true
                    }
                    Err(err) => self.fail(err.to_string()),
                }
            }
            Backend::Remote { .. } => match self.remote_request(&ClientMessage::Reset) {
                Some(ServerMessage::Snapshot { .. }) => {
                    self.halted = false;
                    self.last_error.clear();
                    true
                }
                Some(other) => self.fail(format!("unexpected reset response: {other:?}")),
                None => false,
            },
        }
    }

    /// Advance one fixed logic step and return `StepResult` JSON (empty on error).
    #[func]
    pub fn step(&mut self) -> GString {
        self.step_internal(None)
    }

    /// Advance one step with explicit `dt`.
    #[func]
    pub fn step_with_dt(&mut self, dt: f64) -> GString {
        self.step_internal(Some(dt))
    }

    #[func]
    pub fn register_scenario_events_json(&mut self, events_json: GString) -> GString {
        let events: Vec<movara_core::ScenarioEvent> =
            match serde_json::from_str(&events_json.to_string()) {
                Ok(events) => events,
                Err(err) => {
                    self.fail_non_fatal(err.to_string());
                    return GString::from(
                        &serde_json::json!({ "error": self.last_error }).to_string(),
                    );
                }
            };
        let count = events.len();
        if self.submit_command_internal(Command::RegisterScenarioEvents { events }) {
            GString::from(&serde_json::json!({ "registered": count }).to_string())
        } else {
            GString::from(&serde_json::json!({ "error": self.last_error }).to_string())
        }
    }

    #[func]
    pub fn trigger_scenario_event_now(&mut self, event_id: GString) -> bool {
        self.submit_command_internal(Command::TriggerScenarioEventNow {
            event_id: event_id.to_string(),
        })
    }

    #[func]
    pub fn cancel_scenario_event(&mut self, event_id: GString) -> bool {
        self.submit_command_internal(Command::CancelScenarioEvent {
            event_id: event_id.to_string(),
        })
    }

    #[func]
    pub fn get_ego_entity_id(&self) -> i64 {
        match &self.backend {
            Backend::Uninitialized => -1,
            Backend::Local { sim, .. } => sim.ego_entity_id().map_or(-1, |id| id.0 as i64),
            Backend::OpenDrive { session, .. } => {
                session.ego_entity_id().map_or(-1, |id| id.0 as i64)
            }
            Backend::Remote { ego_entity_id, .. } => ego_entity_id.map_or(-1, |id| id.0 as i64),
        }
    }

    #[func]
    pub fn get_map_json(&mut self) -> GString {
        match &mut self.backend {
            Backend::Uninitialized => self.fail_string("MovaraBridge is not initialized"),
            Backend::Local { sim, .. } => match serde_json::to_string(sim.map()) {
                Ok(json) => GString::from(&json),
                Err(err) => self.fail_string(err.to_string()),
            },
            Backend::OpenDrive { .. } => GString::from("{}"),
            Backend::Remote { .. } => match self.remote_request(&ClientMessage::GetMap) {
                Some(ServerMessage::Map { map }) => match serde_json::to_string(&map) {
                    Ok(json) => GString::from(&json),
                    Err(err) => self.fail_string(err.to_string()),
                },
                Some(ServerMessage::OpenDriveMap { network }) => {
                    match serde_json::to_string(&network) {
                        Ok(json) => GString::from(&json),
                        Err(err) => self.fail_string(err.to_string()),
                    }
                }
                Some(other) => self.fail_string(format!("unexpected map response: {other:?}")),
                None => GString::new(),
            },
        }
    }

    #[func]
    pub fn get_snapshot_json(&mut self) -> GString {
        let snapshot = match &mut self.backend {
            Backend::Uninitialized => return self.fail_string("MovaraBridge is not initialized"),
            Backend::Local { sim, .. } => sim.snapshot(),
            Backend::OpenDrive { session, .. } => session.snapshot(),
            Backend::Remote { .. } => match self.remote_request(&ClientMessage::GetSnapshot) {
                Some(ServerMessage::Snapshot { snapshot }) => snapshot,
                Some(other) => {
                    return self.fail_string(format!("unexpected snapshot response: {other:?}"));
                }
                None => return GString::new(),
            },
        };
        match serde_json::to_string(&snapshot) {
            Ok(json) => GString::from(&json),
            Err(err) => self.fail_string(err.to_string()),
        }
    }

    #[func]
    pub fn set_ego_control_mode(&mut self, entity_id: i64, mode: GString) -> bool {
        if entity_id < 0 {
            return self.fail(format!("invalid entity_id {entity_id}"));
        }
        let parsed = match mode.to_string().as_str() {
            "CoreRuleCruise" => ControlMode::CoreRuleCruise,
            "ExternalPhysics" => ControlMode::ExternalPhysics,
            "ExternalControl" => ControlMode::ExternalControl,
            other => return self.fail(format!("unknown control mode `{other}`")),
        };
        self.submit_command_internal(Command::SetEgoControlMode {
            entity_id: EntityId(entity_id as u64),
            mode: parsed,
        })
    }

    #[func]
    pub fn trigger_pedestrian_jaywalk(
        &mut self,
        entity_id: i64,
        target_x: f64,
        target_y: f64,
        speed: f64,
    ) -> bool {
        if entity_id < 0 {
            return self.fail(format!("invalid entity_id {entity_id}"));
        }
        self.submit_command_internal(Command::TriggerPedestrianJaywalk {
            entity_id: EntityId(entity_id as u64),
            target: Vec2::new(target_x, target_y),
            speed,
        })
    }

    #[func]
    pub fn clear_contact(&mut self, entity_id: i64) -> bool {
        if entity_id < 0 {
            return self.fail(format!("invalid entity_id {entity_id}"));
        }
        self.submit_command_internal(Command::ClearContact {
            entity_id: EntityId(entity_id as u64),
        })
    }

    #[func]
    pub fn set_signal_controller(&mut self, config_json: GString) -> bool {
        match serde_json::from_str(&config_json.to_string()) {
            Ok(config) => self.submit_command_internal(Command::SetSignalController { config }),
            Err(err) => self.fail_non_fatal(err.to_string()),
        }
    }

    #[func]
    pub fn set_junction_signal(
        &mut self,
        junction_id: i64,
        timing_json: GString,
        override_mode: GString,
    ) -> bool {
        let Ok(junction_id) = u64::try_from(junction_id) else {
            return self.fail_non_fatal("junction_id must be non-negative");
        };
        let timing = match serde_json::from_str(&timing_json.to_string()) {
            Ok(timing) => timing,
            Err(err) => return self.fail_non_fatal(err.to_string()),
        };
        let override_mode = match serde_json::from_value::<JunctionSignalOverride>(
            serde_json::Value::String(override_mode.to_string()),
        ) {
            Ok(mode) => mode,
            Err(err) => return self.fail_non_fatal(err.to_string()),
        };
        self.submit_command_internal(Command::SetJunctionSignal {
            junction_id,
            timing,
            override_mode,
        })
    }

    #[func]
    pub fn advance_junction_signal_phase(&mut self, junction_id: i64) -> bool {
        let Ok(junction_id) = u64::try_from(junction_id) else {
            return self.fail_non_fatal("junction_id must be non-negative");
        };
        self.submit_command_internal(Command::AdvanceJunctionSignalPhase { junction_id })
    }

    #[func]
    pub fn set_signal_override(&mut self, group: GString, color: GString) -> bool {
        let parsed_group = match group.to_string().as_str() {
            "NorthSouth" => SignalGroup::NorthSouth,
            "EastWest" => SignalGroup::EastWest,
            other => return self.fail(format!("unknown signal group `{other}`")),
        };
        let parsed_color = match color.to_string().as_str() {
            "" => None,
            "Green" => Some(SignalColor::Green),
            "Yellow" => Some(SignalColor::Yellow),
            "Red" => Some(SignalColor::Red),
            other => return self.fail(format!("unknown signal color `{other}`")),
        };
        self.submit_command_internal(Command::SetSignalOverride {
            group: parsed_group,
            color: parsed_color,
        })
    }

    /// Set weather and sun presets for the current world, including Sandstorm and Night.
    #[func]
    pub fn set_environment_preset(&mut self, weather: GString, sun: GString) -> bool {
        self.apply_environment(EnvironmentState::from_presets(
            &weather.to_string(),
            &sun.to_string(),
        ))
    }

    /// Sandstorm derives ground sand coverage from the supplied precipitation intensity.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub fn set_environment_params(
        &mut self,
        sun_elev: f64,
        sun_azim: f64,
        weather: GString,
        precip_intensity: f64,
        fog_visibility_m: f64,
        cloud_cover: f64,
        road_wetness: f64,
        snow_cover: f64,
    ) -> bool {
        let state = Precipitation::from_weather(&weather.to_string(), precip_intensity).and_then(
            |precipitation| {
                EnvironmentState::from_params(
                    sun_elev,
                    sun_azim,
                    precipitation,
                    fog_visibility_m,
                    cloud_cover,
                    road_wetness,
                    snow_cover,
                )
            },
        );
        self.apply_environment(state)
    }

    /// Returns the new hazard ID, or -1 on error.
    #[func]
    pub fn spawn_hazard_ahead_of_ego(&mut self, kind: GString, distance_m: f64) -> i64 {
        let kind = match kind.to_string().parse::<HazardKind>() {
            Ok(kind) => kind,
            Err(err) => return self.hazard_id_or_error(Err(err)),
        };
        if !distance_m.is_finite() || distance_m <= 2.0 {
            self.fail_non_fatal("distance_m must be finite and exceed 2 m");
            return -1;
        }
        let result = match &mut self.backend {
            Backend::Local { sim, .. } => sim.spawn_hazard_ahead_of_ego(kind, distance_m),
            Backend::OpenDrive { session, .. } => {
                session.spawn_hazard_ahead_of_ego(kind, distance_m)
            }
            Backend::Remote { .. } => {
                return self
                    .remote_hazard_id(&ClientMessage::SpawnHazardAheadOfEgo { kind, distance_m });
            }
            Backend::Uninitialized => {
                self.fail_non_fatal("MovaraBridge is not initialized");
                return -1;
            }
        };
        self.hazard_id_or_error(result)
    }

    /// Place a hazard at a Godot position with yaw in radians about the up axis.
    #[func]
    pub fn spawn_hazard_at_godot_pos(&mut self, kind: GString, pos: Vector3, yaw: f64) -> i64 {
        let kind = match kind.to_string().parse::<HazardKind>() {
            Ok(kind) => kind,
            Err(err) => return self.hazard_id_or_error(Err(err)),
        };
        let pos = GodotVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
        let position = match self.coord.godot_pos_to_core(pos) {
            Ok(position) => position,
            Err(err) => return self.hazard_id_or_error(Err(err)),
        };
        if !yaw.is_finite() {
            self.fail_non_fatal("hazard yaw must be finite");
            return -1;
        }
        let result = match &mut self.backend {
            Backend::Local { sim, .. } => sim.spawn_road_hazard(kind, position, yaw),
            Backend::OpenDrive { session, .. } => session.spawn_road_hazard(kind, position, yaw),
            Backend::Remote { .. } => {
                return self.remote_hazard_id(&ClientMessage::SpawnHazard {
                    kind,
                    position,
                    yaw,
                });
            }
            Backend::Uninitialized => {
                self.fail_non_fatal("MovaraBridge is not initialized");
                return -1;
            }
        };
        self.hazard_id_or_error(result)
    }

    #[func]
    pub fn clear_hazards(&mut self) -> bool {
        match &mut self.backend {
            Backend::Local { sim, .. } => sim.clear_road_hazards(),
            Backend::OpenDrive { session, .. } => {
                session.clear_road_hazards();
            }
            Backend::Remote { .. } => return self.remote_mutation(&ClientMessage::ClearHazards),
            Backend::Uninitialized => {
                return self.fail_non_fatal("MovaraBridge is not initialized");
            }
        }
        true
    }

    /// Query local road grip at a Godot world position. Uses dry grip without an in-process world.
    #[func]
    pub fn get_friction_at_godot_pos(&self, pos: Vector3) -> f64 {
        let position = GodotVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
        let Ok(position) = self.coord.godot_pos_to_core(position) else {
            godot_warn!("[MovaraBridge] invalid road grip query position");
            return 1.0;
        };
        match &self.backend {
            Backend::Local { sim, .. } => sim.effective_friction_at(position),
            Backend::OpenDrive { session, .. } => session.traffic().effective_friction_at(position),
            _ => 1.0,
        }
    }

    /// Single authoritative Z-up -> Y-up position conversion for Godot nodes.
    #[func]
    pub fn core_pos_to_godot(&mut self, x: f64, y: f64, z: f64) -> Vector3 {
        match self.coord.core_pos_to_godot(Vec3::new(x, y, z)) {
            Ok(v) => Vector3::new(v.x as f32, v.y as f32, v.z as f32),
            Err(err) => {
                self.fail(err.to_string());
                Vector3::ZERO
            }
        }
    }

    /// Single authoritative Z-up -> Y-up rotation conversion for Godot nodes.
    #[func]
    pub fn core_quat_to_godot(&mut self, yaw: f64, pitch: f64, roll: f64) -> Quaternion {
        let q = Quat::from_euler_zyx(yaw, pitch, roll);
        match self.coord.core_quat_to_godot(q) {
            Ok(gq) => Quaternion::new(gq.x as f32, gq.y as f32, gq.z as f32, gq.w as f32),
            Err(err) => {
                self.fail(err.to_string());
                Quaternion::IDENTITY
            }
        }
    }

    /// Convert Godot Y-up Jolt vehicle state through `CoordTransform` and submit `SyncExternalPose`.
    #[func]
    pub fn sync_ego_godot_pose(
        &mut self,
        entity_id: i64,
        pos: Vector3,
        rot: Quaternion,
        lin_vel: Vector3,
        ang_vel: Vector3,
    ) -> bool {
        if entity_id < 0 {
            return self.fail(format!("invalid entity_id {entity_id}"));
        }
        let core_pos = match self.coord.godot_pos_to_core(GodotVec3::new(
            f64::from(pos.x),
            f64::from(pos.y),
            f64::from(pos.z),
        )) {
            Ok(v) => v,
            Err(err) => return self.fail(err.to_string()),
        };
        let core_quat = match self.coord.godot_quat_to_core(GodotQuat::new(
            f64::from(rot.x),
            f64::from(rot.y),
            f64::from(rot.z),
            f64::from(rot.w),
        )) {
            Ok(q) => q,
            Err(err) => return self.fail(err.to_string()),
        };
        let (yaw, pitch, roll) = core_quat.to_euler_zyx();
        let core_vel = match self.coord.godot_vec_to_core(GodotVec3::new(
            f64::from(lin_vel.x),
            f64::from(lin_vel.y),
            f64::from(lin_vel.z),
        )) {
            Ok(v) => v,
            Err(err) => return self.fail(err.to_string()),
        };
        let core_ang = match self.coord.godot_vec_to_core(GodotVec3::new(
            f64::from(ang_vel.x),
            f64::from(ang_vel.y),
            f64::from(ang_vel.z),
        )) {
            Ok(v) => v,
            Err(err) => return self.fail(err.to_string()),
        };
        self.submit_command_internal(Command::SyncExternalPose {
            entity_id: EntityId(entity_id as u64),
            pose: Pose3 {
                position: core_pos,
                yaw,
                pitch,
                roll,
            },
            linear_velocity: core_vel,
            angular_velocity: core_ang,
        })
    }
}
