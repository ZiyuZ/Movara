//! Local development handoff only. Rebuild the authoring documents and start
//! new runs under the same URLs. No live driver inputs or physics state cross builds.
use super::{ApiError, Handle, Host, Project, runtime::SessionSpec};
use crate::folders::{Folder, Mount};
use movara_scene::RoadProject;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tokio::sync::RwLock;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
struct Handoff {
    projects: BTreeMap<Uuid, (u64, Box<RoadProject>)>,
    #[serde(default)]
    folders: BTreeMap<Uuid, std::path::PathBuf>,
    sessions: Vec<Arc<SessionSpec>>,
}

impl Host {
    pub async fn save_dev(&self, path: &Path) -> Result<(), ApiError> {
        let (projects, folders, sessions) = {
            let registry = self.registry.read().await;
            (
                registry.projects.clone(),
                registry
                    .mounts
                    .iter()
                    .filter_map(|(id, m)| match m {
                        Mount::Folder(dir) => Some((*id, dir.source.clone())),
                        Mount::Package(_) => None,
                    })
                    .collect(),
                registry.sessions.values().map(|h| h.spec.clone()).collect(),
            )
        };
        let mut state = Handoff {
            projects: BTreeMap::new(),
            folders,
            sessions,
        };
        for (id, project) in projects {
            let p = project.read().await;
            let doc = Box::new(p.source().clone());
            state.projects.insert(id, (p.traffic_revision, doc));
        }
        let bytes = serde_json::to_vec(&state).map_err(ApiError::internal)?;
        std::fs::write(path, bytes).map_err(ApiError::internal)
    }

    pub async fn restore_dev(&self, path: &Path) -> Result<(), ApiError> {
        let state: Handoff =
            serde_json::from_slice(&std::fs::read(path).map_err(ApiError::internal)?)
                .map_err(ApiError::internal)?;
        let mut projects = BTreeMap::new();
        for (id, (revision, doc)) in state.projects {
            let build = doc.build().map_err(ApiError::invalid)?;
            let mut p = Project::publish(id, doc, build)?;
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
                false,
                axum::body::Bytes::from_owner(project.view.clone()),
                project.map()?.clone(),
                self.workspace.clone(),
            )
            .map_err(ApiError::invalid)?;
            sessions.insert(id, handle);
        }
        let mut mounts = BTreeMap::new();
        for (id, path) in state.folders {
            if projects.contains_key(&id)
                && let Some(folder) = Folder::open(&path)?
            {
                mounts.insert(id, Mount::Folder(Arc::new(folder)));
            }
        }
        let registry = &mut *self.registry.write().await;
        registry.mounts = mounts;
        registry.projects = projects
            .into_iter()
            .map(|(id, p)| (id, Arc::new(RwLock::new(p))))
            .collect();
        registry.sessions = sessions;
        Ok(())
    }
}
