//! Initial conditions are resolved once, then reused on every reset.
use movara_core::{
    Command, CompiledMap, CoreError, EnvironmentState, RoadHazardSpec, ScenarioEvent, Session,
    SignalControllerConfig, World, WorldConfig,
};
use serde::{Deserialize, Deserializer};
use std::sync::Arc;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScenarioConfig {
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub seed: Option<u64>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub world: WorldConfig,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable, type = "Partial<import('./SignalControllerConfig').SignalControllerConfig> | null"))]
    pub signal_controller: Option<SignalControllerConfig>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub events: Vec<ScenarioEvent>,
    #[cfg_attr(feature = "ts-export", ts(as = "EnvironmentInput", optional = nullable))]
    #[serde(deserialize_with = "environment")]
    pub environment: EnvironmentState,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub hazards: Vec<RoadHazardSpec>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum EnvironmentInput {
    Preset { weather: String, sun: String },
    State(EnvironmentState),
}

fn environment<'de, D: Deserializer<'de>>(de: D) -> Result<EnvironmentState, D::Error> {
    let state = match EnvironmentInput::deserialize(de)? {
        EnvironmentInput::Preset { weather, sun } => {
            EnvironmentState::from_presets(&weather, &sun).map_err(serde::de::Error::custom)?
        }
        EnvironmentInput::State(state) => state,
    };
    state.validate().map_err(serde::de::Error::custom)?;
    Ok(state)
}

impl ScenarioConfig {
    /// Check all map-independent inputs before binding a listener or seeding a world.
    pub fn validate(&self) -> Result<(), CoreError> {
        self.world.validate()?;
        self.environment.validate()?;
        if let Some(controller) = self.signal_controller {
            controller.validate()?;
        }
        for hazard in &self.hazards {
            hazard.validate()?;
        }
        movara_core::EventEngine::default().register(self.events.clone(), 0.)
    }

    pub(crate) fn start(&self, map: Arc<CompiledMap>) -> Result<Session, CoreError> {
        let mut world = World::from_compiled_map(map, self.world, self.seed.unwrap_or(42))?;
        if !self.events.is_empty() {
            world.submit_scenario_command(Command::RegisterScenarioEvents {
                events: self.events.clone(),
            })?;
        }
        if let Some(controller) = self.signal_controller {
            world.set_signal_controller(controller)?;
        }
        world.set_environment(self.environment)?;
        for spec in &self.hazards {
            world.spawn_road_hazard(spec.kind, spec.position, spec.yaw)?;
        }
        world.refresh_initial_traffic_speeds()?;
        Ok(Session::new(world))
    }
}
