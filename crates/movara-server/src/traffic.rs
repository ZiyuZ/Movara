use crate::{ApiError, Host};
use axum::{
    Json,
    extract::{Path, State},
};
use movara_core::{JunctionTiming, simulation::population::PlannedWalk};
use movara_runtime::traffic::{
    Change, HistoryRequest, RoutePreviewRequest, RoutePreviewResponse, TrafficPlansState,
    TrafficVersion, TrafficWrite, change_plans, cycle, plan_state, route, signal_review, walk,
};
use uuid::Uuid;

pub(crate) async fn get(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<TrafficPlansState>, ApiError> {
    let p = host.project(id).await?;
    let p = p.read().await;
    Ok(Json(plan_state(p.map()?, p.traffic(), p.version())?))
}

async fn change(
    host: Host,
    id: Uuid,
    version: TrafficVersion,
    change: Change,
) -> Result<Json<TrafficPlansState>, ApiError> {
    let project = host.project(id).await?;
    let (map, history) = {
        let p = project.read().await;
        p.check_version(version)?;
        (p.map()?.clone(), p.traffic().clone())
    };
    let next = TrafficVersion {
        traffic_revision: version.traffic_revision + 1,
        ..version
    };
    let (history, response) =
        tokio::task::spawn_blocking(move || change_plans(map, history, next, change))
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
    Ok(Json(response))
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
    Ok(Json(
        tokio::task::spawn_blocking(move || route(&map, req))
            .await
            .map_err(ApiError::internal)??,
    ))
}
/// Preview on an empty world so moving actors never affect a plan's route.
pub(crate) async fn walk_preview(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(request): Json<PlannedWalk>,
) -> Result<Json<RoutePreviewResponse>, ApiError> {
    let project = host.project(id).await?;
    let map = project.read().await.map()?.clone();
    Ok(Json(
        tokio::task::spawn_blocking(move || walk(map, request))
            .await
            .map_err(ApiError::internal)??,
    ))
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
    Ok(Json(signal_review(&map, junction, timing)?))
}

pub(crate) async fn signal_cycle(
    State(host): State<Host>,
    Path((id, junction)): Path<(Uuid, u64)>,
    Json(timing): Json<JunctionTiming>,
) -> Result<Json<Vec<movara_core::JunctionSignalSnapshot>>, ApiError> {
    let project = host.project(id).await?;
    let map = project.read().await.map()?.clone();
    Ok(Json(cycle(&map, junction, timing)?))
}
