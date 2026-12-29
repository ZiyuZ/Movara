#[cfg(all(unix, debug_assertions))]
mod reload;

use crate::{
    folders::{self, Folder, Mount},
    project::{Project, ProjectInfo, Source},
    protocol::*,
    roads,
    runtime::{self, Action, Handle, Snapshot},
    scenario::ScenarioConfig,
    traffic, ws,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State, WebSocketUpgrade},
    http::{
        HeaderValue, Method, StatusCode, Uri,
        header::{CONTENT_TYPE, ORIGIN},
    },
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::{RwLock, oneshot};
use tower_http::cors::{AllowOrigin, CorsLayer};
use uuid::Uuid;

#[derive(Debug)]
pub struct ApiError(StatusCode, String);

impl ApiError {
    pub(crate) fn conflict(reason: impl ToString) -> Self {
        Self(StatusCode::CONFLICT, reason.to_string())
    }
    pub(crate) fn invalid(reason: impl ToString) -> Self {
        Self(StatusCode::BAD_REQUEST, reason.to_string())
    }
    fn missing() -> Self {
        Self(StatusCode::NOT_FOUND, "Unknown project or session".into())
    }
    pub(crate) fn internal(reason: impl ToString) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, reason.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for ApiError {}

impl From<movara_runtime::Error> for ApiError {
    fn from(err: movara_runtime::Error) -> Self {
        use movara_runtime::Error;
        match err {
            Error::Invalid(s) => Self::invalid(s),
            Error::Conflict(s) => Self::conflict(s),
            Error::Internal(s) => Self::internal(s),
        }
    }
}

#[derive(Default)]
struct Registry {
    projects: BTreeMap<Uuid, Arc<RwLock<Project>>>,
    mounts: BTreeMap<Uuid, Mount>,
    sessions: BTreeMap<Uuid, Handle>,
}

#[derive(Clone)]
pub struct Host {
    pub(crate) workspace: crate::workspace::Workspace,
    pub(crate) assets: Arc<crate::assets::Library>,
    registry: Arc<RwLock<Registry>>,
    mode: Mode,
    dt: f64,
    scenario: Option<Arc<ScenarioConfig>>,
}

impl Host {
    pub fn with_assets(mut self, root: &std::path::Path) -> std::io::Result<Self> {
        self.assets = Arc::new(crate::assets::Library::new(root)?);
        Ok(self)
    }
    pub fn new(mode: Mode, dt: f64, scenario: Option<ScenarioConfig>) -> Result<Self, ApiError> {
        runtime::period(dt).map_err(ApiError::invalid)?;
        if let Some(config) = &scenario {
            config.validate().map_err(ApiError::invalid)?;
        }
        Ok(Self {
            registry: Default::default(),
            workspace: Default::default(),
            assets: Default::default(),
            mode,
            dt,
            scenario: scenario.map(Arc::new),
        })
    }

    pub async fn load(&self, source: Source) -> Result<ProjectInfo, ApiError> {
        let (source, mount) = if let Source::Path(path) = source {
            let (path, mount) = tokio::task::spawn_blocking(move || {
                let path = folders::resolve_project_path(path)?;
                let mount = Folder::open(&path)?.map(|f| Mount::Folder(Arc::new(f)));
                Ok::<_, ApiError>((path, mount))
            })
            .await
            .map_err(ApiError::internal)??;
            if path
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".movara.zip")
            {
                return crate::package::open_path(self, &path).await;
            }
            (Source::Path(path), mount)
        } else {
            (source, None)
        };
        let project = tokio::task::spawn_blocking(move || {
            let source = match source {
                Source::Path(path) if path.to_string_lossy().ends_with(".movara.json") => {
                    Source::Project(
                        serde_json::from_slice(&std::fs::read(path).map_err(ApiError::invalid)?)
                            .map_err(ApiError::invalid)?,
                    )
                }
                Source::Path(path) if path.extension().is_some_and(|e| e == "xodr") => {
                    Source::Project(Box::new(
                        movara_scene::RoadProject::import_xodr(&path).map_err(ApiError::invalid)?,
                    ))
                }
                Source::Path(path) => {
                    return Err(ApiError::invalid(format!(
                        "unsupported map source: {}",
                        path.display()
                    )));
                }
                other => other,
            };
            Project::load(source).map_err(ApiError::from)
        })
        .await
        .map_err(ApiError::internal)??;
        Ok(self.publish_project(project, mount).await)
    }

    pub(crate) async fn mount(&self, id: Uuid) -> Option<Mount> {
        self.registry.read().await.mounts.get(&id).cloned()
    }

    #[cfg(test)]
    pub(crate) async fn package_media(&self, id: Uuid) -> Option<crate::package::Media> {
        self.mount(id).await?.snapshot().ok()
    }

    pub(crate) async fn publish_project(
        &self,
        project: Project,
        media: Option<Mount>,
    ) -> ProjectInfo {
        let info = project.info.clone();
        let mut registry = self.registry.write().await;
        if let Some(assets) = media {
            registry.mounts.insert(info.project_id, assets);
        }
        registry
            .projects
            .insert(info.project_id, Arc::new(RwLock::new(project)));
        drop(registry);
        self.workspace
            .publish(crate::workspace::WorkspaceEvent::ProjectListChanged);
        info
    }

    pub(crate) async fn project(&self, id: Uuid) -> Result<Arc<RwLock<Project>>, ApiError> {
        self.registry
            .read()
            .await
            .projects
            .get(&id)
            .cloned()
            .ok_or_else(ApiError::missing)
    }

    pub async fn create(&self, request: SessionRequest) -> Result<Snapshot, ApiError> {
        let id = request.project_id;
        let project = self.project(id).await?;
        let project = project.read().await;
        let map = project.map()?.clone();
        let view = axum::body::Bytes::from_owner(project.view.clone());
        let revision = project.info.revision;
        let scenario = request.initial(&project, self.scenario.as_ref())?;
        drop(project);
        let dt = request.dt.unwrap_or(self.dt);
        let mode = request.mode.unwrap_or(self.mode);
        let workspace = self.workspace.clone();
        let (handle, first) = tokio::task::spawn_blocking(move || {
            Handle::start(
                Arc::new(runtime::SessionSpec {
                    session_id: Uuid::new_v4(),
                    project_id: id,
                    revision,
                    mode,
                    dt,
                    initial: scenario,
                    wait_for_client: request.wait_for_client.unwrap_or_default(),
                }),
                request.start_paused.unwrap_or_default(),
                view,
                map,
                workspace,
            )
        })
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::invalid)?;
        self.registry
            .write()
            .await
            .sessions
            .insert(handle.spec.session_id, handle);
        self.workspace
            .publish(crate::workspace::WorkspaceEvent::SessionListChanged);
        Ok(first)
    }

    async fn session(&self, id: Uuid) -> Result<Handle, ApiError> {
        self.registry
            .read()
            .await
            .sessions
            .get(&id)
            .cloned()
            .ok_or_else(ApiError::missing)
    }

    pub fn router(self, allow_origin: Option<HeaderValue>) -> Router {
        // CORS controls response visibility only. Check Origin on upgrades and writes too.
        let allowed = move |origin: &HeaderValue| {
            if let Some(value) = &allow_origin {
                return value == origin;
            }
            origin
                .to_str()
                .ok()
                .and_then(|s| s.parse::<Uri>().ok())
                .is_some_and(|uri| {
                    matches!(uri.scheme_str(), Some("http" | "https"))
                        && matches!(uri.host(), Some("localhost" | "127.0.0.1" | "[::1]"))
                })
        };
        let check = allowed.clone();
        let cors = CorsLayer::new()
            .allow_origin(AllowOrigin::predicate(move |value, _| allowed(value)))
            .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
            .allow_headers([
                CONTENT_TYPE,
                "x-movara-client".parse().unwrap(),
                "x-movara-viewport".parse().unwrap(),
            ])
            .expose_headers([axum::http::HeaderName::from_static("x-movara-viewport")]);
        Router::new()
            .merge(crate::assets::routes(self.assets.clone()))
            .merge(crate::workspace::routes())
            .route("/api/sessions/{id}/events", get(event_definitions))
            .route("/api/sessions/{id}/wait-trace/{entity_id}", get(wait_trace))
            .route("/api/health", get(health))
            .route("/api/local-projects", get(folders::index))
            .route("/api/projects", get(projects).post(load))
            .route("/api/projects/{id}/network-view", get(view))
            .route("/api/projects/{id}/road-state", get(roads::state))
            .route(
                "/api/projects/{id}/signal-cycle/{junction}",
                post(traffic::signal_cycle),
            )
            .route(
                "/api/projects/{id}/review/signals/{junction}",
                post(traffic::review_signals),
            )
            .route("/api/projects/{id}/review/tapers", get(roads::tapers))
            .route("/api/projects/{id}/review/lanes", post(roads::lanes))
            .route("/api/projects/{id}/edits", post(roads::edits))
            .route("/api/projects/{id}/history", post(roads::history))
            .route("/api/projects/{id}/export/project", get(roads::document))
            .route("/api/projects/{id}/export/xodr", get(roads::xodr))
            .route("/api/sessions/{id}/network-view", get(session_view))
            .route(
                "/api/projects/{id}/traffic-plans",
                get(traffic::get).put(traffic::put),
            )
            .route(
                "/api/projects/{id}/traffic-plans/history",
                post(traffic::history),
            )
            .route("/api/projects/{id}/safety-trial", post(crate::study::run))
            .route("/api/projects/{id}/route-preview", post(traffic::preview))
            .route(
                "/api/projects/{id}/walk-preview",
                post(traffic::walk_preview),
            )
            .route("/api/projects/{id}", delete(unload))
            .route("/api/sessions", get(sessions).post(create))
            .route("/api/sessions/{id}", get(get_session).delete(close))
            .route("/api/sessions/{id}/reset", post(reset))
            .route("/api/sessions/{id}/ws", get(upgrade))
            .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
            .merge(crate::package::routes())
            .layer(cors)
            .layer(middleware::from_fn(
                move |req: axum::extract::Request, next: Next| {
                    let denied = req.headers().get(ORIGIN).is_some_and(|v| !check(v));
                    async move {
                        if denied {
                            return ApiError(StatusCode::FORBIDDEN, "Origin not allowed".into())
                                .into_response();
                        }
                        next.run(req).await
                    }
                },
            ))
            .with_state(self)
    }
}

async fn health(State(host): State<Host>) -> Json<HealthResponse> {
    let reg = host.registry.read().await;
    Json(HealthResponse {
        status: "ok",
        protocol_version: PROTOCOL_VERSION,
        projects: reg.projects.len(),
        sessions: reg.sessions.len(),
        viewports: host.workspace.count(),
    })
}

async fn projects(State(host): State<Host>) -> Json<Vec<ProjectInfo>> {
    let projects: Vec<_> = host
        .registry
        .read()
        .await
        .projects
        .values()
        .cloned()
        .collect();
    let mut infos = Vec::with_capacity(projects.len());
    for project in projects {
        infos.push(project.read().await.info.clone());
    }
    Json(infos)
}

async fn load(
    State(host): State<Host>,
    Json(source): Json<Source>,
) -> Result<impl IntoResponse, ApiError> {
    Ok((StatusCode::CREATED, Json(host.load(source).await?)))
}

async fn view(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    let project = host.project(id).await?;
    let project = project.read().await;
    Ok((
        [(CONTENT_TYPE, "application/json")],
        axum::body::Bytes::from_owner(project.view.clone()),
    ))
}

async fn unload(State(host): State<Host>, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let mut registry = host.registry.write().await;
    let project = registry
        .projects
        .remove(&id)
        .ok_or_else(ApiError::missing)?;
    registry.mounts.remove(&id);
    drop(registry);
    drop(project);
    host.workspace
        .publish(crate::workspace::WorkspaceEvent::ProjectListChanged);
    Ok(StatusCode::NO_CONTENT)
}

async fn event_definitions(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<movara_core::ScenarioEvent>>, ApiError> {
    let (reply, rx) = oneshot::channel();
    host.session(id)
        .await?
        .tx
        .send(Action::EventDefinitions(reply))
        .await
        .map_err(|_| ApiError::missing())?;
    Ok(Json(rx.await.map_err(ApiError::internal)?))
}

async fn wait_trace(
    State(host): State<Host>,
    Path((id, entity)): Path<(Uuid, u64)>,
) -> Result<Json<movara_core::simulation::WaitTrace>, ApiError> {
    let (reply, rx) = oneshot::channel();
    host.session(id)
        .await?
        .tx
        .send(Action::WaitTrace { entity, reply })
        .await
        .map_err(|_| ApiError::missing())?;
    Ok(Json(
        rx.await
            .map_err(ApiError::internal)?
            .map_err(ApiError::invalid)?,
    ))
}
async fn sessions(State(host): State<Host>) -> Json<Vec<SessionInfo>> {
    Json(
        host.registry
            .read()
            .await
            .sessions
            .values()
            .map(|h| h.frame().info.clone())
            .collect(),
    )
}

async fn create(
    State(host): State<Host>,
    Json(request): Json<SessionRequest>,
) -> Result<impl IntoResponse, ApiError> {
    Ok((StatusCode::CREATED, Json(host.create(request).await?)))
}

async fn get_session(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<Json<Snapshot>, ApiError> {
    Ok(Json(host.session(id).await?.frame()))
}

async fn reset(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Json(request): Json<ResetRequest>,
) -> Result<Json<Snapshot>, ApiError> {
    let (reply, rx) = oneshot::channel();
    host.session(id)
        .await?
        .tx
        .send(Action::Reset {
            run_id: request.run_id,
            reply,
        })
        .await
        .map_err(|_| ApiError::missing())?;
    Ok(Json(
        rx.await
            .map_err(ApiError::internal)?
            .map_err(ApiError::invalid)?,
    ))
}

async fn close(State(host): State<Host>, Path(id): Path<Uuid>) -> Result<StatusCode, ApiError> {
    let handle = host.session(id).await?;
    let permit = handle.tx.reserve().await.map_err(|_| ApiError::missing())?;
    let (reply, rx) = oneshot::channel();
    host.registry
        .write()
        .await
        .sessions
        .remove(&id)
        .ok_or_else(ApiError::missing)?;
    permit.send(Action::Close(reply));
    host.workspace
        .publish(crate::workspace::WorkspaceEvent::SessionListChanged);
    rx.await.map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ClientQuery {
    role: ClientRole,
    /// Limit this socket's entity stream to a horizontal radius around the ego.
    ego_radius_m: Option<std::num::NonZeroU32>,
}

async fn upgrade(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    Query(query): Query<ClientQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let handle = host.session(id).await?;
    // Controllers and precision observers keep every lockstep barrier.
    let latest = (query.role == ClientRole::Observer).then_some(ws::LATEST_VIEWPORT_PROTOCOL);
    Ok(ws
        .protocols(latest.into_iter().chain([ws::VIEWPORT_PROTOCOL]))
        .on_upgrade(move |socket| ws::serve(socket, handle, query.role, query.ego_radius_m)))
}

async fn session_view(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse, ApiError> {
    Ok((
        [(CONTENT_TYPE, "application/json")],
        host.session(id).await?.view,
    ))
}
