//! Editable traffic demand and read-only routing over the project's compiled map.
mod reconcile;
use crate::{
    http::{ApiError, Host},
    project::Project,
};
use axum::{
    Json,
    extract::{Path, State},
};
use movara_core::simulation::population::PlannedWalk;
use movara_core::{
    CompiledMap, EnvironmentState, JunctionTiming, LaneKey, Vec3, World, WorldConfig,
};
use movara_scene::{PlanHistory, TrafficPlan, TrafficPlanSet};
pub(crate) use reconcile::repair;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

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
    version: TrafficVersion,
    plans: TrafficPlanSet,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrafficVersion {
    revision: u64,
    traffic_revision: u64,
}
impl Project {
    pub fn version(&self) -> TrafficVersion {
        TrafficVersion {
            revision: self.info.revision,
            traffic_revision: self.traffic_revision,
        }
    }
    pub fn check_version(&self, expected: TrafficVersion) -> Result<(), ApiError> {
        if self.version() != expected {
            return Err(ApiError::conflict(
                "Roads or traffic plans changed. Refresh before editing.",
            ));
        }
        Ok(())
    }
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
pub struct HistoryRequest {
    version: TrafficVersion,
    redo: bool,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
pub struct RoutePreviewRequest {
    entry: LaneKey,
    exit: LaneKey,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct RoutePreviewResponse {
    reachable: bool,
    points: Vec<Vec3>,
}

fn endpoint(map: &CompiledMap, key: &LaneKey, entry: bool) -> Result<usize, ApiError> {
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
            ApiError::invalid(if entry {
                "Choose a vehicle entry lane"
            } else {
                "Choose a vehicle exit lane"
            })
        })
}

fn plan_state(
    map: &CompiledMap,
    history: &PlanHistory,
    version: TrafficVersion,
) -> Result<Json<TrafficPlansState>, ApiError> {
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
            heading_rad: net.sample_lane_pose(i, s).map_err(ApiError::internal)?.yaw,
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
            EnvironmentState::from_presets(sky, sun).map_err(ApiError::internal)?,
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
            .map_err(ApiError::invalid)?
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
    Ok(Json(TrafficPlansState {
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
            .collect::<Result<_, ApiError>>()?,
        exits: net
            .exit_lanes
            .iter()
            .copied()
            .filter(|&i| map.is_motor_exit(i))
            .map(|i| lane(i, false))
            .collect::<Result<_, ApiError>>()?,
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
    }))
}

pub(crate) async fn get(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<TrafficPlansState>, ApiError> {
    let p = host.project(id).await?;
    let p = p.read().await;
    plan_state(p.map()?, p.traffic(), p.version())
}

enum Change {
    Set(TrafficPlanSet),
    History(bool),
}
async fn change(
    host: Host,
    id: Uuid,
    version: TrafficVersion,
    change: Change,
) -> Result<Json<TrafficPlansState>, ApiError> {
    let project = host.project(id).await?;
    let (map, mut history) = {
        let p = project.read().await;
        p.check_version(version)?;
        (p.map()?.clone(), p.traffic().clone())
    };
    let next = TrafficVersion {
        traffic_revision: version.traffic_revision + 1,
        ..version
    };
    let (history, response) = tokio::task::spawn_blocking(move || {
        match change {
            Change::Set(set) => {
                reconcile::validate(&map, &set)?;
                history.set_traffic_plans(set).map_err(ApiError::invalid)?;
            }
            Change::History(redo) => {
                history.move_plan_history(redo).map_err(ApiError::invalid)?;
                repair(Some(&map), &mut history)?;
            }
        }
        let response = plan_state(&map, &history, next)?;
        Ok::<_, ApiError>((history, response))
    })
    .await
    .map_err(ApiError::internal)??;
    let mut p = project.write().await;
    p.check_version(version)?;
    let previous = std::mem::replace(p.traffic_mut(), history);
    p.traffic_revision = next.traffic_revision;
    drop(p);
    drop(previous);
    host.workspace
        .publish(crate::workspace::WorkspaceEvent::TrafficUpdated {
            project_id: id,
            version: next,
        });
    Ok(response)
}
pub(crate) async fn put(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<TrafficWrite>,
) -> Result<Json<TrafficPlansState>, ApiError> {
    change(host, id, req.version, Change::Set(req.plans)).await
}
pub(crate) async fn history(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<HistoryRequest>,
) -> Result<Json<TrafficPlansState>, ApiError> {
    change(host, id, req.version, Change::History(req.redo)).await
}
pub(crate) async fn preview(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoutePreviewRequest>,
) -> Result<Json<RoutePreviewResponse>, ApiError> {
    let p = host.project(id).await?;
    let map = p.read().await.map()?.clone();
    let a = endpoint(&map, &req.entry, true)?;
    let b = endpoint(&map, &req.exit, false)?;
    let points = tokio::task::spawn_blocking(move || map.preview_route(a, b))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::invalid)?;
    Ok(Json(RoutePreviewResponse {
        reachable: !points.is_empty(),
        points,
    }))
}

/// Preview on an empty world so moving actors never affect a plan's route.
pub(crate) async fn walk_preview(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(walk): Json<PlannedWalk>,
) -> Result<Json<RoutePreviewResponse>, ApiError> {
    let project = host.project(id).await?;
    let map = project.read().await.map()?.clone();
    let points = tokio::task::spawn_blocking(move || {
        let config = WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            ..WorldConfig::default()
        };
        World::from_compiled_map(map, config, 0)?.preview_walk(&walk)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::invalid)?
    .map(|(_, points)| points)
    .unwrap_or_default();
    Ok(Json(RoutePreviewResponse {
        reachable: points.len() >= 2,
        points,
    }))
}

/// Incomplete drafts are normal during matrix editing. Return the first diagnostic
/// without building a full cycle of snapshots or changing project history.
pub(crate) async fn review_signals(
    State(host): State<Host>,
    Path((id, junction)): Path<(Uuid, u64)>,
    Json(timing): Json<JunctionTiming>,
) -> Result<Json<Option<String>>, ApiError> {
    let project = host.project(id).await?;
    let map = project.read().await.map()?.clone();
    let net = map.network();
    if !net
        .signalized_junctions
        .iter()
        .any(|j| j.junction_id == junction)
    {
        return Err(ApiError::invalid("Choose a signalized junction"));
    }
    let check = timing
        .validate()
        .and_then(|_| timing.validate_coverage(net, junction));
    Ok(Json(check.err().map(|e| e.to_string())))
}

pub(crate) async fn signal_cycle(
    State(host): State<Host>,
    Path((id, junction)): Path<(Uuid, u64)>,
    Json(timing): Json<JunctionTiming>,
) -> Result<Json<Vec<movara_core::JunctionSignalSnapshot>>, ApiError> {
    let project = host.project(id).await?;
    let map = project.read().await.map()?.clone();
    let light = map
        .network()
        .signalized_junctions
        .iter()
        .find(|s| s.junction_id == junction)
        .ok_or_else(|| ApiError::invalid("Choose a signalized junction"))?;
    timing
        .validate_coverage(map.network(), junction)
        .map_err(ApiError::invalid)?;
    timing
        .fixed_program(junction, light.center)
        .map(Json)
        .map_err(ApiError::invalid)
}
