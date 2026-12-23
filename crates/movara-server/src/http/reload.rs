//! Local development handoff only. Rebuild the authoring documents and start
//! new runs under the same URLs. No live driver inputs or physics state cross builds.
use super::{ApiError, Handle, Host, Project, runtime::SessionSpec};
use movara_core::RoadNetwork;
use movara_scene::{PlanHistory, RoadProject};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tokio::sync::RwLock;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
enum Saved {
    Source(Box<RoadProject>),
    Package(Box<RoadNetwork>, Box<PlanHistory>),
}

#[derive(Serialize, Deserialize)]
struct Handoff {
    projects: BTreeMap<Uuid, (u64, Saved)>,
    sessions: Vec<Arc<SessionSpec>>,
}

impl Host {
    pub async fn save_dev(&self, path: &Path) -> Result<(), ApiError> {
        let (projects, sessions) = {
            let registry = self.registry.read().await;
            (
                registry.projects.clone(),
                registry.sessions.values().map(|h| h.spec.clone()).collect(),
            )
        };
        let mut state = Handoff {
            projects: BTreeMap::new(),
            sessions,
        };
        for (id, project) in projects {
            let p = project.read().await;
            let saved = match p.source() {
                Ok(doc) => Saved::Source(Box::new(doc.clone())),
                Err(_) => Saved::Package(
                    Box::new(p.map()?.network().clone()),
                    Box::new(p.traffic().clone()),
                ),
            };
            state.projects.insert(id, (p.traffic_revision, saved));
        }
        let bytes = serde_json::to_vec(&state).map_err(ApiError::internal)?;
        std::fs::write(path, bytes).map_err(ApiError::internal)
    }

    pub async fn restore_dev(&self, path: &Path) -> Result<(), ApiError> {
        let state: Handoff =
            serde_json::from_slice(&std::fs::read(path).map_err(ApiError::internal)?)
                .map_err(ApiError::internal)?;
        let mut projects = BTreeMap::new();
        for (id, (revision, source)) in state.projects {
            let mut p = match source {
                Saved::Source(doc) => {
                    let build = doc.build().map_err(ApiError::invalid)?;
                    Project::publish(id, doc, build)?
                }
                Saved::Package(net, history) => Project::package(id, *net, *history)?,
            };
            p.traffic_revision = revision;
            projects.insert(id, p);
        }
        let mut sessions = BTreeMap::new();
        for spec in state.sessions {
            let Some(project) = projects
                .get(&spec.project_id)
                .filter(|p| p.info.revision == spec.revision)
            else {
                eprintln!(
                    "Skipping session {}: original road revision unavailable",
                    spec.session_id
                );
                continue;
            };
            let id = spec.session_id;
            let (handle, _) = Handle::start(
                spec,
                project.view.clone(),
                project.map()?.clone(),
                self.workspace.clone(),
            )
            .map_err(ApiError::invalid)?;
            sessions.insert(id, handle);
        }
        let registry = &mut *self.registry.write().await;
        registry.projects = projects
            .into_iter()
            .map(|(id, p)| (id, Arc::new(RwLock::new(p))))
            .collect();
        registry.sessions = sessions;
        Ok(())
    }
}
