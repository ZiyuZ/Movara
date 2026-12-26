//! Workspace notifications and one-shot, client-bound viewport calls.
use crate::{ApiError, Host, TrafficVersion};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{broadcast, mpsc, oneshot};
use uuid::Uuid;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceMode {
    Road,
    Traffic,
    Simulate,
    Drive,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    Auto,
    #[serde(rename = "2d")]
    Map,
    #[serde(rename = "3d")]
    Street,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CameraPreset {
    Fit,
    North,
    Chase,
    Hood,
    Free,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lighting {
    Performance,
    Balanced,
    High,
    Ultra,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scenery {
    Project,
    Procedural,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Windows {
    Auto,
    On,
    Off,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelQuality {
    Auto,
    Bundled,
    Geometry,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Zh,
    En,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum ViewCommand {
    GetState,
    OpenProject {
        project_id: Uuid,
    },
    OpenSession {
        session_id: Uuid,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        mode: Option<WorkspaceMode>,
    },
    SetMode {
        mode: WorkspaceMode,
    },
    SetProjection {
        projection: Projection,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        ortho: Option<bool>,
    },
    Camera {
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        preset: Option<CameraPreset>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        focus_road: Option<String>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        focus_junction: Option<String>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        focus_entity: Option<u64>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        eye: Option<[f64; 3]>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        target: Option<[f64; 3]>,
    },
    SetDisplay {
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        lighting: Option<Lighting>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        city: Option<bool>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        scenery: Option<Scenery>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        windows: Option<Windows>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        model_quality: Option<ModelQuality>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        theme: Option<Theme>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        language: Option<Language>,
    },
    Capture {
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        wait_ready: Option<bool>,
    },
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize, Serialize)]
pub struct ViewRequest {
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub client_id: Option<Uuid>,
    pub command: ViewCommand,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub timeout_ms: Option<u64>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ViewportState {
    pub project_id: Option<Uuid>,
    pub session_id: Option<Uuid>,
    pub mode: Option<WorkspaceMode>,
    pub projection: Option<Projection>,
    pub ortho: bool,
    pub backend: Option<String>,
    pub width: u32,
    pub height: u32,
    pub eye: Option<[f64; 3]>,
    pub target: Option<[f64; 3]>,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct ViewportInfo {
    pub client_id: Uuid,
    pub focused: bool,
    pub connected_at: u64,
    pub last_active: u64,
    #[serde(flatten)]
    pub state: ViewportState,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
#[serde(tag = "type")]
pub enum WorkspaceEvent {
    Connected {
        client_id: Uuid,
    },
    Refresh,
    ProjectListChanged,
    ProjectUpdated {
        project_id: Uuid,
        revision: u64,
    },
    TrafficUpdated {
        project_id: Uuid,
        version: TrafficVersion,
    },
    SessionListChanged,
    View {
        request_id: Uuid,
        command: ViewCommand,
        timeout_ms: u64,
    },
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(tag = "type")]
pub enum ViewportMessage {
    Focus {
        focused: bool,
        state: ViewportState,
    },
    ViewAck {
        request_id: Uuid,
        state: ViewportState,
    },
    ViewError {
        request_id: Uuid,
        message: String,
    },
}

struct Client {
    info: ViewportInfo,
    tx: mpsc::Sender<WorkspaceEvent>,
}
type Reply = Result<(ViewportState, Option<Bytes>), String>;
struct Pending {
    client: Uuid,
    capture: bool,
    reply: oneshot::Sender<Reply>,
}
#[derive(Default)]
struct Registry {
    clients: HashMap<Uuid, Client>,
    pending: HashMap<Uuid, Pending>,
}
#[derive(Clone)]
pub(crate) struct Workspace {
    registry: Arc<Mutex<Registry>>,
    events: broadcast::Sender<WorkspaceEvent>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            registry: Default::default(),
            events: broadcast::channel(128).0,
        }
    }
}
impl Workspace {
    pub fn publish(&self, event: WorkspaceEvent) {
        let _ = self.events.send(event);
    }
    pub fn count(&self) -> usize {
        self.registry.lock().unwrap().clients.len()
    }
    fn receive(&self, id: Uuid, message: ViewportMessage) {
        match message {
            ViewportMessage::Focus { focused, state } => {
                if let Some(client) = self.registry.lock().unwrap().clients.get_mut(&id) {
                    client.info.focused = focused;
                    client.info.state = state;
                    if focused {
                        client.info.last_active = now();
                    }
                }
            }
            // A late reply to a timed-out HTTP call does not close the workspace.
            ViewportMessage::ViewAck { request_id, state } => {
                let _ = self.resolve(request_id, id, Ok((state, None)));
            }
            ViewportMessage::ViewError {
                request_id,
                message,
            } => {
                let _ = self.resolve(request_id, id, Err(message));
            }
        }
    }
    fn resolve(&self, id: Uuid, client: Uuid, result: Reply) -> Result<(), ApiError> {
        let mut reg = self.registry.lock().unwrap();
        let call = reg
            .pending
            .get(&id)
            .ok_or_else(|| ApiError::conflict("Unknown or expired viewport request"))?;
        if call.client != client
            || result
                .as_ref()
                .is_ok_and(|(_, png)| png.is_some() != call.capture)
        {
            return Err(ApiError::conflict("Viewport response mismatch"));
        }
        if let Ok((state, _)) = &result
            && let Some(c) = reg.clients.get_mut(&client)
        {
            c.info.state = state.clone();
        }
        let call = reg.pending.remove(&id).unwrap();
        call.reply
            .send(result)
            .map_err(|_| ApiError::conflict("Viewport request cancelled"))
    }
}
// Release the slot even when the HTTP caller aborts the request.
struct Call(Workspace, Uuid);
impl Drop for Call {
    fn drop(&mut self) {
        self.0.registry.lock().unwrap().pending.remove(&self.1);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
async fn serve(mut socket: WebSocket, ws: Workspace) {
    let id = Uuid::new_v4();
    let mut changes = ws.events.subscribe();
    let (tx, mut requests) = mpsc::channel(16);
    let info = ViewportInfo {
        client_id: id,
        connected_at: now(),
        last_active: now(),
        focused: false,
        state: Default::default(),
    };
    ws.registry
        .lock()
        .unwrap()
        .clients
        .insert(id, Client { info, tx });
    let mut initial = Some(WorkspaceEvent::Connected { client_id: id });
    loop {
        let event = if let Some(event) = initial.take() {
            event
        } else {
            tokio::select! {
                msg = socket.recv() => {
                    match msg {
                        Some(Ok(Message::Text(text))) => {
                            let Ok(reply) = serde_json::from_str(&text) else { break };
                            ws.receive(id, reply);
                        }
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                        _ => break,
                    }
                    continue
                }
                Some(request) = requests.recv() => request,
                change = changes.recv() => change.unwrap_or(WorkspaceEvent::Refresh),
            }
        };
        let data = serde_json::to_string(&event).unwrap();
        if !matches!(
            tokio::time::timeout(
                Duration::from_secs(10),
                socket.send(Message::Text(data.into()))
            )
            .await,
            Ok(Ok(()))
        ) {
            break;
        }
    }
    let mut reg = ws.registry.lock().unwrap();
    reg.clients.remove(&id);
    reg.pending.retain(|_, p| p.client != id);
}

async fn clients(State(host): State<Host>) -> Json<Vec<ViewportInfo>> {
    Json(
        host.workspace
            .registry
            .lock()
            .unwrap()
            .clients
            .values()
            .map(|c| c.info.clone())
            .collect(),
    )
}
async fn view(
    State(host): State<Host>,
    Json(req): Json<ViewRequest>,
) -> Result<Response, ApiError> {
    let timeout_ms = req.timeout_ms.unwrap_or(15000).clamp(1, 120000);
    let id = Uuid::new_v4();
    let (reply, rx) = oneshot::channel();
    let ws = host.workspace;
    {
        let mut reg = ws.registry.lock().unwrap();
        let c = match req.client_id {
            Some(key) => reg.clients.get(&key),
            None => reg
                .clients
                .values()
                .max_by_key(|c| (c.info.focused, c.info.last_active)),
        }
        .ok_or_else(|| ApiError::conflict("No active browser viewport connected"))?;
        let client = c.info.client_id;
        if reg.pending.values().filter(|p| p.client == client).count() >= 16 {
            return Err(ApiError::conflict("Too many pending viewport requests"));
        }
        let capture = matches!(req.command, ViewCommand::Capture { .. });
        c.tx.try_send(WorkspaceEvent::View {
            request_id: id,
            command: req.command,
            timeout_ms,
        })
        .map_err(|_| ApiError::conflict("Viewport busy or disconnected"))?;
        reg.pending.insert(
            id,
            Pending {
                client,
                capture,
                reply,
            },
        );
    }
    let _call = Call(ws, id);
    let (state, image) = tokio::time::timeout(Duration::from_millis(timeout_ms), rx)
        .await
        .map_err(|_| ApiError::conflict("Viewport timed out"))?
        .map_err(|_| ApiError::conflict("Viewport disconnected"))?
        .map_err(ApiError::invalid)?;
    if let Some(bytes) = image {
        let meta = serde_json::to_string(&state).map_err(ApiError::internal)?;
        Ok((
            [
                ("content-type", "image/png"),
                ("x-movara-viewport", &meta),
                ("cache-control", "no-store"),
            ],
            bytes,
        )
            .into_response())
    } else {
        Ok(Json(state).into_response())
    }
}
async fn capture(
    State(host): State<Host>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<StatusCode, ApiError> {
    if headers.get(CONTENT_TYPE).is_none_or(|v| v != "image/png")
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || !bytes.ends_with(b"IEND\xaeB\x60\x82")
        || bytes.len() < 57
    {
        return Err(ApiError::invalid("Expected PNG image"));
    }
    let header = |name: &'static str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::invalid(name))
    };
    let client = Uuid::parse_str(header("x-movara-client")?).map_err(ApiError::invalid)?;
    let state: ViewportState =
        serde_json::from_str(header("x-movara-viewport")?).map_err(ApiError::invalid)?;
    if state.width.to_be_bytes() != bytes[16..20] || state.height.to_be_bytes() != bytes[20..24] {
        return Err(ApiError::invalid("PNG size mismatch"));
    }
    host.workspace
        .resolve(id, client, Ok((state, Some(bytes))))?;
    Ok(StatusCode::NO_CONTENT)
}
pub(crate) fn routes() -> Router<Host> {
    Router::new()
        .route(
            "/api/workspace/ws",
            get(|State(h): State<Host>, ws: WebSocketUpgrade| async move {
                ws.max_message_size(65536)
                    .on_upgrade(move |socket| serve(socket, h.workspace))
            }),
        )
        .route("/api/workspace/clients", get(clients))
        .route("/api/workspace/view", post(view))
        .route(
            "/api/workspace/captures/{request_id}",
            post(capture).layer(DefaultBodyLimit::max(20 * 1024 * 1024)),
        )
}
