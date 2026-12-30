//! In-memory workspace owned by a single browser worker. No clocks or I/O in WASM.
mod live;

use live::Live;
use movara_runtime::{
    package::{self, Import, Media},
    project::Project,
    protocol::{HealthResponse, PROTOCOL_VERSION, SessionRequest},
    roads::{self, RoadEdits, RoadHistory, RoadUpdate},
    study::TrialRequest,
    traffic::{self, Change, HistoryRequest, TrafficVersion, TrafficWrite},
};
use movara_scene::ProjectAction;
use serde::Serialize;
use serde_json::from_str;
use std::collections::BTreeMap;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn encode(value: impl Serialize) -> Result<String> {
    Ok(serde_json::to_string(&value)?)
}

#[wasm_bindgen]
#[derive(Default)]
pub struct Engine {
    projects: BTreeMap<Uuid, Project>,
    media: BTreeMap<Uuid, Media>,
    sessions: BTreeMap<Uuid, Live>,
}

#[wasm_bindgen]
impl Engine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    // Keep the frame opaque until it reaches the UI. The worker only needs the clock.
    pub fn realtime_dt(&self, id: &str) -> std::result::Result<f64, JsError> {
        let session = self
            .sessions
            .get(&Uuid::parse_str(id)?)
            .ok_or_else(|| JsError::new("Unknown session"))?;
        Ok(if session.info.running() {
            session.info.dt
        } else {
            0.
        })
    }

    pub fn import_package(
        &mut self,
        data: Vec<u8>,
        options: &str,
        progress: &js_sys::Function,
    ) -> std::result::Result<String, JsError> {
        let choice: Import = from_str(options)?;
        let target = if let Some(id) = choice.target {
            let base = self
                .projects
                .get(&id)
                .ok_or_else(|| JsError::new("Unknown project"))?;
            Some((
                choice.target_document(base)?,
                self.media.get(&id).cloned().unwrap_or_default(),
            ))
        } else {
            None
        };
        let (project, media) = package::open(data.into(), choice.part, target, |stage| {
            let name = match stage {
                package::ImportStage::Check => "check",
                package::ImportStage::Build => "build",
                package::ImportStage::Traffic => "traffic",
            };
            let _ = progress.call1(&JsValue::UNDEFINED, &JsValue::from_str(name));
        })?;
        let id = project.info.project_id;
        let response = serde_json::to_string(&(&project.info, media.keys().collect::<Vec<_>>()))?;
        self.media.insert(id, media);
        self.projects.insert(id, project);
        Ok(response)
    }

    pub fn asset(&self, id: &str, key: &str) -> std::result::Result<Vec<u8>, JsError> {
        self.media
            .get(&Uuid::parse_str(id)?)
            .and_then(|m| m.get(key))
            .map(|b| b.to_vec())
            .ok_or_else(|| JsError::new("Missing package asset"))
    }

    pub fn request(
        &mut self,
        method: &str,
        path: &str,
        body: &str,
    ) -> std::result::Result<String, JsError> {
        self.dispatch(method, path, body)
            .map_err(|e| JsError::new(&e.to_string()))
    }
}

impl Engine {
    fn dispatch(&mut self, method: &str, path: &str, body: &str) -> Result<String> {
        let parts = path.split('/').collect::<Vec<_>>();
        match (method, parts.as_slice()) {
            ("GET", ["health"]) => encode(HealthResponse {
                status: "ok",
                protocol_version: PROTOCOL_VERSION,
                projects: self.projects.len(),
                sessions: self.sessions.len(),
                viewports: 1,
            }),
            ("GET", ["projects"]) => {
                encode(self.projects.values().map(|p| &p.info).collect::<Vec<_>>())
            }
            ("POST", ["projects"]) => {
                let project = Project::load(from_str(body)?)?;
                let response = encode(&project.info)?;
                self.projects.insert(project.info.project_id, project);
                Ok(response)
            }
            ("DELETE", ["projects", id]) => {
                let id = id.parse()?;
                self.media.remove(&id);
                self.projects.remove(&id);
                encode(())
            }
            (_, ["projects", id, tail @ ..]) => {
                let project = self
                    .projects
                    .get_mut(&id.parse()?)
                    .ok_or("Unknown project")?;
                project_request(project, method, tail, body)
            }
            ("GET", ["sessions"]) => {
                encode(self.sessions.values().map(|s| &s.info).collect::<Vec<_>>())
            }
            ("POST", ["sessions"]) => {
                let req: SessionRequest = from_str(body)?;
                let p = self
                    .projects
                    .get(&req.project_id)
                    .ok_or("Unknown project")?;
                let mut live = Live::new(p, req)?;
                let response = encode(live.frame())?;
                self.sessions.insert(live.info.session_id, live);
                Ok(response)
            }
            ("DELETE", ["sessions", id]) => {
                self.sessions.remove(&id.parse()?);
                encode(())
            }
            (_, ["sessions", id, tail @ ..]) => self
                .sessions
                .get_mut(&id.parse()?)
                .ok_or("Unknown session")?
                .request(method, tail, body),
            _ => Err("Unknown workspace operation".into()),
        }
    }
}

fn project_request(p: &mut Project, method: &str, tail: &[&str], body: &str) -> Result<String> {
    match (method, tail) {
        ("GET", ["network-view"]) => Ok(std::str::from_utf8(&p.view)?.into()),
        ("GET", ["road-state"]) => encode(&p.state),
        ("GET", ["export", "project"]) => encode(p.source()),
        ("GET", ["export", "xodr"]) => encode(p.source().export_xodr()?),
        ("GET", ["review", "tapers"]) => {
            #[derive(serde::Deserialize)]
            struct Query {
                design_kmh: u16,
                revision: u64,
            }
            let query: Query = from_str(body)?;
            roads::check_revision(p, Some(query.revision))?;
            encode(roads::review_tapers(p.source(), query.design_kmh)?)
        }
        ("POST", ["edits" | "history"]) => {
            let (revision, action, preview) = if tail[0] == "edits" {
                let req: RoadEdits = from_str(body)?;
                (req.revision, ProjectAction::Apply(req.edits), req.preview)
            } else {
                let req: RoadHistory = from_str(body)?;
                (
                    req.revision,
                    if req.redo {
                        ProjectAction::Redo
                    } else {
                        ProjectAction::Undo
                    },
                    false,
                )
            };
            let doc = roads::candidate(p, revision)?;
            let next = roads::transact(p.info.project_id, doc, action, p.traffic_revision)?;
            if preview {
                return Ok(std::str::from_utf8(&next.view)?.into());
            }
            *p = next;
            encode(RoadUpdate {
                info: p.info.clone(),
                state: p.state.clone(),
            })
        }
        ("GET", ["traffic-plans"]) => {
            encode(traffic::plan_state(p.map()?, p.traffic(), p.version())?)
        }
        ("PUT", ["traffic-plans"]) | ("POST", ["traffic-plans", "history"]) => {
            let (version, change) = if method == "PUT" {
                let req: TrafficWrite = from_str(body)?;
                (req.version, Change::Set(req.plans))
            } else {
                let req: HistoryRequest = from_str(body)?;
                (req.version, Change::History(req.redo))
            };
            p.check_version(version)?;
            let next = TrafficVersion {
                traffic_revision: version.traffic_revision + 1,
                ..version
            };
            let (history, response) =
                traffic::change_plans(p.map()?.clone(), p.traffic().clone(), next, change)?;
            p.replace_traffic(history);
            p.traffic_revision = next.traffic_revision;
            encode(response)
        }
        ("POST", ["route-preview"]) => encode(traffic::route(p.map()?, from_str(body)?)?),
        ("POST", ["walk-preview"]) => encode(traffic::walk(p.map()?.clone(), from_str(body)?)?),
        ("POST", ["review", "signals", id]) => encode(traffic::signal_review(
            p.map()?,
            id.parse()?,
            from_str(body)?,
        )?),
        ("POST", ["signal-cycle", id]) => {
            encode(traffic::cycle(p.map()?, id.parse()?, from_str(body)?)?)
        }
        ("POST", ["safety-trial"]) => encode(from_str::<TrialRequest>(body)?.prepare(p)?()?),
        _ => Err("Unknown project operation".into()),
    }
}
