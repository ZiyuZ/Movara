//! PyO3 native extension module (`movara._native`) wrapping `movara-core`.
//!
//! Error mapping (hard-abort semantics):
//! - Input/parameter/range errors (`InvalidDt`, `NonFiniteValue`, `InvalidParameter`,
//!   `ControlOutOfRange`, `InvalidEntityKind`) -> Python `ValueError`
//! - State/world errors (`EntityNotFound`, `InvalidStateTransition`, `InitialOverlap`,
//!   `MapValidation`) -> Python `RuntimeError`

use std::path::Path;

use movara_core::traffic_model::TrafficModelParams;
use movara_core::{
    Command, ControlMode, CoreError, EntityId, EntityKind, EnvironmentState, HazardKind,
    MotionStatus, OpenWorldTraffic, Precipitation, Simulation, SimulationConfig, TrafficFlowConfig,
    Vec2, Vec3,
};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

/// Number of `f64` columns exported per entity in [`NativeSimulation::snapshot_bytes`].
///
/// Column order:
/// 0: id, 1: kind (0=Ego, 1=Background, 2=Pedestrian, 3=Cyclist),
/// 2: control_mode (0=CoreRuleCruise, 1=ExternalPhysics, 2=ExternalControl),
/// 3: motion_status (0=Active, 1=AccidentStopped),
/// 4: x, 5: y, 6: z, 7: yaw,
/// 8: vx, 9: vy, 10: vz, 11: wz,
/// 12: ax, 13: ay, 14: speed
pub const ENTITY_STATE_STRIDE: usize = 15;

/// Convert a [`CoreError`] to a standard Python exception (`ValueError` or `RuntimeError`).
fn core_error_to_py(err: CoreError) -> PyErr {
    match err {
        CoreError::InvalidDt { .. }
        | CoreError::NonFiniteValue { .. }
        | CoreError::InvalidParameter { .. }
        | CoreError::ControlOutOfRange { .. }
        | CoreError::InvalidEntityKind { .. } => PyValueError::new_err(err.to_string()),
        CoreError::EntityNotFound { .. }
        | CoreError::InvalidStateTransition { .. }
        | CoreError::InitialOverlap { .. }
        | CoreError::MapValidation { .. } => PyRuntimeError::new_err(err.to_string()),
    }
}

fn json_error_to_py(err: serde_json::Error) -> PyErr {
    PyRuntimeError::new_err(err.to_string())
}

fn encode_entities<'py>(
    py: Python<'py>,
    entities: Vec<movara_core::EntitySnapshot>,
) -> (usize, Bound<'py, PyBytes>) {
    let count = entities.len();
    let mut bytes = Vec::with_capacity(count * ENTITY_STATE_STRIDE * size_of::<f64>());
    for entity in entities {
        let kind = match entity.kind {
            EntityKind::EgoVehicle => 0.0,
            EntityKind::BackgroundVehicle => 1.0,
            EntityKind::Pedestrian => 2.0,
            EntityKind::Cyclist => 3.0,
        };
        let control_mode = match entity.control_mode {
            ControlMode::CoreRuleCruise => 0.0,
            ControlMode::ExternalPhysics => 1.0,
            ControlMode::ExternalControl => 2.0,
        };
        let status = match entity.motion_status {
            MotionStatus::Active => 0.0,
            MotionStatus::AccidentStopped { .. } => 1.0,
        };
        let pos = entity.pose.position;
        let vel = entity.linear_velocity;
        let acc = entity.acceleration;
        let row: [f64; ENTITY_STATE_STRIDE] = [
            entity.id.0 as f64,
            kind,
            control_mode,
            status,
            pos.x,
            pos.y,
            pos.z,
            entity.pose.yaw,
            vel.x,
            vel.y,
            vel.z,
            entity.angular_velocity.z,
            acc.x,
            acc.y,
            entity.speed,
        ];
        for value in row {
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    (count, PyBytes::new(py, &bytes))
}

/// In-process single-world Movara simulation exposed to Python.
#[pyclass]
pub struct NativeSimulation {
    sim: Simulation,
}

impl NativeSimulation {
    fn submit(&mut self, command: Command) -> PyResult<String> {
        let result = self.sim.submit_command(command).map_err(core_error_to_py)?;
        serde_json::to_string(&result).map_err(json_error_to_py)
    }
}

#[pymethods]
impl NativeSimulation {
    pub fn register_scenario_events_json(&mut self, events_json: &str) -> PyResult<usize> {
        let events: Vec<movara_core::ScenarioEvent> =
            serde_json::from_str(events_json).map_err(json_error_to_py)?;
        let count = events.len();
        self.sim
            .submit_command(Command::RegisterScenarioEvents { events })
            .map_err(core_error_to_py)?;
        Ok(count)
    }

    pub fn trigger_scenario_event_now(&mut self, event_id: &str) -> PyResult<()> {
        self.sim
            .submit_command(Command::TriggerScenarioEventNow {
                event_id: event_id.to_owned(),
            })
            .map_err(core_error_to_py)?;
        Ok(())
    }

    pub fn cancel_scenario_event(&mut self, event_id: &str) -> PyResult<()> {
        self.sim
            .submit_command(Command::CancelScenarioEvent {
                event_id: event_id.to_owned(),
            })
            .map_err(core_error_to_py)?;
        Ok(())
    }

    pub fn trigger_sudden_cross(&mut self) -> bool {
        self.sim.trigger_sudden_cross()
    }

    /// Construct the built-in Phase 0 standard 4-way intersection scenario.
    #[new]
    #[pyo3(signature = (dt=0.02, seed=42))]
    pub fn new(dt: f64, seed: u64) -> PyResult<Self> {
        let config = SimulationConfig {
            dt,
            seed,
            ..SimulationConfig::default()
        };
        let sim = Simulation::new_standard_intersection(config).map_err(core_error_to_py)?;
        Ok(Self { sim })
    }

    /// Construct an empty world on the built-in 4-way intersection.
    #[staticmethod]
    #[pyo3(signature = (dt=0.02, seed=42))]
    pub fn new_empty(dt: f64, seed: u64) -> PyResult<Self> {
        let config = SimulationConfig {
            dt,
            seed,
            ..SimulationConfig::default()
        };
        let sim = Simulation::new_empty(config).map_err(core_error_to_py)?;
        Ok(Self { sim })
    }

    pub fn tick(&self) -> u64 {
        self.sim.tick()
    }

    pub fn sim_time(&self) -> f64 {
        self.sim.sim_time()
    }

    pub fn state_version(&self) -> u64 {
        self.sim.state_version()
    }

    pub fn ego_entity_id(&self) -> Option<u64> {
        self.sim.ego_entity_id().map(|id| id.0)
    }

    /// Advance one fixed logic step, releasing the GIL during Rust execution.
    /// Returns serialized `StepResult` JSON.
    pub fn step(&mut self, py: Python<'_>) -> PyResult<String> {
        let result = py.detach(|| self.sim.step()).map_err(core_error_to_py)?;
        serde_json::to_string(&result).map_err(json_error_to_py)
    }

    /// Advance one logic step with explicit `dt`, releasing the GIL.
    pub fn step_with_dt(&mut self, py: Python<'_>, dt: f64) -> PyResult<String> {
        let result = py
            .detach(|| self.sim.step_with_dt(dt))
            .map_err(core_error_to_py)?;
        serde_json::to_string(&result).map_err(json_error_to_py)
    }

    /// Advance `steps` fixed steps in Rust with GIL released; returns resulting `tick`.
    pub fn step_n(&mut self, py: Python<'_>, steps: usize) -> PyResult<u64> {
        py.detach(|| {
            for _ in 0..steps {
                self.sim.step()?;
            }
            Ok(self.sim.tick())
        })
        .map_err(core_error_to_py)
    }

    /// Submit a JSON-serialized `movara_core::Command` and return `CommandResult` JSON.
    pub fn submit_command_json(&mut self, command_json: &str) -> PyResult<String> {
        let command = serde_json::from_str(command_json)
            .map_err(|err| PyValueError::new_err(err.to_string()))?;
        self.submit(command)
    }

    /// Convenience method: trigger pedestrian jaywalking stimulus.
    pub fn trigger_pedestrian_jaywalk(
        &mut self,
        entity_id: u64,
        target_x: f64,
        target_y: f64,
        speed: f64,
    ) -> PyResult<String> {
        self.submit(Command::TriggerPedestrianJaywalk {
            entity_id: EntityId(entity_id),
            target: Vec2::new(target_x, target_y),
            speed,
        })
    }

    /// Convenience method: switch ego control mode (`CoreRuleCruise`, `ExternalPhysics`, `ExternalControl`).
    pub fn set_ego_control_mode(&mut self, entity_id: u64, mode: &str) -> PyResult<String> {
        let mode = match mode {
            "CoreRuleCruise" => ControlMode::CoreRuleCruise,
            "ExternalPhysics" => ControlMode::ExternalPhysics,
            "ExternalControl" => ControlMode::ExternalControl,
            _ => {
                return Err(PyValueError::new_err(format!(
                    "unknown control mode: {mode}"
                )));
            }
        };
        self.submit(Command::SetEgoControlMode {
            entity_id: EntityId(entity_id),
            mode,
        })
    }

    /// Convenience method: clear contact involving `entity_id`.
    pub fn clear_contact(&mut self, entity_id: u64) -> PyResult<String> {
        self.submit(Command::ClearContact {
            entity_id: EntityId(entity_id),
        })
    }

    /// Set weather and sun presets, including Sandstorm and Night.
    pub fn set_environment_preset(&mut self, weather: &str, sun: &str) -> PyResult<()> {
        let state = EnvironmentState::from_presets(weather, sun).map_err(core_error_to_py)?;
        self.sim.set_environment(state).map_err(core_error_to_py)
    }

    /// Sandstorm derives ground sand coverage from the supplied precipitation intensity.
    #[allow(clippy::too_many_arguments)]
    pub fn set_environment_params(
        &mut self,
        sun_elevation_deg: f64,
        sun_azimuth_deg: f64,
        weather: &str,
        precip_intensity: f64,
        fog_visibility_m: f64,
        cloud_cover: f64,
        road_wetness: f64,
        snow_cover: f64,
    ) -> PyResult<()> {
        let precipitation =
            Precipitation::from_weather(weather, precip_intensity).map_err(core_error_to_py)?;
        let state = EnvironmentState::from_params(
            sun_elevation_deg,
            sun_azimuth_deg,
            precipitation,
            fog_visibility_m,
            cloud_cover,
            road_wetness,
            snow_cover,
        )
        .map_err(core_error_to_py)?;
        self.sim.set_environment(state).map_err(core_error_to_py)
    }

    pub fn spawn_hazard(&mut self, kind: &str, x: f64, y: f64, z: f64, yaw: f64) -> PyResult<u64> {
        let kind = kind.parse::<HazardKind>().map_err(core_error_to_py)?;
        self.sim
            .spawn_road_hazard(kind, Vec3::new(x, y, z), yaw)
            .map_err(core_error_to_py)
    }

    pub fn clear_hazards(&mut self) -> PyResult<()> {
        self.sim.clear_road_hazards();
        Ok(())
    }

    /// Return the static built-in intersection map as JSON.
    pub fn map_json(&self) -> PyResult<String> {
        serde_json::to_string(self.sim.map()).map_err(json_error_to_py)
    }

    pub fn set_signal_controller(&mut self, config_json: &str) -> PyResult<()> {
        let config = serde_json::from_str(config_json).map_err(json_error_to_py)?;
        self.sim
            .set_signal_controller(config)
            .map(|_| ())
            .map_err(core_error_to_py)
    }

    pub fn set_junction_signal(
        &mut self,
        junction_id: u64,
        timing_json: &str,
        override_mode: &str,
    ) -> PyResult<()> {
        let timing = serde_json::from_str(timing_json).map_err(json_error_to_py)?;
        let override_mode =
            serde_json::from_value(serde_json::Value::String(override_mode.to_owned()))
                .map_err(json_error_to_py)?;
        self.sim
            .set_junction_signal(junction_id, timing, override_mode)
            .map(|_| ())
            .map_err(core_error_to_py)
    }

    pub fn advance_junction_signal_phase(&mut self, junction_id: u64) -> PyResult<()> {
        self.sim
            .advance_junction_signal_phase(junction_id)
            .map(|_| ())
            .map_err(core_error_to_py)
    }

    /// Return the committed `WorldSnapshot` as JSON.
    pub fn snapshot_json(&self) -> PyResult<String> {
        serde_json::to_string(&self.sim.snapshot()).map_err(json_error_to_py)
    }

    /// Pack all entities into a contiguous native-endian `f64` byte buffer of shape `(N, 15)`.
    /// Python converts this directly into a C-contiguous NumPy `float64` array.
    pub fn snapshot_bytes<'py>(&self, py: Python<'py>) -> (usize, Bound<'py, PyBytes>) {
        encode_entities(py, self.sim.snapshot().entities)
    }
}

/// In-process OpenDRIVE traffic simulation exposed to Python.
#[pyclass(module = "movara._native")]
pub struct NativeOpenWorldTraffic {
    traffic: OpenWorldTraffic,
}

#[pymethods]
impl NativeOpenWorldTraffic {
    pub fn register_scenario_events_json(&mut self, events_json: &str) -> PyResult<usize> {
        let events: Vec<movara_core::ScenarioEvent> =
            serde_json::from_str(events_json).map_err(json_error_to_py)?;
        let count = events.len();
        self.traffic
            .submit_scenario_command(Command::RegisterScenarioEvents { events })
            .map_err(core_error_to_py)?;
        Ok(count)
    }

    pub fn trigger_scenario_event_now(&mut self, event_id: &str) -> PyResult<()> {
        self.traffic
            .submit_scenario_command(Command::TriggerScenarioEventNow {
                event_id: event_id.to_owned(),
            })
            .map_err(core_error_to_py)
    }

    pub fn cancel_scenario_event(&mut self, event_id: &str) -> PyResult<()> {
        self.traffic
            .submit_scenario_command(Command::CancelScenarioEvent {
                event_id: event_id.to_owned(),
            })
            .map_err(core_error_to_py)
    }

    #[new]
    #[pyo3(signature = (xodr_path, target_vehicle_count=24, seed=42, target_pedestrian_count=None, pedestrian_model="MovaraNative", cruise_speed_mps=None, heterogeneity=None))]
    pub fn new(
        xodr_path: &str,
        target_vehicle_count: usize,
        seed: u64,
        target_pedestrian_count: Option<usize>,
        pedestrian_model: &str,
        cruise_speed_mps: Option<f64>,
        heterogeneity: Option<f64>,
    ) -> PyResult<Self> {
        let network = movara_scene::load_network(Path::new(xodr_path)).map_err(core_error_to_py)?;
        let defaults = TrafficFlowConfig::default();
        let config = TrafficFlowConfig {
            cruise_speed_mps: cruise_speed_mps.unwrap_or(defaults.cruise_speed_mps),
            heterogeneity: heterogeneity.unwrap_or(defaults.heterogeneity),
            target_vehicle_count,
            target_pedestrian_count,
            pedestrian_model: pedestrian_model.parse().map_err(core_error_to_py)?,
            ..defaults
        };
        let traffic = OpenWorldTraffic::new(network, config, seed).map_err(core_error_to_py)?;
        Ok(Self { traffic })
    }

    pub fn set_signal_controller(&mut self, config_json: &str) -> PyResult<()> {
        let config = serde_json::from_str(config_json).map_err(json_error_to_py)?;
        self.traffic
            .set_signal_controller(config)
            .map_err(core_error_to_py)
    }

    pub fn set_junction_signal(
        &mut self,
        junction_id: u64,
        timing_json: &str,
        override_mode: &str,
    ) -> PyResult<()> {
        let timing = serde_json::from_str(timing_json).map_err(json_error_to_py)?;
        let override_mode =
            serde_json::from_value(serde_json::Value::String(override_mode.to_owned()))
                .map_err(json_error_to_py)?;
        self.traffic
            .set_junction_signal(junction_id, timing, override_mode)
            .map_err(core_error_to_py)
    }

    pub fn advance_junction_signal_phase(&mut self, junction_id: u64) -> PyResult<()> {
        self.traffic
            .advance_junction_signal_phase(junction_id)
            .map_err(core_error_to_py)
    }

    pub fn signal_snapshot_json(&self) -> PyResult<String> {
        serde_json::to_string(&serde_json::json!({
            "signals": self.traffic.signal_snapshot(),
            "junction_signals": self.traffic.junction_signals(),
            "signal_controller": self.traffic.signal_controller_config(),
        }))
        .map_err(json_error_to_py)
    }

    pub fn set_pedestrian_model(&mut self, model: &str) -> PyResult<()> {
        let value = model.parse().map_err(core_error_to_py)?;
        self.traffic.set_pedestrian_model(value);
        Ok(())
    }

    #[getter]
    pub fn pedestrian_model(&self) -> &'static str {
        self.traffic.pedestrian_model().as_str()
    }

    pub fn pedestrian_occluder(
        &self,
        vehicle_id: u64,
        pedestrian_id: u64,
    ) -> PyResult<Option<u64>> {
        self.traffic
            .pedestrian_occluder_by_id(vehicle_id, pedestrian_id)
            .map_err(core_error_to_py)
    }

    /// Set the OpenDRIVE car-following model by its PascalCase preset name
    /// (Idm, IdmStandard, IdmCautious, IdmAggressive, Krauss, Gipps, CarlaTm, or MovaraNative).
    pub fn set_traffic_model(&mut self, preset: &str) -> PyResult<()> {
        self.traffic
            .set_traffic_model(preset.parse().map_err(core_error_to_py)?);
        self.traffic
            .refresh_initial_traffic_speeds()
            .map_err(core_error_to_py)
    }

    #[pyo3(signature = (config_json, vehicle_id=None))]
    pub fn set_native_config(
        &mut self,
        config_json: &str,
        vehicle_id: Option<u64>,
    ) -> PyResult<()> {
        let config: movara_core::NativeConfig = serde_json::from_str(config_json)
            .map_err(|err| PyValueError::new_err(err.to_string()))?;
        self.traffic
            .set_native_config(vehicle_id, config)
            .map_err(core_error_to_py)
    }

    #[pyo3(signature = (vehicle_id=None))]
    pub fn native_config_json(&self, vehicle_id: Option<u64>) -> PyResult<String> {
        let config = self
            .traffic
            .native_config(vehicle_id)
            .map_err(core_error_to_py)?;
        serde_json::to_string(&config).map_err(json_error_to_py)
    }

    pub fn native_observations_json(&self, vehicle_id: u64) -> PyResult<String> {
        let observations = self
            .traffic
            .native_observations(vehicle_id)
            .map_err(core_error_to_py)?;
        serde_json::to_string(&observations).map_err(json_error_to_py)
    }

    pub fn native_impacts_json(&self) -> PyResult<String> {
        serde_json::to_string(self.traffic.native_impacts()).map_err(json_error_to_py)
    }

    pub fn set_tm_settings(&mut self, vehicle_id: u64, settings_json: &str) -> PyResult<()> {
        let settings = serde_json::from_str(settings_json).map_err(json_error_to_py)?;
        self.traffic
            .set_tm_settings(vehicle_id, settings)
            .map_err(core_error_to_py)
    }

    pub fn set_tm_route(&mut self, vehicle_id: u64, lane_indices: Vec<usize>) -> PyResult<()> {
        self.traffic
            .set_tm_route(vehicle_id, &lane_indices)
            .map_err(core_error_to_py)
    }

    pub fn try_enter_vehicle(&mut self, lane_index: usize) -> PyResult<Option<u64>> {
        self.traffic
            .try_enter_vehicle(lane_index)
            .map_err(core_error_to_py)
    }

    pub fn traffic_lanes_json(&self) -> PyResult<String> {
        let network = self.traffic.network();
        let lanes = network
            .driving_lanes
            .iter()
            .map(|lane| {
                serde_json::json!({
                    "index": lane.index,
                    "key": lane.key,
                    "junction_id": lane.junction_id,
                    "bicycle_only": lane.bicycle_only,
                    "motor_entry": network.is_motor_entry(lane.index),
                    "length_m": lane.length,
                    "speed_limit_mps":lane.speed_limit,
                    "motor_successors":network.motor_successors(lane).collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        serde_json::to_string(&lanes).map_err(json_error_to_py)
    }

    pub fn traffic_diagnostics_json(&self) -> PyResult<String> {
        let vehicles = self.traffic.vehicles().iter().map(|car| serde_json::json!({
            "vehicle_id": car.id,
            "lane_index": car.lane_index,
            "station_m": car.s_along_lane,
            "speed_mps":car.speed,
            "step":car.longitudinal_step,
            "tm_control":car.tm_control(),
            "tm_junction":car.tm_junction().map(|(id,released)| serde_json::json!({"id":id,"released":released})),
        })).collect::<Vec<_>>();
        serde_json::to_string(&vehicles).map_err(json_error_to_py)
    }

    pub fn tm_state_json(&self, vehicle_id: u64) -> PyResult<String> {
        let car = self
            .traffic
            .tm_vehicle(vehicle_id)
            .map_err(core_error_to_py)?;
        serde_json::to_string(&serde_json::json!({
            "lane_index":car.lane_index,
            "route":car.tm_route().collect::<Vec<_>>(),
            "control":car.tm_control(),
            "junction":car.tm_junction().map(|(id, released)| serde_json::json!({"id": id, "released":released})),
        })).map_err(json_error_to_py)
    }

    pub fn trigger_sudden_cross(&mut self) -> bool {
        self.traffic.trigger_sudden_cross()
    }

    #[pyo3(signature = (model, time_headway_s, min_gap_m, max_accel, comfort_decel, keep_clear, ignore_lights_ratio=None))]
    #[allow(clippy::too_many_arguments)] // Keep the existing Python positional signature.
    pub fn set_traffic_model_params(
        &mut self,
        model: &str,
        time_headway_s: f64,
        min_gap_m: f64,
        max_accel: f64,
        comfort_decel: f64,
        keep_clear: bool,
        ignore_lights_ratio: Option<f64>,
    ) -> PyResult<bool> {
        let preset: movara_core::TrafficModelPreset = model.parse().map_err(core_error_to_py)?;
        let params = TrafficModelParams {
            time_headway_s,
            min_gap_m,
            max_accel,
            comfort_decel,
            keep_clear,
            ignore_lights_ratio: ignore_lights_ratio
                .unwrap_or(preset.default_params().ignore_lights_ratio),
            ..preset.default_params()
        };
        self.traffic
            .set_traffic_model_with_params(preset, params)
            .and_then(|()| self.traffic.refresh_initial_traffic_speeds())
            .map_err(core_error_to_py)?;
        Ok(true)
    }

    pub fn set_traffic_params(&mut self, model: &str, params_json: &str) -> PyResult<()> {
        let preset = model.parse().map_err(core_error_to_py)?;
        let params = serde_json::from_str(params_json).map_err(json_error_to_py)?;
        self.traffic
            .set_traffic_model_with_params(preset, params)
            .and_then(|()| self.traffic.refresh_initial_traffic_speeds())
            .map_err(core_error_to_py)
    }

    pub fn set_traffic_heterogeneity(&mut self, heterogeneity: f64) -> PyResult<()> {
        self.traffic
            .set_traffic_heterogeneity(heterogeneity)
            .and_then(|()| self.traffic.refresh_initial_traffic_speeds())
            .map_err(core_error_to_py)
    }

    /// Sandstorm derives ground sand coverage from the supplied precipitation intensity.
    #[allow(clippy::too_many_arguments)]
    pub fn set_environment_params(
        &mut self,
        sun_elevation_deg: f64,
        sun_azimuth_deg: f64,
        weather: &str,
        precip_intensity: f64,
        fog_visibility_m: f64,
        cloud_cover: f64,
        road_wetness: f64,
        snow_cover: f64,
    ) -> PyResult<()> {
        let precipitation =
            Precipitation::from_weather(weather, precip_intensity).map_err(core_error_to_py)?;
        let state = EnvironmentState::from_params(
            sun_elevation_deg,
            sun_azimuth_deg,
            precipitation,
            fog_visibility_m,
            cloud_cover,
            road_wetness,
            snow_cover,
        )
        .map_err(core_error_to_py)?;
        self.traffic
            .set_environment(state)
            .and_then(|()| self.traffic.refresh_initial_traffic_speeds())
            .map_err(core_error_to_py)
    }

    pub fn spawn_hazard(&mut self, kind: &str, x: f64, y: f64, z: f64, yaw: f64) -> PyResult<u64> {
        let kind = kind.parse::<HazardKind>().map_err(core_error_to_py)?;
        self.traffic
            .spawn_road_hazard(kind, Vec3::new(x, y, z), yaw)
            .map_err(core_error_to_py)
    }

    pub fn clear_hazards(&mut self) -> PyResult<()> {
        self.traffic.clear_road_hazards();
        Ok(())
    }

    pub fn set_environment_preset(&mut self, weather: &str, sun: &str) -> PyResult<()> {
        let state = EnvironmentState::from_presets(weather, sun).map_err(core_error_to_py)?;
        self.traffic
            .set_environment(state)
            .and_then(|()| self.traffic.refresh_initial_traffic_speeds())
            .map_err(core_error_to_py)
    }

    #[getter]
    pub fn traffic_model(&self) -> &'static str {
        self.traffic.traffic_model().as_str()
    }

    #[pyo3(signature = (dt=0.02, actions_json=None))]
    pub fn step(
        &mut self,
        py: Python<'_>,
        dt: f64,
        actions_json: Option<&str>,
    ) -> PyResult<String> {
        let actions: Vec<movara_core::AgentAction> = actions_json
            .map(serde_json::from_str)
            .transpose()
            .map_err(|err| PyValueError::new_err(err.to_string()))?
            .unwrap_or_default();
        let stats = py
            .detach(|| self.traffic.step_with_actions(dt, &actions))
            .map_err(core_error_to_py)?;
        serde_json::to_string(&serde_json::json!({
            "active_count": stats.active_count,
            "spawned_count": stats.spawned_count,
            "despawned_count": stats.despawned_count,
            "events": self.traffic.scenario_events(),
            "impacts": self.traffic.native_impacts(),
        }))
        .map_err(json_error_to_py)
    }

    /// Return all OpenDRIVE road users in ascending entity-ID order.
    pub fn entities_json(&self) -> PyResult<String> {
        serde_json::to_string(&self.traffic.entity_snapshots()).map_err(json_error_to_py)
    }

    pub fn snapshot_bytes<'py>(&self, py: Python<'py>) -> (usize, Bound<'py, PyBytes>) {
        encode_entities(py, self.traffic.entity_snapshots())
    }

    pub fn cyclists_json(&self) -> PyResult<String> {
        serde_json::to_string(self.traffic.cyclists()).map_err(json_error_to_py)
    }

    pub fn vehicles_json(&self) -> PyResult<String> {
        serde_json::to_string(self.traffic.vehicles()).map_err(json_error_to_py)
    }
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("ENTITY_STATE_STRIDE", ENTITY_STATE_STRIDE)?;
    m.add_class::<NativeSimulation>()?;
    m.add_class::<NativeOpenWorldTraffic>()?;
    Ok(())
}
