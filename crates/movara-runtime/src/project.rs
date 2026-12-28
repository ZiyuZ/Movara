//! A published revision owns its authoring document, compiled indices and rendering snapshot.
use crate::{Error, roads::RoadState};
use movara_core::{CompiledMap, NetworkView, RoadNetwork, Vec3};
use movara_scene::{PlanHistory, RoadProject, SceneBuild};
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
    Blank {
        name: String,
    },
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct ProjectInfo {
    pub project_id: Uuid,
    pub revision: u64,
    pub editable: bool,
    pub name: String,
    pub driving_lanes: usize,
    pub entry_lanes: usize,
    pub exit_lanes: usize,
    pub signalized_junctions: usize,
    pub has_drive_guides: bool,
    #[cfg_attr(feature = "ts-export", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewpoints: Option<Vec<movara_scene::Viewpoint>>,
}

pub struct Project {
    pub info: ProjectInfo,
    pub state: Arc<RoadState>,
    pub map: Option<Arc<CompiledMap>>,
    pub traffic_revision: u64,
    pub view: Arc<[u8]>,
    document: Box<RoadProject>,
}

impl Project {
    pub fn load(source: Source) -> Result<Self, Error> {
        let id = Uuid::new_v4();
        let project = match source {
            Source::Path(_) => return Err(Error::invalid("Expected an in-memory map")),
            Source::Project(p) => p,
            Source::Xodr(xml) => {
                Box::new(RoadProject::from_xodr("OpenDRIVE", xml).map_err(Error::invalid)?)
            }
            Source::Blank { name } => {
                if name.trim().is_empty() {
                    return Err(Error::invalid("Enter a project name"));
                }
                Box::new(RoadProject::blank(name.trim().to_owned()))
            }
        };
        let build = project.build().map_err(Error::invalid)?;
        Self::publish(id, project, build)
    }

    pub fn publish(id: Uuid, project: Box<RoadProject>, build: SceneBuild) -> Result<Self, Error> {
        let mut state = RoadState::from_build(&project, &build)?;
        let net: Option<RoadNetwork> = build.network;
        let info = ProjectInfo {
            project_id: id,
            revision: state.revision,
            editable: state.editable,
            name: project.layout().name.clone(),
            has_drive_guides: project.traffic_history().has_drive_guides(),
            viewpoints: (!project.viewpoints.is_empty()).then(|| project.viewpoints.clone()),
            driving_lanes: net.as_ref().map_or(0, |n| n.driving_lanes.len()),
            entry_lanes: net.as_ref().map_or(0, |n| n.entry_lanes.len()),
            exit_lanes: net.as_ref().map_or(0, |n| n.exit_lanes.len()),
            signalized_junctions: net.as_ref().map_or(0, |n| n.signalized_junctions.len()),
        };
        let view = serde_json::to_vec(
            net.as_ref()
                .map(|n| &n.view)
                .unwrap_or_else(|| empty_view()),
        )
        .map_err(Error::internal)?
        .into();
        let map = net
            .map(CompiledMap::new)
            .transpose()
            .map_err(Error::invalid)?
            .map(Arc::new);
        if let Some(map) = &map {
            state.bind_conflicts(map);
        }
        Ok(Self {
            info,
            traffic_revision: 0,
            state: Arc::new(state),
            map,
            view,
            document: project,
        })
    }

    pub fn source(&self) -> &RoadProject {
        &self.document
    }
    pub fn map(&self) -> Result<&Arc<CompiledMap>, Error> {
        self.map
            .as_ref()
            .ok_or_else(|| Error::invalid("Draw a road first"))
    }
    pub fn traffic(&self) -> &PlanHistory {
        self.document.traffic_history()
    }
    pub fn traffic_mut(&mut self) -> &mut PlanHistory {
        self.document.traffic_history_mut()
    }
    pub fn replace_traffic(&mut self, history: PlanHistory) -> PlanHistory {
        self.info.has_drive_guides = history.has_drive_guides();
        std::mem::replace(self.traffic_mut(), history)
    }
}
pub fn empty_view() -> &'static NetworkView {
    static EMPTY: std::sync::LazyLock<NetworkView> = std::sync::LazyLock::new(|| NetworkView {
        bounds_min: Vec3::new(-100., -75., 0.),
        bounds_max: Vec3::new(100., 75., 0.),
        ..Default::default()
    });
    &EMPTY
}
