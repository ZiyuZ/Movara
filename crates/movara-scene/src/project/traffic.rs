//! Traffic authoring has its own history: changing a plan never recompiles geometry.
use super::RoadProject;
use crate::invalid;
use movara_core::{
    CoreError, JunctionTiming, LaneKey, RoadNetwork, TrafficModelPreset,
    road_network::{RoutePolicy, SignCalendar, demand::Flow},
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
    pub classes: Vec<movara_core::traffic_model::DriverClass>,
    pub heterogeneity: f64,
    pub min_spawn_clearance_m: f64,
    pub cruise_speed_mps: f64,
}
impl Default for DriverSettings {
    fn default() -> Self {
        let c = movara_core::TrafficFlowConfig::default();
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
pub struct PlanEnvironment {
    #[serde(default)]
    pub wind_intensity: f64,
    #[serde(default)]
    pub puddle_cover: f64,
    #[serde(default)]
    pub fog_start_m: f64,
    #[serde(default)]
    pub intensity: Option<f64>,
    pub sun_elevation_deg: f64,
    pub sun_azimuth_deg: f64,
    pub fog_visibility_m: f64,
    pub cloud_cover: f64,
    pub road_wetness: f64,
    pub snow_cover: f64,
    pub sand_cover: f64,
}
impl PlanEnvironment {
    pub fn preset(weather: &str) -> Result<Self, CoreError> {
        let e = movara_core::EnvironmentState::from_presets(weather, "Noon")?;
        Ok(Self {
            wind_intensity: e.wind_intensity,
            puddle_cover: e.puddle_cover,
            fog_start_m: e.fog_start_m,
            intensity: Some(match e.precipitation {
                movara_core::Precipitation::None => 0.,
                movara_core::Precipitation::Rain { intensity }
                | movara_core::Precipitation::Snow { intensity }
                | movara_core::Precipitation::Sandstorm { intensity } => intensity,
            }),
            sun_elevation_deg: e.sun_elevation_deg,
            sun_azimuth_deg: e.sun_azimuth_deg,
            fog_visibility_m: e.fog_visibility_m,
            cloud_cover: e.cloud_cover,
            road_wetness: e.road_wetness,
            snow_cover: e.snow_cover,
            sand_cover: e.sand_cover,
        })
    }
    pub fn resolve(&self, weather: &str) -> Result<movara_core::EnvironmentState, CoreError> {
        let e = movara_core::EnvironmentState::from_presets(weather, "Noon")?;
        let mut state = movara_core::EnvironmentState {
            wind_intensity: self.wind_intensity,
            puddle_cover: self.puddle_cover,
            fog_start_m: self.fog_start_m,
            precipitation: match self.intensity {
                None => e.precipitation,
                Some(0.) => movara_core::Precipitation::None,
                Some(i) => movara_core::Precipitation::from_weather(weather, i)?,
            },
            sun_elevation_deg: self.sun_elevation_deg,
            sun_azimuth_deg: self.sun_azimuth_deg,
            fog_visibility_m: self.fog_visibility_m,
            cloud_cover: self.cloud_cover,
            road_wetness: self.road_wetness,
            snow_cover: self.snow_cover,
            ..e
        }
        .with_sand_cover(self.sand_cover)?;
        // Lighting and visibility edits preserve the calibrated preset grip.
        if self.road_wetness == e.road_wetness
            && self.snow_cover == e.snow_cover
            && self.sand_cover == e.sand_cover
        {
            state.global_friction_scale = e.global_friction_scale;
        }
        Ok(state)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherPreset {
    pub name: String,
    pub weather: String,
    pub environment: PlanEnvironment,
    pub at_s: Option<f64>,
    pub duration_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrafficPlan {
    #[serde(default)]
    pub population: movara_core::road_network::population::Population,
    #[serde(default)]
    pub presets: Vec<WeatherPreset>,
    #[serde(default)]
    pub drivers: DriverSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<PlanEnvironment>,
    pub name: String,
    pub cars: usize,
    #[serde(default = "one_pedestrian")]
    pub pedestrians: Option<usize>,
    pub seed: u64,
    pub model: TrafficModelPreset,
    pub weather: String,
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
            environment: None,
            cars: 18,
            pedestrians: one_pedestrian(),
            seed: 42,
            model: TrafficModelPreset::MovaraNative,
            weather: "Clear".into(),
            calendar: None,
            generator: None,
            timings: BTreeMap::new(),
            flows: vec![],
        }
    }
}
impl TrafficPlan {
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
pub struct TrafficPlans {
    pub active: usize,
    pub plans: Vec<TrafficPlan>,
}
impl Default for TrafficPlans {
    fn default() -> Self {
        Self {
            active: 0,
            plans: vec![TrafficPlan::default()],
        }
    }
}
impl TrafficPlans {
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
                cue.environment.resolve(&cue.weather)?;
            }
            if let Some(custom) = &p.environment {
                custom.resolve(&p.weather)?;
            } else {
                movara_core::EnvironmentState::from_presets(&p.weather, "Noon")?;
            }
            movara_core::traffic_model::validate_driver_classes(&p.drivers.classes)?;
            if !(0.0..=1.0).contains(&p.drivers.heterogeneity)
                || [p.drivers.min_spawn_clearance_m, p.drivers.cruise_speed_mps]
                    .iter()
                    .any(|v| !v.is_finite() || *v <= 0.)
            {
                return Err(invalid("Invalid driver settings"));
            }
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
    current: TrafficPlans,
    undo: Vec<TrafficPlans>,
    redo: Vec<TrafficPlans>,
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
    pub fn traffic_plans(&self) -> &TrafficPlans {
        &self.traffic.current
    }
    pub fn plan_history(&self) -> (bool, bool) {
        (!self.traffic.undo.is_empty(), !self.traffic.redo.is_empty())
    }
    pub fn set_traffic_plans(&mut self, next: TrafficPlans) -> Result<(), CoreError> {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plans_roundtrip_without_revising_layout() {
        let mut p = RoadProject::blank("Test".into());
        let original = p.base();
        let mut book = p.traffic_plans().clone();
        book.plans.push(TrafficPlan {
            name: "Peak".into(),
            cars: 39,
            ..Default::default()
        });
        book.active = 1;
        p.set_traffic_plans(book.clone()).unwrap();
        assert_eq!(p.base(), original);
        let copy = p.clone_project();
        assert_eq!(copy.traffic_plans(), &book);
        assert_eq!(copy.plan_history(), (false, false));
        let mut restored: RoadProject =
            serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        restored.move_plan_history(false).unwrap();
        assert_eq!(restored.traffic_plans(), &TrafficPlans::default());
        restored.move_plan_history(true).unwrap();
        assert_eq!(restored.traffic_plans(), &book);
        book.active = 2;
        assert!(restored.set_traffic_plans(book).is_err());
        assert_eq!(restored, p);
    }
}
