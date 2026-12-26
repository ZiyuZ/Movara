use crate::{ApiError, Host};
use axum::{
    Json,
    extract::{Path, State},
};
use movara_runtime::study::{TrialRequest, TrialResult};
use uuid::Uuid;

pub(crate) async fn run(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(req): Json<TrialRequest>,
) -> Result<Json<TrialResult>, ApiError> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let permit = SLOTS.acquire().await.map_err(ApiError::internal)?;
    let project = host.project(id).await?;
    let run = req.prepare(&*project.read().await)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        run()
    })
    .await
    .map_err(ApiError::internal)?
    .map(Json)
    .map_err(ApiError::invalid)
}
