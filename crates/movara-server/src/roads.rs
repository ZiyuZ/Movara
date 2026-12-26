//! Road transactions compile a candidate before publishing geometry and metadata together.
use crate::{ApiError, Host, project::empty_view};
use axum::{
    Json,
    extract::{Path, Query, State},
};
use movara_runtime::roads::{
    RoadEdits, RoadHistory, RoadState, RoadUpdate, candidate, check_revision, review_tapers,
    transact,
};
use movara_scene::{ProjectAction, TaperReview, XodrExport};
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

pub(crate) async fn state(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<Arc<RoadState>>, ApiError> {
    Ok(Json(host.project(id).await?.read().await.state.clone()))
}

#[derive(Deserialize)]
pub(crate) struct TaperQuery {
    design_kmh: u16,
    revision: Option<u64>,
}

pub(crate) async fn tapers(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Query(query): Query<TaperQuery>,
) -> Result<Json<Vec<TaperReview>>, ApiError> {
    let project = host.project(id).await?;
    let p = project.read().await;
    check_revision(&p, query.revision)?;
    let doc = p.source();
    Ok(Json(review_tapers(doc, query.design_kmh)?))
}

pub(crate) async fn lanes(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoadEdits>,
) -> Result<Json<Vec<movara_scene::LaneReview>>, ApiError> {
    let project = host.project(id).await?;
    let doc = candidate(&*project.read().await, req.revision)?;
    tokio::task::spawn_blocking(move || {
        doc.review_lanes(doc.base(), req.edits)
            .map(Json)
            .map_err(ApiError::invalid)
    })
    .await
    .map_err(ApiError::internal)?
}
async fn commit(
    host: Host,
    id: Uuid,
    revision: Option<u64>,
    action: ProjectAction,
) -> Result<Json<RoadUpdate>, ApiError> {
    let project = host.project(id).await?;
    let (doc, version, traffic_revision) = {
        let guard = project.read().await;
        (
            candidate(&guard, revision)?,
            guard.version(),
            guard.traffic_revision,
        )
    };
    let next = tokio::task::spawn_blocking(move || transact(id, doc, action, traffic_revision))
        .await
        .map_err(ApiError::internal)??;
    let mut guard = project.write().await;
    guard.check_version(version)?;
    let result = RoadUpdate {
        info: next.info.clone(),
        state: next.state.clone(),
    };
    let previous = std::mem::replace(&mut *guard, next);
    drop(guard);
    drop(previous);
    host.workspace
        .publish(crate::workspace::WorkspaceEvent::ProjectUpdated {
            project_id: id,
            revision: result.info.revision,
        });
    Ok(Json(result))
}

pub(crate) async fn edits(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoadEdits>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let action = ProjectAction::Apply(req.edits);
    if !req.preview {
        return Ok(commit(host, id, req.revision, action)
            .await?
            .into_response());
    }
    let project = host.project(id).await?;
    let mut doc = candidate(&*project.read().await, req.revision)?;
    tokio::task::spawn_blocking(move || {
        let net = doc
            .transact(doc.base(), action)
            .map_err(ApiError::invalid)?;
        Ok(Json(
            net.as_ref()
                .map(|n| &n.view)
                .unwrap_or_else(|| empty_view()),
        )
        .into_response())
    })
    .await
    .map_err(ApiError::internal)?
}

pub(crate) async fn history(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<RoadHistory>,
) -> Result<Json<RoadUpdate>, ApiError> {
    commit(
        host,
        id,
        req.revision,
        if req.redo {
            ProjectAction::Redo
        } else {
            ProjectAction::Undo
        },
    )
    .await
}

pub(crate) async fn document(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let p = host.project(id).await?;
    let doc = p.read().await.source().clone();
    tokio::task::spawn_blocking(move || Ok(Json(doc).into_response()))
        .await
        .map_err(ApiError::internal)?
}

pub(crate) async fn xodr(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<XodrExport>, ApiError> {
    let p = host.project(id).await?;
    let doc = p.read().await.source().clone();
    tokio::task::spawn_blocking(move || doc.export_xodr().map(Json).map_err(ApiError::invalid))
        .await
        .map_err(ApiError::internal)?
}
