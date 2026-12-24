//! Initial conditions are resolved once, then reused on every reset.
use movara_core::{
    Command, CompiledMap, CoreError, EnvironmentState, RoadHazardSpec, ScenarioEvent, Session,
    SignalControllerConfig, World, WorldConfig,
};
use movara_core::{EventAction, JunctionSignalOverride, TargetRole, TargetSelector, Trigger};
use movara_scene::TrafficPlan;
use serde::{Deserialize, Deserializer};
use std::sync::Arc;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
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

    fn start(&self, map: Arc<CompiledMap>) -> Result<World, CoreError> {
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
        Ok(world)
    }
}

/// A session retains exactly one immutable source of initial conditions across resets.
#[derive(serde::Serialize, Deserialize)]
pub(crate) enum InitialState {
    Scenario(Arc<ScenarioConfig>),
    Plan(Box<TrafficPlan>),
}

impl InitialState {
    pub(crate) fn start(&self, map: Arc<CompiledMap>) -> Result<Session, CoreError> {
        let mut world = match self {
            Self::Scenario(config) => config.start(map)?,
            Self::Plan(plan) => start_plan(plan, map)?,
        };
        world.refresh_initial_traffic_speeds()?;
        Ok(Session::new(world))
    }
}

pub(crate) fn start_plan(plan: &TrafficPlan, map: Arc<CompiledMap>) -> Result<World, CoreError> {
    let flows = plan.resolve_flows(map.network())?;
    // Demand time uses milliseconds, including variable-duration lockstep calls.
    let mut world = World::from_compiled_map_with_population(
        map,
        plan.world_config(),
        plan.seed,
        plan.drivers.classes.clone(),
        &plan.population,
        (flows, 1000),
    )?;
    if let Some(c) = &plan.calendar {
        world.set_sign_calendar(c.clone())?;
    }
    for (id, timing) in &plan.timings {
        let id = id.parse().map_err(|_| CoreError::InvalidParameter {
            field: "junction_id".into(),
            reason: "Invalid junction ID".into(),
        })?;
        world.set_junction_signal(id, timing.clone(), JunctionSignalOverride::Auto)?;
    }
    let events: Vec<_> = plan
        .presets
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            Some(ScenarioEvent {
                id: format!("weather-{i}"),
                trigger: Trigger::AtTime { time_s: p.at_s? },
                edge: Default::default(),
                max_fires: Some(1),
                cooldown_s: 0.,
                target: TargetSelector {
                    role: TargetRole::WorldLocation,
                    filter: Default::default(),
                    resolution: Default::default(),
                },
                action: EventAction::WeatherTransition {
                    target: p.environment,
                    transition_s: p.duration_s,
                    surface_patch: None,
                },
            })
        })
        .chain(plan.events.iter().cloned())
        .collect();
    if !events.is_empty() {
        world.submit_scenario_command(Command::RegisterScenarioEvents { events })?;
    }
    world.set_environment(plan.environment)?;
    world.admit_demand(0)?;
    Ok(world)
}
