//! Initial conditions are resolved once, then reused on every reset.
use movara_core::{
    Command, CompiledMap, CoreError, EnvironmentState, RoadHazardSpec, ScenarioEvent, Session,
    SignalControllerConfig, World, WorldConfig,
};
use serde::{Deserialize, Deserializer};
use std::sync::Arc;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScenarioConfig {
    pub seed: Option<u64>,
    pub world: WorldConfig,
    pub signal_controller: Option<SignalControllerConfig>,
    pub events: Vec<ScenarioEvent>,
    #[serde(deserialize_with = "environment")]
    pub environment: EnvironmentState,
    pub hazards: Vec<RoadHazardSpec>,
}

fn environment<'de, D: Deserializer<'de>>(de: D) -> Result<EnvironmentState, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, deny_unknown_fields)]
    enum Input {
        Preset { weather: String, sun: String },
        State(EnvironmentState),
    }
    let state = match Input::deserialize(de)? {
        Input::Preset { weather, sun } => {
            EnvironmentState::from_presets(&weather, &sun).map_err(serde::de::Error::custom)?
        }
        Input::State(state) => state,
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
