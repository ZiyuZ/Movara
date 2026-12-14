//! Startup inputs written by Python ScenarioConfig.to_json.
use movara_core::{
    Command, CoreError, EnvironmentState, HazardKind, OpenWorldTraffic, Precipitation, RoadNetwork,
    ScenarioEvent, SignalControllerConfig, Simulation, SimulationConfig, TrafficFlowConfig,
    TrafficModelPreset, Vec3,
};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioConfig {
    pub name: Option<String>,
    pub seed: Option<u64>,
    pub dt: Option<f64>,
    pub traffic_model: Option<TrafficModelPreset>,
    pub signal_controller: Option<SignalControllerConfig>,
    #[serde(default)]
    pub events: Vec<ScenarioEvent>,
    environment: Option<EnvironmentSpec>,
    #[serde(default)]
    hazards: Vec<HazardSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnvironmentSpec {
    sun_elevation_deg: f64,
    sun_azimuth_deg: f64,
    weather: String,
    precip_intensity: f64,
    fog_visibility_m: f64,
    cloud_cover: f64,
    road_wetness: f64,
    snow_cover: f64,
}

impl EnvironmentSpec {
    fn state(&self) -> Result<EnvironmentState, CoreError> {
        EnvironmentState::from_params(
            self.sun_elevation_deg,
            self.sun_azimuth_deg,
            Precipitation::from_weather(&self.weather, self.precip_intensity)?,
            self.fog_visibility_m,
            self.cloud_cover,
            self.road_wetness,
            self.snow_cover,
        )
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HazardSpec {
    kind: HazardKind,
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
}

impl HazardSpec {
    fn position(&self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

impl ScenarioConfig {
    pub(crate) fn standard_world(&self, config: SimulationConfig) -> Result<Simulation, CoreError> {
        if self.traffic_model.unwrap_or_default() != TrafficModelPreset::IdmStandard {
            return Err(CoreError::InvalidParameter {
                field: "traffic_model".into(),
                reason: "non-default traffic models require a road network".into(),
            });
        }
        let mut sim = Simulation::new_standard_intersection(config)?;
        if !self.events.is_empty() {
            sim.submit_command(Command::RegisterScenarioEvents {
                events: self.events.clone(),
            })?;
        }
        if let Some(controller) = self.signal_controller {
            sim.set_signal_controller(controller)?;
        }
        if let Some(environment) = &self.environment {
            sim.set_environment(environment.state()?)?;
        }
        for hazard in &self.hazards {
            sim.spawn_road_hazard(hazard.kind, hazard.position(), hazard.yaw)?;
        }
        Ok(sim)
    }

    pub(crate) fn open_world(
        self,
        network: RoadNetwork,
        seed: u64,
    ) -> Result<OpenWorldTraffic, CoreError> {
        let flow = TrafficFlowConfig {
            traffic_model: self.traffic_model.unwrap_or_default(),
            ..Default::default()
        };
        let mut traffic = OpenWorldTraffic::new(network, flow, seed)?;
        if !self.events.is_empty() {
            traffic.submit_scenario_command(Command::RegisterScenarioEvents {
                events: self.events,
            })?;
        }
        if let Some(controller) = self.signal_controller {
            traffic.set_signal_controller(controller)?;
        }
        if let Some(environment) = self.environment {
            traffic.set_environment(environment.state()?)?;
            traffic.refresh_initial_traffic_speeds()?;
        }
        for hazard in self.hazards {
            traffic.spawn_road_hazard(hazard.kind, hazard.position(), hazard.yaw)?;
        }
        Ok(traffic)
    }
}
