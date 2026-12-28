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

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlannedFlow {
    #[cfg_attr(feature = "ts-export", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<movara_core::VehicleModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "string"))]
    pub headsign: Option<movara_core::Headsign>,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stops: Option<Vec<movara_core::simulation::demand::FlowStop>>,
    pub entry: LaneKey,
    pub exit: LaneKey,
    pub rate: u32,
    pub start_s: u32,
    pub policy: RoutePolicy,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<NonZeroU32>,
    #[serde(default)]
    pub generated: bool,
    #[serde(default)]
    pub keep: bool,
    #[serde(default)]
    pub name: String,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DriverSettings {
    #[serde(default)]
    pub classes: Vec<movara_core::simulation::models::DriverClass>,
    pub heterogeneity: f64,
    #[serde(default)]
    pub queue_reaction_s: Option<f64>,
    pub min_spawn_clearance_m: f64,
    pub cruise_speed_mps: f64,
}
impl Default for DriverSettings {
    fn default() -> Self {
        let c = WorldConfig::default();
        Self {
            classes: vec![],
            heterogeneity: c.heterogeneity,
            queue_reaction_s: c.queue_reaction_s,
            min_spawn_clearance_m: c.min_spawn_clearance_m,
            cruise_speed_mps: c.cruise_speed_mps,
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherPreset {
    pub name: String,
    pub environment: EnvironmentState,
    pub at_s: Option<f64>,
    pub duration_s: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuideAction {
    Straight,
    Left,
    Right,
    MergeLeft,
    MergeRight,
    Stop,
    Finish,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DriveCue {
    /// Distance along the polyline in metres from its first point.
    pub at_m: f64,
    pub action: GuideAction,
    pub label: String,
}

/// Optional directions for a human driver. Coordinates are local map metres.
/// Independent of the traffic router so the driver can leave the route at will.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DriveGuide {
    pub points: Vec<[f64; 2]>,
    pub cues: Vec<DriveCue>,
}

impl DriveGuide {
    fn validate(&self) -> Result<(), CoreError> {
        let mut length = 0.;
        for pair in self.points.windows(2) {
            let distance = (pair[1][0] - pair[0][0]).hypot(pair[1][1] - pair[0][1]);
            if distance < 0.001 {
                return Err(invalid("Remove duplicate points from the driving route"));
            }
            length += distance;
        }
        if !length.is_finite() || length < 1. {
            return Err(invalid("Draw a driving route at least one metre long"));
        }
        let mut previous = -1.;
        for cue in &self.cues {
            if cue.label.trim().is_empty()
                || !(0.0..=length + 0.01).contains(&cue.at_m)
                || cue.at_m <= previous
            {
                return Err(invalid(
                    "Place named driving directions in order along the route",
                ));
            }
            previous = cue.at_m;
        }
        Ok(())
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrafficPlan {
    #[cfg_attr(feature = "ts-export", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<DriveGuide>,
    #[serde(default)]
    pub population: movara_core::simulation::population::Population,
    #[serde(default)]
    pub presets: Vec<WeatherPreset>,
    #[serde(default)]
    pub events: Vec<movara_core::ScenarioEvent>,
    #[serde(default)]
    pub drivers: DriverSettings,
    pub environment: EnvironmentState,
    pub name: String,
    pub cars: usize,
    #[serde(default)]
    pub urban_fleet: bool,
    #[serde(default = "one_pedestrian")]
    pub pedestrians: Option<usize>,
    #[serde(default)]
    pub walking_policy: movara_core::WalkingPolicy,
    #[serde(default)]
    pub cyclists: Option<usize>,
    #[serde(default)]
    pub cycling_policy: movara_core::CyclingPolicy,
    #[serde(default)]
    pub plaza_pedestrians: usize,
    #[serde(default)]
    pub ambient_pedestrians: bool,
    pub seed: u64,
    pub model: TrafficModelPreset,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar: Option<SignCalendar>,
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
            guide: None,
            presets: vec![],
            events: vec![],
            population: Default::default(),
            drivers: Default::default(),
            environment: EnvironmentState::default(),
            cars: 18,
            urban_fleet: false,
            pedestrians: one_pedestrian(),
            walking_policy: Default::default(),
            cyclists: None,
            cycling_policy: Default::default(),
            plaza_pedestrians: 0,
            ambient_pedestrians: false,
            seed: 42,
            model: TrafficModelPreset::MovaraNative,
            calendar: None,
            timings: BTreeMap::new(),
            flows: vec![],
        }
    }
}
impl TrafficPlan {
    pub fn world_config(&self) -> WorldConfig {
        WorldConfig {
            target_vehicle_count: self.cars,
            urban_fleet: self.urban_fleet,
            target_pedestrian_count: self.pedestrians,
            walking_policy: self.walking_policy,
            target_cyclist_count: self.cyclists,
            cycling_policy: self.cycling_policy,
            plaza_pedestrians: self.plaza_pedestrians,
            ambient_pedestrians: self.ambient_pedestrians,
            traffic_model: self.model,
            heterogeneity: self.drivers.heterogeneity,
            queue_reaction_s: self.drivers.queue_reaction_s,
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
                    model: f.model,
                    headsign: f.headsign,
                    stops: f.stops.clone().unwrap_or_default(),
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
// A plan is a self-contained script. Live registrations may still refer to
// events already installed in a running session.
fn validate_events(events: &[movara_core::ScenarioEvent]) -> Result<(), CoreError> {
    use movara_core::Trigger;
    fn sources<'a>(t: &'a Trigger, ids: &mut BTreeSet<&'a str>) {
        match t {
            Trigger::AfterEvent { event_id, .. } => {
                ids.insert(event_id);
            }
            Trigger::AllOf(items) | Trigger::AnyOf(items) => {
                for child in items {
                    sources(child, ids);
                }
            }
            Trigger::Not(inner) => sources(inner, ids),
            _ => {}
        }
    }
    movara_core::EventEngine::default().register(events.to_vec(), 0.)?;
    let mut dependencies = BTreeMap::new();
    let mut downstream: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for event in events {
        if event
            .id
            .strip_prefix("weather-")
            .is_some_and(|n| n.parse::<usize>().is_ok())
        {
            return Err(invalid("Weather cue IDs are reserved"));
        }
        if event.max_fires == Some(0) {
            return Err(invalid("Choose a positive event count"));
        }
        let mut ids = BTreeSet::new();
        sources(&event.trigger, &mut ids);
        for id in &ids {
            downstream.entry(id).or_default().push(&event.id);
        }
        dependencies.insert(event.id.as_str(), ids.len());
    }
    if downstream.keys().any(|id| !dependencies.contains_key(id)) {
        return Err(invalid("Missing predecessor event"));
    }
    let mut ready: Vec<_> = dependencies
        .iter()
        .filter_map(|(&id, &n)| (n == 0).then_some(id))
        .collect();
    while let Some(id) = ready.pop() {
        for &child in downstream.get(id).into_iter().flatten() {
            if let Some(count) = dependencies.get_mut(child) {
                *count -= 1;
                if *count == 0 {
                    ready.push(child);
                }
            }
        }
    }
    if dependencies.values().any(|&n| n > 0) {
        return Err(invalid("Event chain contains a cycle"));
    }
    Ok(())
}

impl TrafficPlanSet {
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.active >= self.plans.len() {
            return Err(invalid("Choose a traffic plan"));
        }
        let mut names = BTreeSet::new();
        for p in &self.plans {
            if let Some(guide) = &p.guide {
                guide.validate()?;
            }
            if p.name.trim().is_empty() || !names.insert(p.name.trim()) {
                return Err(invalid("Choose a unique plan name"));
            }
            if p.cars > 1_000 {
                return Err(invalid("Choose at most 1000 vehicles"));
            }
            if p.pedestrians.is_some_and(|n| n > 300) {
                return Err(invalid("Choose at most 300 pedestrians"));
            }
            p.world_config().validate()?;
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
            if !p.events.is_empty() {
                validate_events(&p.events)?;
            }
            movara_core::simulation::models::validate_driver_classes(&p.drivers.classes)?;
            for (id, t) in &p.timings {
                id.parse::<u64>().map_err(invalid)?;
                t.validate()?;
            }
            let mut pairs = BTreeSet::new();
            for f in &p.flows {
                if f.stops.as_ref().is_some_and(|points| {
                    (!points.is_empty() && f.policy != RoutePolicy::Fixed)
                        || points.iter().any(|point| !point.valid_duration())
                }) {
                    return Err(invalid(
                        "Passenger stops require a fixed route and a valid duration",
                    ));
                }
                if !(1..=180000).contains(&f.rate) {
                    return Err(invalid(
                        "Choose a positive flow up to one vehicle per simulation step",
                    ));
                }
                if !pairs.insert((&f.entry, &f.exit, f.policy)) {
                    return Err(invalid("Duplicate entry, exit and routing policy"));
                }
                if p.model == TrafficModelPreset::CarlaTm && f.policy != RoutePolicy::Fixed {
                    return Err(invalid("CARLA TM requires fixed routes"));
                }
            }
        }
        Ok(())
    }
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanHistory {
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
impl PlanHistory {
    pub fn traffic_plans(&self) -> &TrafficPlanSet {
        &self.current
    }
    pub fn has_drive_guides(&self) -> bool {
        self.current.plans.iter().any(|p| p.guide.is_some())
    }
    pub fn plan_history(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }
    /// Reconcile references after a map change without creating a traffic edit
    /// or clearing redo. Historical entries are checked when restored.
    pub fn reconcile_current(&mut self, next: TrafficPlanSet) -> Result<(), CoreError> {
        next.validate()?;
        self.current = next;
        Ok(())
    }
    pub fn set_traffic_plans(&mut self, next: TrafficPlanSet) -> Result<(), CoreError> {
        next.validate()?;
        let h = self;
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
        let h = self;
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

impl RoadProject {
    pub fn traffic_history(&self) -> &PlanHistory {
        &self.traffic
    }
    pub fn traffic_history_mut(&mut self) -> &mut PlanHistory {
        &mut self.traffic
    }
    pub fn traffic_plans(&self) -> &TrafficPlanSet {
        self.traffic.traffic_plans()
    }
    pub fn plan_history(&self) -> (bool, bool) {
        self.traffic.plan_history()
    }
    pub fn set_traffic_plans(&mut self, next: TrafficPlanSet) -> Result<(), CoreError> {
        self.traffic.set_traffic_plans(next)
    }
    pub fn move_plan_history(&mut self, redo: bool) -> Result<(), CoreError> {
        self.traffic.move_plan_history(redo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_district_plan_can_start_with_hundreds_of_cars() {
        let mut set = TrafficPlanSet::default();
        set.plans[0].cars = 1_000;
        set.validate().unwrap();
        set.plans[0].cars = 1_001;
        assert!(set.validate().is_err());
    }
}
