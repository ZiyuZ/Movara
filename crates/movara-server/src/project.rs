//! Immutable map resources and an independent traffic edit history.
use axum::body::Bytes;
use movara_core::{CompiledMap, RoadNetwork, parse_xodr};
use movara_scene::RoadProject;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Path(PathBuf),
    Project(
        #[cfg_attr(feature = "ts-export", ts(type = "Record<string, unknown>"))] Box<RoadProject>,
    ),
    Xodr(String),
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct ProjectInfo {
    pub project_id: Uuid,
    pub revision: u64,
    pub name: String,
    pub driving_lanes: usize,
    pub entry_lanes: usize,
    pub exit_lanes: usize,
    pub signalized_junctions: usize,
}

pub(crate) struct Project {
    pub info: ProjectInfo,
    pub map: Arc<CompiledMap>,
    pub view: Bytes,
    pub history: tokio::sync::RwLock<movara_scene::PlanHistory>,
}

impl Project {
    pub fn load(source: Source) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let source = match source {
            Source::Path(path) if path.to_string_lossy().ends_with(".movara.json") => {
                Source::Project(serde_json::from_slice(&std::fs::read(path)?)?)
            }
            other => other,
        };
        let (revision, network, history) = match source {
            Source::Path(path) => (0, movara_scene::load_network(&path)?, Default::default()),
            Source::Project(project) => (
                project.base().revision,
                project.compile()?.ok_or("The project contains no roads")?,
                project.into_plan_history(),
            ),
            Source::Xodr(xml) => (
                0,
                RoadNetwork::from_xodr(&parse_xodr(&xml)?, 2.5)?,
                Default::default(),
            ),
        };
        let info = ProjectInfo {
            project_id: Uuid::new_v4(),
            revision,
            name: network.name.clone(),
            driving_lanes: network.driving_lanes.len(),
            entry_lanes: network.entry_lanes.len(),
            exit_lanes: network.exit_lanes.len(),
            signalized_junctions: network.signalized_junctions.len(),
        };
        let view = serde_json::to_vec(&network.view)?.into();
        Ok(Self {
            info,
            map: Arc::new(CompiledMap::new(network)?),
            view,
            history: history.into(),
        })
    }
}
