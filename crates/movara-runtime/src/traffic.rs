mod reconcile;
use crate::{Error, project::Project};
use movara_core::simulation::population::PlannedWalk;
use movara_core::{
    CompiledMap, EnvironmentState, JunctionTiming, LaneKey, Vec3, World, WorldConfig,
};
use movara_scene::{PlanHistory, TrafficPlan, TrafficPlanSet};
pub(crate) use reconcile::repair;
pub use reconcile::validate_network;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct CurbSite {
    start: movara_core::simulation::population::Location,
    rule: movara_core::TrafficSign,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct TrafficLaneOption {
    key: LaneKey,
    start: Vec3,
    end: Vec3,
    speed_limit_mps: f64,
    heading_rad: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct TrafficPlansState {
    curb_sites: Vec<CurbSite>,
    version: TrafficVersion,
    plans: TrafficPlanSet,
    can_undo: bool,
    can_redo: bool,
    entries: Vec<TrafficLaneOption>,
    exits: Vec<TrafficLaneOption>,
    timings: BTreeMap<String, JunctionTiming>,
    default_timing: JunctionTiming,
    template: TrafficPlan,
    weather: BTreeMap<String, EnvironmentState>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
pub struct TrafficWrite {
    pub version: TrafficVersion,
    pub plans: TrafficPlanSet,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrafficVersion {
    pub revision: u64,
    pub traffic_revision: u64,
}
impl Project {
    pub fn version(&self) -> TrafficVersion {
        TrafficVersion {
            revision: self.info.revision,
            traffic_revision: self.traffic_revision,
        }
    }
    pub fn check_version(&self, expected: TrafficVersion) -> Result<(), Error> {
        if self.version() != expected {
            return Err(Error::conflict(
                "Roads or traffic plans changed. Refresh before editing.",
            ));
        }
        Ok(())
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
pub struct HistoryRequest {
    pub version: TrafficVersion,
    pub redo: bool,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
pub struct RoutePreviewRequest {
    entry: LaneKey,
    exit: LaneKey,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    policy: Option<movara_core::simulation::RoutePolicy>,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    model: Option<movara_core::VehicleModel>,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    stops: Option<Vec<movara_core::simulation::demand::FlowStop>>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct RoutePreviewResponse {
    reachable: bool,
    points: Vec<Vec3>,
}

fn endpoint(map: &CompiledMap, key: &LaneKey, entry: bool) -> Result<usize, Error> {
    let net = map.network();
    let lanes = if entry {
        &net.entry_lanes
    } else {
        &net.exit_lanes
    };
    lanes
        .iter()
        .copied()
        .find(|&i| {
            net.driving_lanes[i].key == *key
                && if entry {
                    net.is_motor_entry(i)
                } else {
                    map.is_motor_exit(i)
                }
        })
        .ok_or_else(|| {
            Error::invalid(if entry {
                "Choose a vehicle entry lane"
            } else {
                "Choose a vehicle exit lane"
            })
        })
}

pub fn plan_state(
    map: &CompiledMap,
    history: &PlanHistory,
    version: TrafficVersion,
) -> Result<TrafficPlansState, Error> {
    let net = map.network();
    let plans = history.traffic_plans();
    let (can_undo, can_redo) = history.plan_history();
    let active = &plans.plans[plans.active];
    let lane = |i: usize, entry: bool| {
        let l = &net.driving_lanes[i];
        let s = if entry { 0. } else { l.length };
        Ok(TrafficLaneOption {
            key: l.key.clone(),
            start: l.polyline[0],
            end: l.polyline[l.polyline.len() - 1],
            speed_limit_mps: l.speed_limit_at(s),
            heading_rad: net.sample_lane_pose(i, s).map_err(Error::internal)?.yaw,
        })
    };
    let mut weather = BTreeMap::new();
    for (label, sky, sun) in [
        ("Clear", "Clear", "Noon"),
        ("Rain", "Rain", "Noon"),
        ("Snow", "Snow", "Noon"),
        ("Fog", "Fog", "Noon"),
        ("Sandstorm", "Sandstorm", "Noon"),
        ("Dusk", "Clear", "Dusk"),
        ("Night", "Clear", "Night"),
    ] {
        weather.insert(
            label.into(),
            EnvironmentState::from_presets(sky, sun).map_err(Error::internal)?,
        );
    }
    weather.insert(
        "Overcast".into(),
        EnvironmentState {
            cloud_cover: 0.9,
            ..EnvironmentState::clear()
        },
    );
    let mut curb_sites = Vec::new();
    for (i, station, rule) in map.curb_sites() {
        let p = net
            .sample_lane_pose(i, station)
            .map_err(Error::invalid)?
            .position;
        curb_sites.push(CurbSite {
            start: movara_core::simulation::population::Location {
                key: net.driving_lanes[i].key.clone(),
                x: p.x,
                y: p.y,
            },
            rule,
        });
    }
    Ok(TrafficPlansState {
        curb_sites,
        version,
        plans: plans.clone(),
        can_undo,
        can_redo,
        entries: net
            .entry_lanes
            .iter()
            .copied()
            .filter(|&i| net.is_motor_entry(i))
            .map(|i| lane(i, true))
            .collect::<Result<_, Error>>()?,
        exits: net
            .exit_lanes
            .iter()
            .copied()
            .filter(|&i| map.is_motor_exit(i))
            .map(|i| lane(i, false))
            .collect::<Result<_, Error>>()?,
        timings: net
            .signalized_junctions
            .iter()
            .map(|j| {
                let key = j.junction_id.to_string();
                let timing = active.timings.get(&key).cloned().unwrap_or_default();
                (key, timing)
            })
            .collect(),
        default_timing: Default::default(),
        template: Default::default(),
        weather,
    })
}

pub enum Change {
    Set(TrafficPlanSet),
    History(bool),
}

pub fn change_plans(
    map: Arc<CompiledMap>,
    mut history: PlanHistory,
    next: TrafficVersion,
    change: Change,
) -> Result<(PlanHistory, TrafficPlansState), Error> {
    match change {
        Change::Set(set) => {
            history.set_traffic_plans(set).map_err(Error::invalid)?;
            reconcile::validate_network(&map, history.traffic_plans())?;
        }
        Change::History(redo) => {
            history.move_plan_history(redo).map_err(Error::invalid)?;
            repair(Some(&map), &mut history)?;
        }
    }
    let response = plan_state(&map, &history, next)?;
    Ok((history, response))
}

pub fn route(map: &CompiledMap, req: RoutePreviewRequest) -> Result<RoutePreviewResponse, Error> {
    let a = endpoint(map, &req.entry, true)?;
    let b = endpoint(map, &req.exit, false)?;
    let points = map
        .preview_flow_with_policy(
            a,
            b,
            req.stops.as_deref().unwrap_or_default(),
            req.model,
            req.policy.unwrap_or_default(),
        )
        .map_err(Error::invalid)?;
    Ok(RoutePreviewResponse {
        reachable: !points.is_empty(),
        points,
    })
}

pub fn walk(map: Arc<CompiledMap>, walk: PlannedWalk) -> Result<RoutePreviewResponse, Error> {
    let config = WorldConfig {
        target_vehicle_count: 0,
        target_pedestrian_count: Some(0),
        target_cyclist_count: Some(0),
        ..WorldConfig::default()
    };
    let points = World::from_compiled_map(map, config, 0)
        .and_then(|mut w| w.preview_walk(&walk))
        .map_err(Error::invalid)?
        .map(|(_, points)| points)
        .unwrap_or_default();

    Ok(RoutePreviewResponse {
        reachable: points.len() >= 2,
        points,
    })
}

pub fn signal_review(
    map: &CompiledMap,
    junction: u64,
    timing: JunctionTiming,
) -> Result<Option<String>, Error> {
    let net = map.network();
    if !net
        .signalized_junctions
        .iter()
        .any(|j| j.junction_id == junction)
    {
        return Err(Error::invalid("Choose a signalized junction"));
    }
    let check = timing
        .validate()
        .and_then(|_| timing.validate_coverage(net, junction));

    Ok(check.err().map(|e| e.to_string()))
}

pub fn cycle(
    map: &CompiledMap,
    junction: u64,
    timing: JunctionTiming,
) -> Result<Vec<movara_core::JunctionSignalSnapshot>, Error> {
    let light = map
        .network()
        .signalized_junctions
        .iter()
        .find(|s| s.junction_id == junction)
        .ok_or_else(|| Error::invalid("Choose a signalized junction"))?;
    timing
        .validate_coverage(map.network(), junction)
        .map_err(Error::invalid)?;
    timing
        .fixed_program(junction, light.center)
        .map_err(Error::invalid)
}
