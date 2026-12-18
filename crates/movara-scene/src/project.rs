//! A saved project owns the layout. Original files are retained for provenance only.
mod reference;
pub(crate) mod roundabout;
mod streets;
pub mod traffic;
use crate::{
    invalid,
    road_project::{JunctionDelta, JunctionIds, section},
};
use movara_core::road_layout::{LaneSpeed, ReferenceControl, RoadSpec, RoadTangent, RoadType};
use movara_core::{CoreError, RoadLayout, RoadNetwork, parse_xodr};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};
pub use streets::{LanePort, LaneReview, RuleProposal, RuleStatus};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRevision {
    pub project_id: Uuid,
    pub revision: u64,
}

#[derive(Debug)]
pub enum ProjectAction {
    Apply(Vec<LayoutEdit>),
    Undo,
    Redo,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
}

// Restoring deleted sites cannot be inferred from the inverse path alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum HistoryEntry {
    Edits(Vec<LayoutEdit>),
    Tracked {
        edits: Vec<LayoutEdit>,
        junction_ids: JunctionDelta,
    },
}

impl HistoryEntry {
    fn parts(&self) -> (&[LayoutEdit], Option<&JunctionDelta>) {
        match self {
            Self::Edits(edits) => (edits, None),
            Self::Tracked {
                edits,
                junction_ids,
            } => (edits, Some(junction_ids)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadProject {
    version: u32,
    project_id: Uuid,
    revision: u64,
    cloned_from: Option<ProjectRevision>,
    #[serde(deserialize_with = "read_layout")]
    layout: RoadLayout,
    source: Option<Arc<SourceDocument>>,
    history: History,
    #[serde(default, skip_serializing_if = "traffic::PlanHistory::is_default")]
    traffic: traffic::PlanHistory,
    #[serde(default, skip_serializing_if = "JunctionIds::is_empty")]
    junction_ids: JunctionIds,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    controls: BTreeMap<String, JunctionSettings>,
}

// A running editor may hand a saved automatic crosswalk template to a
// restarted host. Keep the junction setting and leave manual objects intact.
fn extract_junction_width(road: &mut RoadSpec) {
    if road.auto_junctions
        && road
            .objects
            .first()
            .is_some_and(|o| o.id == format!("walk-{}", road.id))
    {
        road.junction_crosswalk_width = Some(road.objects.remove(0).width);
    }
}
fn read_layout<'de, D: serde::Deserializer<'de>>(input: D) -> Result<RoadLayout, D::Error> {
    let mut layout = RoadLayout::deserialize(input)?;
    for road in &mut layout.roads {
        extract_junction_width(road);
    }
    Ok(layout)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "format", deny_unknown_fields)]
enum SourceDocument {
    Polyline {
        points: Vec<[f64; 2]>,
        fit: crate::FitReport,
    },
    OpenDrive {
        revision: [u16; 2],
        sha256: String,
        xml: String,
        source_only: BTreeMap<String, usize>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
    },
}

mod signals;
pub use signals::{RoadObjectSettings, SignalSettings};
mod commands;
pub use commands::*;
mod access;
pub use access::{AccessMovement, AccessPreview};
mod build;
mod topology;
mod vertical;
pub use build::{RoadSpan, SceneBuild, TurnAdjustment};
pub use topology::*;
pub use vertical::ProfileGuide;
/// Select initial anchors at well-separated primitive seams and subdivide long spans.
pub fn import_controls(road: &RoadSpec) -> Vec<ReferenceControl> {
    let mut result = Vec::new();
    let mut start = 0.;
    for end in road
        .geometries
        .iter()
        .skip(1)
        .map(|g| g.s)
        .chain([road.length])
    {
        if end != road.length && (end - start < 10. || road.length - end < 10.) {
            continue;
        }
        let count = (((end - start) / 50.).ceil() as usize).clamp(
            if start == 0. && end == road.length {
                2
            } else {
                1
            },
            4096,
        );
        for i in 1..=count {
            if i == count && end == road.length {
                break;
            }
            let s = if i == count {
                end
            } else {
                start + (end - start) * (i as f64 / count as f64)
            };
            result.push(ReferenceControl { s, dx: 0., dy: 0. });
        }
        start = end;
    }
    result
}

impl RoadProject {
    pub fn blank(name: String) -> Self {
        Self {
            version: 2,
            project_id: Uuid::new_v4(),
            revision: 0,
            cloned_from: None,
            history: History::default(),
            traffic: Default::default(),
            junction_ids: JunctionIds::default(),
            controls: BTreeMap::new(),
            layout: RoadLayout {
                name,
                ..Default::default()
            },
            source: None,
        }
    }

    pub fn import_xodr(path: &Path) -> Result<Self, CoreError> {
        let xml = String::from_utf8(crate::read(path)?).map_err(invalid)?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        Self::from_xodr(&name, xml).map_err(|e| invalid(format!("{}: {e}", path.display())))
    }

    /// Parse uploaded XML without interpreting the client's file name as a server path.
    pub fn from_xodr(name: &str, xml: String) -> Result<Self, CoreError> {
        let mut map = parse_xodr(&xml)?;
        if map.layout.roads.is_empty() {
            return Err(invalid("OpenDRIVE input contains no roads"));
        }
        if map.layout.name.trim().is_empty() {
            map.layout.name = name.to_owned();
        }
        for road in &mut map.layout.roads {
            road.reference_controls = import_controls(road);
        }
        map.layout.divided_roads = corridor::recognize(&map.layout);
        Ok(Self {
            layout: map.layout,
            source: Some(Arc::new(SourceDocument::OpenDrive {
                revision: [map.rev_major, map.rev_minor],
                sha256: format!("{:x}", Sha256::digest(xml.as_bytes())),
                xml,
                source_only: map.source_only,
                warnings: map.warnings,
            })),
            ..Self::blank(String::new())
        })
    }

    /// Import one planar survey run. Never refit an existing analytic road.
    pub fn from_polyline(
        name: &str,
        points: Vec<[f64; 2]>,
        tolerance_m: f64,
    ) -> Result<Self, CoreError> {
        let (road, fit) = crate::road_project::fit_street(&points, tolerance_m)?;
        let mut project = Self::blank(name.to_owned());
        project.layout.roads.push(road);
        project.source = Some(Arc::new(SourceDocument::Polyline { points, fit }));
        Ok(project)
    }

    pub fn source_fit(&self) -> Option<&crate::FitReport> {
        match self.source.as_deref()? {
            SourceDocument::Polyline { fit, .. } => Some(fit),
            SourceDocument::OpenDrive { .. } => None,
        }
    }

    pub fn layout(&self) -> &RoadLayout {
        &self.layout
    }

    /// Physical approaches and connectors derived from this revision.
    pub fn resolved_layout(&self) -> Result<std::borrow::Cow<'_, RoadLayout>, CoreError> {
        crate::road_project::resolve(&self.layout, &self.controls, &self.junction_ids)
    }

    pub fn junction_approaches(&self, id: &str) -> &[ApproachLayout] {
        self.controls
            .get(id)
            .map_or(&[], |s| s.approaches.as_slice())
    }
    pub fn junction_geometry(&self, id: &str) -> Option<JunctionGeometry> {
        self.controls.get(id).and_then(|s| s.geometry)
    }

    pub fn junction_control(&self, id: &str) -> Option<JunctionControl> {
        self.controls.get(id).and_then(|s| s.control.clone())
    }

    pub fn base(&self) -> ProjectRevision {
        ProjectRevision {
            project_id: self.project_id,
            revision: self.revision,
        }
    }

    pub fn cloned_from(&self) -> Option<ProjectRevision> {
        self.cloned_from
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// A new identity and independent edit history, retaining immutable input data.
    pub fn clone_project(&self) -> Self {
        Self {
            cloned_from: Some(self.base()),
            traffic: self.traffic.fork(),
            layout: self.layout.clone(),
            controls: self.controls.clone(),
            junction_ids: self.junction_ids.clone(),
            source: self.source.clone(),
            ..Self::blank(String::new())
        }
    }

    pub fn import_warnings(&self) -> &[String] {
        match self.source.as_deref() {
            Some(SourceDocument::OpenDrive { warnings, .. }) => warnings,
            _ => &[],
        }
    }

    pub fn source_only(&self) -> Option<&BTreeMap<String, usize>> {
        match self.source.as_deref()? {
            SourceDocument::OpenDrive { source_only, .. } => Some(source_only),
            SourceDocument::Polyline { .. } => None,
        }
    }

    fn validate_metadata(&self) -> Result<(), CoreError> {
        self.traffic.validate()?;
        if self.project_id.is_nil()
            || self.cloned_from.is_some_and(|origin| {
                origin.project_id.is_nil() || origin.project_id == self.project_id
            })
        {
            return Err(invalid("Invalid project identity"));
        }
        if self.version != 2 {
            return Err(invalid(format!(
                "Unsupported road project version {}",
                self.version
            )));
        }
        if let Some(SourceDocument::OpenDrive { xml, sha256, .. }) = self.source.as_deref()
            && format!("{:x}", Sha256::digest(xml.as_bytes())) != *sha256
        {
            return Err(invalid("OpenDRIVE source checksum mismatch"));
        }
        Ok(())
    }
}
mod carriageway;
mod corridor;
mod edit;
mod paint;
pub(crate) mod ramp;
mod removal;
mod terminal;
#[cfg(test)]
mod tests;
