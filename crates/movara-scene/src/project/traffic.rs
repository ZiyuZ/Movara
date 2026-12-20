//! Traffic authoring has its own history: changing a plan never recompiles geometry.
use super::RoadProject;
use crate::invalid;
use movara_core::{
    CoreError, EnvironmentState, JunctionTiming, LaneKey, RoadNetwork, TrafficModelPreset,
    WorldConfig,
    network::SignCalendar,
    simulation::{RoutePolicy, demand::Flow},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedFlow {
    pub entry: LaneKey,
    pub exit: LaneKey,
    pub rate: u32,
    pub start_s: u32,
    pub policy: RoutePolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<NonZeroU32>,
    #[serde(default)]
    pub generated: bool,
    #[serde(default)]
    pub keep: bool,
    #[serde(default)]
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratorSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_count: Option<NonZeroU32>,
    pub seed: u64,
    pub density: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<NonZeroU32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<RoutePolicy>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverSettings {
    #[serde(default)]
    pub classes: Vec<movara_core::simulation::models::DriverClass>,
    pub heterogeneity: f64,
    pub min_spawn_clearance_m: f64,
    pub cruise_speed_mps: f64,
}
impl Default for DriverSettings {
    fn default() -> Self {
        let c = WorldConfig::default();
        Self {
            classes: vec![],
            heterogeneity: c.heterogeneity,
            min_spawn_clearance_m: c.min_spawn_clearance_m,
            cruise_speed_mps: c.cruise_speed_mps,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherPreset {
    pub name: String,
    pub environment: EnvironmentState,
    pub at_s: Option<f64>,
    pub duration_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrafficPlan {
    #[serde(default)]
    pub population: movara_core::simulation::population::Population,
    #[serde(default)]
    pub presets: Vec<WeatherPreset>,
    #[serde(default)]
    pub drivers: DriverSettings,
    pub environment: EnvironmentState,
    pub name: String,
    pub cars: usize,
    #[serde(default = "one_pedestrian")]
    pub pedestrians: Option<usize>,
    pub seed: u64,
    pub model: TrafficModelPreset,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar: Option<SignCalendar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<GeneratorSettings>,
    pub timings: BTreeMap<String, JunctionTiming>,
    pub flows: Vec<PlannedFlow>,
}
fn one_pedestrian() -> Option<usize> {
    Some(1)
}
impl Default for TrafficPlan {
    fn default() -> Self {
        Self {
            name: "Plan 1".into(),
            presets: vec![],
            population: Default::default(),
            drivers: Default::default(),
            environment: EnvironmentState::default(),
            cars: 18,
            pedestrians: one_pedestrian(),
            seed: 42,
            model: TrafficModelPreset::MovaraNative,
            calendar: None,
            generator: None,
            timings: BTreeMap::new(),
            flows: vec![],
        }
    }
}
impl TrafficPlan {
    pub fn world_config(&self) -> WorldConfig {
        WorldConfig {
            target_vehicle_count: self.cars,
            target_pedestrian_count: self.pedestrians,
            traffic_model: self.model,
            heterogeneity: self.drivers.heterogeneity,
            min_spawn_clearance_m: self.drivers.min_spawn_clearance_m,
            cruise_speed_mps: self.drivers.cruise_speed_mps,
            ..WorldConfig::default()
        }
    }

    pub fn resolve_flows(&self, net: &RoadNetwork) -> Result<Vec<Flow>, CoreError> {
        let lanes: BTreeMap<_, _> = net
            .driving_lanes
            .iter()
            .map(|l| (&l.key, l.index))
            .collect();
        let resolve = |key: &LaneKey| {
            lanes.get(key).copied().ok_or_else(|| {
                invalid(format!(
                    "Missing traffic lane R{} / {}",
                    key.road_id, key.lane_id
                ))
            })
        };
        self.flows
            .iter()
            .map(|f| {
                Ok(Flow {
                    entry: resolve(&f.entry)?,
                    exit: resolve(&f.exit)?,
                    rate: f.rate,
                    start_s: f.start_s,
                    count: f.count,
                    policy: f.policy,
                })
            })
            .collect()
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrafficPlanSet {
    pub active: usize,
    pub plans: Vec<TrafficPlan>,
}
impl Default for TrafficPlanSet {
    fn default() -> Self {
        Self {
            active: 0,
            plans: vec![TrafficPlan::default()],
        }
    }
}
impl TrafficPlanSet {
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.active >= self.plans.len() {
            return Err(invalid("Choose a traffic plan"));
        }
        let mut names = BTreeSet::new();
        for p in &self.plans {
            if p.name.trim().is_empty() || !names.insert(p.name.trim()) {
                return Err(invalid("Choose a unique plan name"));
            }
            if p.cars > 100 {
                return Err(invalid("Choose at most 100 vehicles"));
            }
            p.population.validate()?;
            let mut preset_names = BTreeSet::new();
            let mut starts = BTreeSet::new();
            for cue in &p.presets {
                if cue.name.trim().is_empty() || !preset_names.insert(cue.name.trim()) {
                    return Err(invalid("Choose a unique weather preset name"));
                }
                if !cue.duration_s.is_finite()
                    || cue.duration_s < 0.
                    || cue.at_s.is_some_and(|t| {
                        !t.is_finite() || t < 0.02 || !starts.insert((t * 50.).round() as u64)
                    })
                {
                    return Err(invalid("Choose a unique positive weather trigger time"));
                }
                cue.environment.validate()?;
            }
            p.environment.validate()?;
            movara_core::simulation::models::validate_driver_classes(&p.drivers.classes)?;
            p.world_config().validate()?;
            for (id, t) in &p.timings {
                id.parse::<u64>().map_err(invalid)?;
                t.validate()?;
            }
            let mut pairs = BTreeSet::new();
            for f in &p.flows {
                if !(1..=180000).contains(&f.rate) {
                    return Err(invalid(
                        "Choose a positive flow up to one vehicle per simulation step",
                    ));
                }
                if !pairs.insert((&f.entry, &f.exit, f.policy)) {
                    return Err(invalid("Duplicate entry, exit and routing policy"));
                }
                if p.model == TrafficModelPreset::CarlaTm && f.policy == RoutePolicy::Adaptive {
                    return Err(invalid("CARLA TM requires fixed routes"));
                }
            }
        }
        Ok(())
    }
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PlanHistory {
    current: TrafficPlanSet,
    undo: Vec<TrafficPlanSet>,
    redo: Vec<TrafficPlanSet>,
}
impl PlanHistory {
    pub(super) fn is_default(&self) -> bool {
        self == &Self::default()
    }
    pub(super) fn fork(&self) -> Self {
        Self {
            current: self.current.clone(),
            ..Default::default()
        }
    }
    pub(super) fn validate(&self) -> Result<(), CoreError> {
        self.current.validate()?;
        for b in self.undo.iter().chain(&self.redo) {
            b.validate()?;
        }
        Ok(())
    }
}
impl RoadProject {
    pub fn traffic_plans(&self) -> &TrafficPlanSet {
        &self.traffic.current
    }
    pub fn plan_history(&self) -> (bool, bool) {
        (!self.traffic.undo.is_empty(), !self.traffic.redo.is_empty())
    }
    pub fn set_traffic_plans(&mut self, next: TrafficPlanSet) -> Result<(), CoreError> {
        next.validate()?;
        let h = &mut self.traffic;
        if h.current.plans == next.plans {
            h.current.active = next.active;
            return Ok(());
        }
        h.undo.push(std::mem::replace(&mut h.current, next));
        if h.undo.len() > 100 {
            h.undo.remove(0);
        }
        h.redo.clear();
        Ok(())
    }
    pub fn move_plan_history(&mut self, redo: bool) -> Result<(), CoreError> {
        let h = &mut self.traffic;
        let (from, to) = if redo {
            (&mut h.redo, &mut h.undo)
        } else {
            (&mut h.undo, &mut h.redo)
        };
        let next = from
            .pop()
            .ok_or_else(|| invalid("No traffic edit to restore"))?;
        to.push(std::mem::replace(&mut h.current, next));
        Ok(())
    }
}
