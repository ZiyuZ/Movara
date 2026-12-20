//! Editable traffic demand and read-only routing over the project's compiled map.
use crate::{
    http::{ApiError, Host},
    project::Project,
};
use axum::{
    Json,
    extract::{Path, State},
};
use movara_core::{CompiledMap, EnvironmentState, JunctionTiming, LaneKey, Vec3};
use movara_scene::{TrafficPlan, TrafficPlanSet};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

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
pub struct HistoryRequest {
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

fn validate(map: &std::sync::Arc<CompiledMap>, plans: &TrafficPlanSet) -> Result<(), ApiError> {
    plans.validate().map_err(ApiError::invalid)?;
    let net = map.network();
    let mut routes = BTreeMap::new();
    for p in &plans.plans {
        if let Some(calendar) = &p.calendar {
            calendar.validate(net).map_err(ApiError::invalid)?;
        }
        // Placed actors require the same route, clearance and walking checks as admission.
        if !p.population.vehicles.is_empty() || !p.population.walkers.is_empty() {
            crate::scenario::start_plan(p, map.clone()).map_err(ApiError::invalid)?;
        }
        for id in p.timings.keys() {
            if !net
                .signalized_junctions
                .iter()
                .any(|j| j.junction_id.to_string() == *id)
            {
                return Err(ApiError::invalid("Unknown signalized junction"));
            }
        }
        for flow in &p.flows {
            let entry = endpoint(map, &flow.entry, true)?;
            let exit = endpoint(map, &flow.exit, false)?;
            if let std::collections::btree_map::Entry::Vacant(slot) = routes.entry(entry) {
                slot.insert(
                    map.motor_routes(entry)
                        .map_err(ApiError::invalid)?
                        .into_iter()
                        .map(|r| r.exit)
                        .collect::<BTreeSet<_>>(),
                );
            }
            if !routes[&entry].contains(&exit) {
                return Err(ApiError::invalid("No route to this exit"));
            }
        }
    }
    Ok(())
}

impl Project {
    fn plan_state(
        &self,
        history: &movara_scene::PlanHistory,
    ) -> Result<Json<TrafficPlansState>, ApiError> {
        let net = self.map.network();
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
            ("Dusk", "Clear", "Dusk"),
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
        Ok(Json(TrafficPlansState {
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
                .filter(|&i| self.map.is_motor_exit(i))
                .map(|i| lane(i, false))
                .collect::<Result<_, ApiError>>()?,
            timings: net
                .signalized_junctions
                .iter()
                .map(|j| {
                    let key = j.junction_id.to_string();
                    let timing = active.timings.get(&key).copied().unwrap_or_default();
                    (key, timing)
                })
                .collect(),
            default_timing: Default::default(),
            template: Default::default(),
            weather,
        }))
    }
}

pub(crate) async fn get(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<TrafficPlansState>, ApiError> {
    let p = host.project(id).await?;
    let h = p.history.read().await;
    p.plan_state(&h)
}
pub(crate) async fn put(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(set): Json<TrafficPlanSet>,
) -> Result<Json<TrafficPlansState>, ApiError> {
    let p = host.project(id).await?;
    let map = p.map.clone();
    let set = tokio::task::spawn_blocking(move || {
        validate(&map, &set)?;
        Ok::<_, ApiError>(set)
    })
    .await
    .map_err(ApiError::internal)??;
    let mut h = p.history.write().await;
    h.set_traffic_plans(set).map_err(ApiError::invalid)?;
    p.plan_state(&h)
}
pub(crate) async fn history(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<HistoryRequest>,
) -> Result<Json<TrafficPlansState>, ApiError> {
    let p = host.project(id).await?;
    let mut h = p.history.write().await;
    h.move_plan_history(req.redo).map_err(ApiError::invalid)?;
    p.plan_state(&h)
}
pub(crate) async fn preview(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoutePreviewRequest>,
) -> Result<Json<RoutePreviewResponse>, ApiError> {
    let p = host.project(id).await?;
    let a = endpoint(&p.map, &req.entry, true)?;
    let b = endpoint(&p.map, &req.exit, false)?;
    let points = tokio::task::spawn_blocking(move || p.map.preview_route(a, b))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::invalid)?;
    Ok(Json(RoutePreviewResponse {
        reachable: !points.is_empty(),
        points,
    }))
}
