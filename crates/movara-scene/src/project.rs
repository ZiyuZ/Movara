//! A saved project owns the layout. Original files are retained for provenance only.
pub(crate) mod roundabout;
mod streets;
use crate::{invalid, road_project::section};
use movara_core::road_layout::{LaneSpeed, ReferenceControl, RoadSpec, RoadTangent, RoadType};
use movara_core::{CoreError, RoadLayout, RoadNetwork, parse_xodr};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};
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
    undo: Vec<Vec<LayoutEdit>>,
    redo: Vec<Vec<LayoutEdit>>,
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
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadSettings {
    pub name: Option<String>,
    pub types: Option<Vec<RoadType>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ApproachControl {
    Stop,
    Yield,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproachSign {
    pub road: String,
    #[serde(default)]
    pub visit: usize,
    /// Sign of the incoming lane ID in reference direction.
    pub side: i32,
    pub sign: ApproachControl,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum JunctionControl {
    Uncontrolled,
    Approaches {
        signs: Vec<ApproachSign>,
    },
    Signals,
    AllStop,
    /// All incoming lanes of this source road give way to the other road.
    Yield {
        road: String,
    },
}

/// Distances in metres, shared by the arms of a generated junction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JunctionGeometry {
    /// Extra clearance beyond the widest carriageway before angle correction.
    pub clearance: f64,
    /// From the junction boundary to the nearest crosswalk edge.
    pub crossing_offset: f64,
    /// From the upstream crosswalk edge (or junction boundary) to the stop line.
    pub stop_gap: f64,
}

impl Default for JunctionGeometry {
    fn default() -> Self {
        Self {
            clearance: 6.,
            crossing_offset: 0.5,
            stop_gap: 1.,
        }
    }
}

impl JunctionGeometry {
    pub(crate) fn validate(self) -> Result<(), CoreError> {
        if !(2.0..=30.).contains(&self.clearance)
            || !(0.0..=20.).contains(&self.crossing_offset)
            || !(0.5..=20.).contains(&self.stop_gap)
        {
            return Err(invalid(
                "Use 2–30 m clearance, 0–20 m crosswalk offset and 0.5–20 m stop gap",
            ));
        }
        Ok(())
    }
}

/// Additional movement between signed lanes on authored street axes.
/// Lane numbers follow each axis even when the compiled road has been split.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreetLink {
    /// Passage along each source axis at this junction, in reference order.
    #[serde(default)]
    pub visits: [usize; 2],
    pub from: String,
    pub lane: i32,
    pub to: String,
    pub target: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JunctionSettings {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub links: BTreeSet<StreetLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<JunctionGeometry>,
    pub control: Option<JunctionControl>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub prohibited: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayoutEdit {
    CreateRoundabout {
        center: [f64; 2],
        radius: f64,
        width: f64,
        arms: usize,
        rotation: f64,
        length: f64,
        crossing: bool,
    },
    ResizeRoundabout {
        id: String,
        radius: f64,
        width: f64,
    },
    StreetProfile {
        id: String,
        points: Vec<[f64; 3]>,
    },
    DrawCurve {
        id: i64,
        start: [f64; 2],
        through: [f64; 2],
        end: [f64; 2],
        crossing: bool,
    },
    JunctionControl {
        id: String,
        control: Option<JunctionControl>,
    },
    JunctionGeometry {
        id: String,
        geometry: Option<JunctionGeometry>,
    },
    ImportedTurn {
        id: String,
        from: movara_core::LaneKey,
        via: movara_core::LaneKey,
        allowed: bool,
    },
    JunctionLinks {
        id: String,
        links: BTreeSet<StreetLink>,
    },
    JunctionTurns {
        id: String,
        prohibited: BTreeSet<String>,
    },
    RemoveReferencePoint {
        id: String,
        index: usize,
    },
    ReferenceControls {
        id: String,
        controls: Vec<ReferenceControl>,
    },
    MoveReferencePoint {
        id: String,
        index: usize,
        offset: [f64; 2],
    },
    StreetPath {
        id: String,
        points: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        radii: Vec<Option<f64>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tangents: Vec<Option<RoadTangent>>,
    },
    InsertStreetPoint {
        id: String,
        station: f64,
    },
    SplitStreet {
        id: String,
        station: f64,
        new_id: String,
    },
    MergeStreets {
        id: String,
        other: String,
    },
    DetachStreetEnd {
        id: String,
        start: bool,
        point: [f64; 2],
    },
    PrependStreet {
        id: String,
        start: [f64; 2],
    },
    ExtendStreet {
        id: String,
        end: [f64; 2],
    },
    Street {
        id: String,
        #[serde(default)]
        extensions: Vec<[f64; 2]>,
        through: Option<[f64; 2]>,
        start: [f64; 2],
        end: [f64; 2],
        crossing: bool,
    },
    StreetLanes {
        id: String,
        forward: usize,
        reverse: usize,
    },
    StreetSidewalks {
        id: String,
        left: f64,
        right: f64,
    },
    StreetTapers {
        road: String,
        lane: i32,
        tapers: Vec<movara_core::road_layout::LaneTaper>,
    },
    StreetMarking {
        road: String,
        lane: i32,
        pattern: String,
        color: String,
        width: f64,
    },
    ImportedLaneWidths {
        road: String,
        section: usize,
        lane: i32,
        points: Vec<[f64; 2]>,
    },
    LaneWidths {
        road: String,
        lane: i32,
        points: Vec<[f64; 2]>,
    },
    StreetCrosswalks {
        id: String,
        auto_width: Option<f64>,
        crossings: Vec<[f64; 2]>,
    },
    StreetCrossing {
        id: String,
        crossing: bool,
    },
    // Preserve cubic coefficients exactly through repeated undo and redo.
    StreetElevations {
        id: String,
        elevations: Vec<movara_core::road_layout::CubicPoly>,
    },
    // History stores the exact primitive so undo never has to refit an arc.
    StreetGeometry {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevations: Option<Vec<movara_core::road_layout::CubicPoly>>,
        id: String,
        geometries: Vec<movara_core::PlanGeometry>,
        #[serde(default)]
        points: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        radii: Vec<Option<f64>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tangents: Vec<Option<RoadTangent>>,
        auto_width: Option<f64>,
    },
    Roads {
        id: String,
        set: RoadSettings,
    },
    LaneSpeeds {
        road: String,
        section: usize,
        lane: i32,
        speeds: Vec<LaneSpeed>,
    },
    AddRoad {
        road: Box<RoadSpec>,
        /// Preserve the order used for compiled lane indices when restoring a road.
        index: Option<usize>,
    },
    RemoveRoad {
        id: String,
    },
}

// Choose stations once when converting the interchange document to an editable project.
// Keep well-separated primitive seams. Split long spans and give single spans a midpoint.
fn import_controls(road: &RoadSpec) -> Vec<ReferenceControl> {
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
        Ok(Self {
            layout: map.layout,
            source: Some(Arc::new(SourceDocument::OpenDrive {
                revision: [map.rev_major, map.rev_minor],
                sha256: format!("{:x}", Sha256::digest(xml.as_bytes())),
                xml,
                source_only: map.source_only,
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
        crate::road_project::resolve(&self.layout, &self.controls)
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
            layout: self.layout.clone(),
            controls: self.controls.clone(),
            source: self.source.clone(),
            ..Self::blank(String::new())
        }
    }

    pub fn source_only(&self) -> Option<&BTreeMap<String, usize>> {
        match self.source.as_deref()? {
            SourceDocument::OpenDrive { source_only, .. } => Some(source_only),
            SourceDocument::Polyline { .. } => None,
        }
    }

    /// Empty drafts can be saved, but have no network to run.
    pub fn compile(&self) -> Result<Option<RoadNetwork>, CoreError> {
        self.validate_metadata()?;
        let resolved = self.resolved_layout()?;
        for id in self.controls.keys() {
            if !resolved.junctions.iter().any(|j| &j.id == id) {
                return Err(invalid(format!("Unknown junction {id}")));
            }
        }
        compile_layout(&self.layout, &resolved)
    }

    fn validate_metadata(&self) -> Result<(), CoreError> {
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

    /// Compile a private candidate before advancing either history stack.
    pub fn transact(
        &mut self,
        base: ProjectRevision,
        action: ProjectAction,
    ) -> Result<Option<RoadNetwork>, CoreError> {
        if base != self.base() {
            return Err(invalid(format!(
                "Expected project {} revision {}, got {} revision {}",
                self.project_id, self.revision, base.project_id, base.revision
            )));
        }
        self.validate_metadata()?;
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("Project revision overflow"))?;
        let edits = match &action {
            ProjectAction::Apply(edits) => edits,
            ProjectAction::Undo => self
                .history
                .undo
                .last()
                .ok_or_else(|| invalid("Nothing to undo"))?,
            ProjectAction::Redo => self
                .history
                .redo
                .last()
                .ok_or_else(|| invalid("Nothing to redo"))?,
        };
        if edits.is_empty() {
            return Err(invalid("Expected at least one edit"));
        }
        let mut layout = self.layout.clone();
        let mut controls = self.controls.clone();
        let mut inverse = Vec::with_capacity(edits.len());
        for (i, edit) in edits.iter().enumerate() {
            // Only reshaping moves a shared endpoint. Extensions, deletions and
            // exact geometry records in the history have their own semantics.
            let linked = streets::linked_endpoints(edit, &layout)?;
            edit.apply(&mut layout, &mut controls, &mut inverse)
                .map_err(|e| invalid(format!("edit {i}: {e}")))?;
            for neighbor in linked {
                neighbor.apply(&mut layout, &mut controls, &mut inverse)?;
            }
        }
        if layout == self.layout && controls == self.controls {
            return Err(invalid("Batch leaves the project unchanged"));
        }
        // Removing a crossing also removes its override. Restore both on undo.
        let resolved = crate::road_project::resolve(&layout, &controls)?;
        if !controls.is_empty() {
            let mut stale = Vec::new();
            for id in controls.keys() {
                if !resolved.junctions.iter().any(|j| &j.id == id) {
                    if !self.controls.contains_key(id)
                        || edits.iter().any(|e| {
                            matches!(e,
                                LayoutEdit::JunctionControl { id: k, .. }
                                | LayoutEdit::JunctionGeometry { id: k, .. }
                                | LayoutEdit::JunctionLinks {id:k,..}
                                | LayoutEdit::JunctionTurns { id: k, .. } if k == id
                            )
                        })
                    {
                        return Err(invalid(format!("Unknown junction {id}")));
                    }
                    stale.push(id.clone());
                }
            }
            for id in stale {
                let previous = controls.remove(&id).unwrap();
                if previous.control.is_some() {
                    inverse.push(LayoutEdit::JunctionControl {
                        id: id.clone(),
                        control: previous.control,
                    });
                }
                if previous.geometry.is_some() {
                    inverse.push(LayoutEdit::JunctionGeometry {
                        id: id.clone(),
                        geometry: previous.geometry,
                    });
                }
                if !previous.links.is_empty() {
                    inverse.push(LayoutEdit::JunctionLinks {
                        id: id.clone(),
                        links: previous.links,
                    });
                }
                if !previous.prohibited.is_empty() {
                    inverse.push(LayoutEdit::JunctionTurns {
                        id,
                        prohibited: previous.prohibited,
                    });
                }
            }
        }
        let network = compile_layout(&layout, &resolved)?;
        inverse.reverse();
        match action {
            ProjectAction::Apply(_) => {
                self.history.undo.push(inverse);
                self.history.redo.clear();
            }
            ProjectAction::Undo => {
                self.history.undo.pop();
                self.history.redo.push(inverse);
            }
            ProjectAction::Redo => {
                self.history.redo.pop();
                self.history.undo.push(inverse);
            }
        }
        self.layout = layout;
        self.controls = controls;
        self.revision = revision;
        Ok(network)
    }
}

fn compile_layout(
    layout: &RoadLayout,
    resolved: &RoadLayout,
) -> Result<Option<RoadNetwork>, CoreError> {
    if layout.roads.is_empty() && layout.junctions.is_empty() {
        return Ok(None);
    }

    let network = RoadNetwork::from_layout(resolved, 2.5)?;
    for (original, junction) in layout.junctions.iter().zip(&resolved.junctions) {
        if junction.connections.len() > original.connections.len() {
            crate::imported_movements(&network, junction, original)?;
        }
    }
    if layout.roads.iter().any(|r| r.auto_junctions) {
        crate::road_project::check_explicit(layout, resolved, &network)?;
    }
    Ok(Some(network))
}

impl LayoutEdit {
    /// Record inverse operations in application order, reversed once per transaction.
    fn apply(
        &self,
        layout: &mut RoadLayout,
        controls: &mut BTreeMap<String, JunctionSettings>,
        undo: &mut Vec<Self>,
    ) -> Result<(), CoreError> {
        let index = |id: &str| {
            layout
                .roads
                .iter()
                .position(|r| r.id == id)
                .ok_or_else(|| invalid(format!("Unknown road {id}")))
        };
        // An earlier edit in this batch may have supplied an unvalidated axis.
        if matches!(
            self,
            Self::StreetLanes { .. }
                | Self::StreetSidewalks { .. }
                | Self::InsertStreetPoint { .. }
                | Self::SplitStreet { .. }
                | Self::MergeStreets { .. }
                | Self::DetachStreetEnd { .. }
        ) {
            layout.validate_parameters()?;
            for road in layout.roads.iter().filter(|r| r.auto_junctions) {
                crate::road_project::validate_axis(road)?;
            }
        }
        match self.clone() {
            Self::CreateRoundabout {
                center,
                radius,
                width,
                arms,
                rotation,
                length,
                crossing,
            } => {
                let first = layout
                    .roads
                    .iter()
                    .filter_map(|r| r.id.parse::<i64>().ok())
                    .max()
                    .unwrap_or(0)
                    .max(0)
                    .checked_add(1)
                    .ok_or_else(|| invalid("No available road ID"))?;
                for road in roundabout::create(
                    first, center, radius, width, arms, rotation, length, crossing,
                )? {
                    Self::AddRoad {
                        road: Box::new(road),
                        index: None,
                    }
                    .apply(layout, controls, undo)?;
                }
            }
            Self::ResizeRoundabout { id, radius, width } => {
                for change in roundabout::resize(layout, &id, radius, width)? {
                    change.apply(layout, controls, undo)?;
                }
            }
            Self::StreetProfile { id, points } => {
                let at = index(&id)?;
                let r = &mut layout.roads[at];
                let elevations = r.elevations.clone();
                crate::road_project::profile::set(r, points)?;
                undo.push(Self::StreetElevations { id, elevations });
            }
            Self::StreetElevations { id, elevations } => {
                let at = index(&id)?;
                let road = &mut layout.roads[at];
                if !road.auto_junctions {
                    return Err(invalid("Choose a drawn street for the vertical profile"));
                }
                undo.push(Self::StreetElevations {
                    id,
                    elevations: std::mem::replace(&mut road.elevations, elevations),
                });
            }
            Self::InsertStreetPoint { id, station } => {
                let road = &layout.roads[index(&id)?];
                if road.reference_controls.is_empty() {
                    streets::insert_point(road, station)?.apply(layout, controls, undo)?;
                } else {
                    // Quintic displacement curves have zero slope at every knot.
                    // A new knot preserves the shape only on a constant offset.
                    let mut points = road.reference_controls.clone();
                    let i = points.partition_point(|p| p.s < station);
                    let zero = ReferenceControl {
                        s: 0.,
                        dx: 0.,
                        dy: 0.,
                    };
                    let a = i.checked_sub(1).map_or(zero, |j| points[j]);
                    let b = points.get(i).copied().unwrap_or(ReferenceControl {
                        s: road.length,
                        ..zero
                    });
                    if !station.is_finite()
                        || station - a.s < 1. - 1e-7
                        || b.s - station < 1. - 1e-7
                    {
                        return Err(invalid(
                            "Leave at least 1 m between reference points and endpoints",
                        ));
                    }
                    if a.dx != b.dx || a.dy != b.dy {
                        return Err(invalid(
                            "Insert on a section with constant displacement or reset the neighbouring controls",
                        ));
                    }
                    points.insert(i, ReferenceControl { s: station, ..a });
                    Self::ReferenceControls {
                        id,
                        controls: points,
                    }
                    .apply(layout, controls, undo)?;
                }
            }
            Self::DetachStreetEnd { id, start, point } => {
                streets::detach(layout, &layout.roads[index(&id)?], start, point)?
                    .apply(layout, controls, undo)?;
            }
            Self::SplitStreet {
                id,
                station,
                new_id,
            } => {
                let i = index(&id)?;
                let parts = streets::split(&layout.roads[i], station, new_id)?;
                streets::replace(layout, controls, undo, &[i], parts)?;
            }
            Self::MergeStreets { id, other } => {
                let (i, j) = (index(&id)?, index(&other)?);
                let merged = streets::merge(&layout.roads[i], &layout.roads[j])?;
                streets::replace(layout, controls, undo, &[i, j], [merged])?;
            }
            Self::DrawCurve {
                id,
                start,
                through,
                end,
                crossing,
            } => Self::AddRoad {
                road: Box::new(crate::curved_street(id, start, through, end, crossing)?),
                index: None,
            }
            .apply(layout, controls, undo)?,
            Self::JunctionControl { id, control } => {
                let settings = controls.entry(id.clone()).or_default();
                let previous = std::mem::replace(&mut settings.control, control);
                if *settings == JunctionSettings::default() {
                    controls.remove(&id);
                }
                undo.push(Self::JunctionControl {
                    id,
                    control: previous,
                })
            }
            Self::JunctionGeometry { id, geometry } => {
                let settings = controls.entry(id.clone()).or_default();
                let previous = std::mem::replace(&mut settings.geometry, geometry);
                if *settings == JunctionSettings::default() {
                    controls.remove(&id);
                }
                undo.push(Self::JunctionGeometry {
                    id,
                    geometry: previous,
                })
            }
            Self::ImportedTurn {
                id,
                from,
                via,
                allowed,
            } => {
                let j = layout
                    .junctions
                    .iter_mut()
                    .find(|j| j.id == id)
                    .ok_or_else(|| invalid("Choose an imported junction"))?;
                let entry = [from, via];
                let changed = if allowed {
                    j.blocked_entries.remove(&entry)
                } else {
                    j.blocked_entries.insert(entry.clone())
                };
                if !changed {
                    return Err(invalid("Junction entry already has this permission"));
                }
                let [from, via] = entry;
                undo.push(Self::ImportedTurn {
                    id,
                    from,
                    via,
                    allowed: !allowed,
                });
            }
            Self::JunctionLinks { id, links } => {
                let settings = controls.entry(id.clone()).or_default();
                let previous = std::mem::replace(&mut settings.links, links);
                if *settings == JunctionSettings::default() {
                    controls.remove(&id);
                }
                undo.push(Self::JunctionLinks {
                    id,
                    links: previous,
                })
            }
            Self::JunctionTurns { id, prohibited } => {
                let settings = controls.entry(id.clone()).or_default();
                let previous = std::mem::replace(&mut settings.prohibited, prohibited);
                if *settings == JunctionSettings::default() {
                    controls.remove(&id);
                }
                undo.push(Self::JunctionTurns {
                    id,
                    prohibited: previous,
                })
            }
            Self::RemoveReferencePoint { id, index: at } => {
                let mut points = layout.roads[index(&id)?].reference_controls.clone();
                if at >= points.len() {
                    return Err(invalid("Select an imported reference point"));
                }
                points.remove(at);
                Self::ReferenceControls {
                    id,
                    controls: points,
                }
                .apply(layout, controls, undo)?;
            }
            Self::ReferenceControls {
                id,
                controls: points,
            } => {
                let at = index(&id)?;
                let r = &mut layout.roads[at];
                if r.reference_controls.is_empty() || points.is_empty() {
                    return Err(invalid(
                        "Keep at least one control point on an imported road",
                    ));
                }
                undo.push(Self::ReferenceControls {
                    id,
                    controls: std::mem::replace(&mut r.reference_controls, points),
                });
            }
            Self::MoveReferencePoint {
                id,
                index: point,
                offset: [dx, dy],
            } => {
                let at = index(&id)?;
                let road = &mut layout.roads[at];
                let p = road.reference_controls.get_mut(point).ok_or_else(|| {
                    invalid(format!("Unknown reference point {point} on road {id}"))
                })?;
                let offset = [p.dx, p.dy];
                p.dx = dx;
                p.dy = dy;
                undo.push(Self::MoveReferencePoint {
                    id,
                    index: point,
                    offset,
                })
            }
            Self::StreetPath {
                id,
                points,
                radii,
                tangents,
            } => {
                let road = &layout.roads[index(&id)?];
                let geometries =
                    crate::road_project::editable_geometry(&points, &radii, &tangents)?;
                Self::StreetGeometry {
                    elevations: None,
                    id,
                    geometries,
                    tangents: if tangents.iter().all(Option::is_none) {
                        vec![]
                    } else {
                        tangents
                    },
                    radii: if radii.iter().all(Option::is_none) {
                        vec![]
                    } else {
                        radii
                    },
                    points: if points.len() > 2 { points } else { vec![] },
                    auto_width: road.junction_crosswalk_width,
                }
                .apply(layout, controls, undo)?
            }
            Self::PrependStreet { id, start } | Self::ExtendStreet { id, end: start } => {
                let front = matches!(self, Self::PrependStreet { .. });
                let mut road = layout.roads[index(&id)?].clone();
                if !road.control_points.is_empty() {
                    let mut points = road.control_points;
                    if points.first() == points.last() {
                        return Err(invalid("A closed street has no open endpoints"));
                    }
                    points.insert(if front { 0 } else { points.len() }, start);
                    let mut radii = road.corner_radii;
                    if !radii.is_empty() {
                        radii.insert(if front { 0 } else { radii.len() }, None);
                        if points.first() == points.last() {
                            radii.insert(0, None);
                        }
                    }
                    let mut tangents = road.tangents;
                    if !tangents.is_empty() {
                        tangents.insert(if front { 0 } else { tangents.len() }, None);
                    }
                    return Self::StreetPath {
                        id,
                        points,
                        radii,
                        tangents,
                    }
                    .apply(layout, controls, undo);
                }
                if !road.auto_junctions {
                    return Err(invalid("Only drawn streets can be extended"));
                }
                if front {
                    crate::road_project::prepend_street(&mut road, start)?;
                } else {
                    crate::road_project::extend_street(&mut road, start)?;
                }
                Self::StreetGeometry {
                    elevations: None,
                    id,
                    points: vec![],
                    radii: vec![],
                    tangents: vec![],
                    auto_width: road.junction_crosswalk_width,
                    geometries: road.geometries,
                }
                .apply(layout, controls, undo)?
            }
            Self::StreetLanes {
                id,
                forward,
                reverse,
            } => {
                let start = index(&id)?;
                streets::resize(layout, controls, undo, start, [forward, reverse])?;
            }
            Self::StreetSidewalks { id, left, right } => {
                let start = index(&id)?;
                streets::sidewalks(layout, undo, start, [right, left])?;
            }
            Self::StreetTapers { road, lane, tapers } => {
                let at = index(&road)?;
                let r = &mut layout.roads[at];
                if !r.auto_junctions {
                    return Err(invalid("Choose a drawn street for a lane transition"));
                }
                let s = r
                    .lane_sections
                    .first_mut()
                    .ok_or_else(|| invalid("Missing lane section"))?;
                let side = if lane > 0 { &mut s.left } else { &mut s.right };
                let outer = side
                    .iter_mut()
                    .rev()
                    .find(|l| l.lane_type == "driving" && l.id == lane)
                    .ok_or_else(|| invalid("Choose the outer driving lane"))?;
                let previous = std::mem::replace(&mut outer.tapers, tapers);
                undo.push(Self::StreetTapers {
                    road,
                    lane,
                    tapers: previous,
                });
            }
            Self::StreetMarking {
                road,
                lane,
                pattern,
                color,
                width,
            } => {
                let at = index(&road)?;
                let r = &mut layout.roads[at];
                if !r.auto_junctions {
                    return Err(invalid("Choose a boundary on a drawn street"));
                }
                if !matches!(pattern.as_str(), "solid" | "broken" | "solid solid")
                    || !matches!(color.as_str(), "white" | "yellow")
                    || !(0.05..=0.5).contains(&width)
                {
                    return Err(invalid(
                        "Use solid, broken or double solid paint in white or yellow, 0.05 to 0.5 m wide",
                    ));
                }
                let s = &mut r.lane_sections[0];
                let side = if lane > 0 { &mut s.left } else { &mut s.right };
                let divider = lane != 0 && (lane.unsigned_abs() as usize) < side.len() - 1;
                let Some([mark]) = s
                    .center
                    .iter_mut()
                    .chain(side)
                    .find(|l| l.id == lane && (lane == 0 || l.lane_type == "driving"))
                    .map(|l| l.road_marks.as_mut_slice())
                else {
                    return Err(invalid("Choose a centre line or driving lane boundary"));
                };
                undo.push(Self::StreetMarking {
                    road,
                    lane,
                    pattern: mark.kind.clone(),
                    color: mark.color.clone(),
                    width: mark.width,
                });
                mark.lane_change = if divider && pattern == "broken" {
                    "both"
                } else {
                    "none"
                }
                .into();
                mark.kind = pattern;
                mark.color = color;
                mark.width = width;
            }
            Self::ImportedLaneWidths {
                road,
                section,
                lane,
                points,
            } => {
                let at = index(&road)?;
                let r = &mut layout.roads[at];
                if r.auto_junctions || r.reference_controls.is_empty() {
                    return Err(invalid("Choose an imported lane section"));
                }
                let s = r
                    .lane_sections
                    .get_mut(section)
                    .ok_or_else(|| invalid("Unknown lane section"))?;
                let target = s
                    .left
                    .iter_mut()
                    .chain(&mut s.right)
                    .find(|l| {
                        l.id == lane && matches!(l.lane_type.as_str(), "driving" | "sidewalk")
                    })
                    .ok_or_else(|| invalid("Missing lane or sidewalk"))?;
                undo.push(Self::ImportedLaneWidths {
                    road,
                    section,
                    lane,
                    points: std::mem::replace(&mut target.width_controls, points),
                });
            }
            Self::LaneWidths { road, lane, points } => {
                let at = index(&road)?;
                let r = &mut layout.roads[at];
                if !r.auto_junctions {
                    return Err(invalid("Choose a lane or sidewalk on a drawn street"));
                }
                let l = r
                    .lane_sections
                    .first_mut()
                    .ok_or_else(|| invalid("Missing lane section"))?;
                let target = l
                    .left
                    .iter_mut()
                    .chain(&mut l.right)
                    .find(|x| {
                        x.id == lane && matches!(x.lane_type.as_str(), "driving" | "sidewalk")
                    })
                    .ok_or_else(|| invalid("Missing lane or sidewalk"))?;
                let previous = section::controls(&target.widths);
                target.widths = section::widths(&points, r.length)?;
                undo.push(Self::LaneWidths {
                    road,
                    lane,
                    points: previous,
                })
            }
            Self::StreetCrosswalks {
                id,
                auto_width,
                crossings,
            } => {
                let at = index(&id)?;
                let road = &mut layout.roads[at];
                if !road.auto_junctions {
                    return Err(invalid("Choose a drawn street for crosswalks"));
                }
                let inverse = Self::StreetCrosswalks {
                    id,
                    auto_width: road.junction_crosswalk_width,
                    crossings: section::manual_points(road),
                };
                section::set_crossings(road, auto_width, &crossings)?;
                undo.push(inverse)
            }
            Self::StreetCrossing { id, crossing } => {
                let r = &layout.roads[index(&id)?];
                Self::StreetCrosswalks {
                    auto_width: crossing.then(|| r.junction_crosswalk_width.unwrap_or(3.)),
                    crossings: section::manual_points(r),
                    id,
                }
                .apply(layout, controls, undo)?
            }
            Self::Street {
                id,
                extensions,
                start,
                through,
                end,
                crossing,
            } => {
                let number = id.parse::<i64>().map_err(invalid)?;
                let mut next = if let Some(middle) = through {
                    crate::curved_street(number, start, middle, end, crossing)?
                } else {
                    crate::straight_street(number, start, end, crossing)?
                };
                for point in extensions {
                    crate::road_project::extend_street(&mut next, point)?;
                }
                Self::StreetGeometry {
                    elevations: None,
                    auto_width: if crossing {
                        Some(
                            layout.roads[index(&id)?]
                                .junction_crosswalk_width
                                .unwrap_or(3.),
                        )
                    } else {
                        None
                    },
                    id,
                    geometries: next.geometries,
                    points: vec![],
                    radii: vec![],
                    tangents: vec![],
                }
                .apply(layout, controls, undo)?
            }
            Self::StreetGeometry {
                elevations,
                id,
                points,
                radii,
                tangents,
                geometries,
                auto_width,
            } => {
                let at = index(&id)?;
                let r = &mut layout.roads[at];
                if !r.auto_junctions {
                    return Err(invalid("Only drawn streets have editable geometry"));
                }
                let last = geometries
                    .last()
                    .ok_or_else(|| invalid("Missing street geometry"))?;
                let length = last.s + last.length;
                let previous_profile = r.elevations.clone();
                if let Some(saved) = elevations {
                    r.elevations = saved;
                } else if !r.elevations.is_empty() && length != r.length {
                    let mut controls = crate::vertical_profile(r);
                    for p in &mut controls {
                        p[0] *= length / r.length;
                    }
                    r.length = length;
                    crate::road_project::profile::set(r, controls)?;
                }
                r.length = length;
                let old = std::mem::replace(&mut r.geometries, geometries);
                let previous = r.junction_crosswalk_width;
                let manual = section::manual_points(r);
                section::set_crossings(r, auto_width, &manual)?;
                undo.push(Self::StreetGeometry {
                    elevations: Some(previous_profile),
                    id,
                    geometries: old,
                    points: std::mem::replace(&mut r.control_points, points),
                    tangents: std::mem::replace(&mut r.tangents, tangents),
                    radii: std::mem::replace(&mut r.corner_radii, radii),
                    auto_width: previous,
                })
            }
            Self::Roads { id, mut set } => {
                let at = index(&id)?;
                let road = &mut layout.roads[at];
                if set.name.is_none() && set.types.is_none() {
                    return Err(invalid("Expected at least one road setting"));
                }
                if let Some(name) = &mut set.name {
                    std::mem::swap(&mut road.name, name);
                }
                if let Some(types) = &mut set.types {
                    std::mem::swap(&mut road.types, types);
                }
                undo.push(Self::Roads { id, set })
            }
            Self::LaneSpeeds {
                road,
                section,
                lane,
                mut speeds,
            } => {
                let at = index(&road)?;
                let target = layout.roads[at]
                    .lane_sections
                    .get_mut(section)
                    .and_then(|s| s.left.iter_mut().chain(&mut s.right).find(|l| l.id == lane))
                    .ok_or_else(|| {
                        invalid(format!("Unknown road {road} section {section} lane {lane}"))
                    })?;
                std::mem::swap(&mut target.speeds, &mut speeds);
                undo.push(Self::LaneSpeeds {
                    road,
                    section,
                    lane,
                    speeds,
                })
            }
            Self::AddRoad { mut road, index } => {
                extract_junction_width(&mut road);
                let at = index.unwrap_or(layout.roads.len());
                if at > layout.roads.len() {
                    return Err(invalid(format!(
                        "Invalid insertion index {at} for road {}",
                        road.id
                    )));
                }
                if layout.roads.iter().any(|other| other.id == road.id) {
                    return Err(invalid(format!("Duplicate road {}", road.id)));
                }
                let id = road.id.clone();
                layout.roads.insert(at, *road);
                undo.push(Self::RemoveRoad { id })
            }
            Self::RemoveRoad { id } => {
                let at = index(&id)?;
                let road = Box::new(layout.roads.remove(at));
                undo.push(Self::AddRoad {
                    road,
                    index: Some(at),
                })
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn invalid_or_outdated_batch_cannot_mutate_draft_or_history() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
        let mut project = RoadProject::import_xodr(&path).unwrap();
        let key = project.compile().unwrap().unwrap().driving_lanes[0]
            .key
            .clone();
        let batch = |mps: f64| {
            ProjectAction::Apply(
                serde_json::from_value(json!([
                    {"kind":"roads","id":key.road_id,"set":{"name":"renamed"}},
                    {"kind":"lane_speeds","road":key.road_id,"section":key.section_index,
                     "lane":key.lane_id,"speeds":[{"s_offset":0.,"mps":mps}]}
                ]))
                .unwrap(),
            )
        };
        let start = project.base();
        project.transact(start, batch(5.)).unwrap();
        project
            .transact(project.base(), ProjectAction::Undo)
            .unwrap();
        let unchanged = project.clone();
        assert!(project.transact(start, batch(7.)).is_err());
        assert!(project.transact(project.base(), batch(-1.)).is_err());
        let copy = project.clone_project();
        assert!(project.transact(copy.base(), ProjectAction::Redo).is_err());
        assert_eq!(project, unchanged);
        assert!(project.can_redo());
        assert!(!copy.can_redo());
        assert!(Arc::ptr_eq(
            project.source.as_ref().unwrap(),
            copy.source.as_ref().unwrap()
        ));
        project
            .transact(project.base(), ProjectAction::Redo)
            .unwrap();
        assert_ne!(copy.layout(), project.layout());
        let removed = ProjectAction::Apply(vec![LayoutEdit::RemoveRoad { id: key.road_id }]);
        let prior = project.clone();
        assert!(project.transact(project.base(), removed).is_err());
        assert_eq!(project, prior);
    }
    #[test]
    fn junction_controls_follow_street_geometry_and_history() -> Result<(), CoreError> {
        let mut p = RoadProject::blank("Cross".into());
        let apply =
            |p: &mut RoadProject, edit| p.transact(p.base(), ProjectAction::Apply(vec![edit]));
        for (i, a, b) in [(1, [-60., 0.], [60., 0.]), (2, [0., -60.], [0., 60.])] {
            apply(
                &mut p,
                LayoutEdit::AddRoad {
                    road: Box::new(crate::straight_street(i, a, b, true)?),
                    index: None,
                },
            )?;
        }
        let id = p.resolved_layout()?.junctions[0].id.clone();
        let stop = LayoutEdit::JunctionControl {
            id: id.clone(),
            control: Some(JunctionControl::AllStop),
        };
        let net = apply(&mut p, stop.clone())?.unwrap();
        assert!(net.signalized_junctions.is_empty());
        assert_eq!(
            net.signals
                .iter()
                .filter(|s| s.sign.is_some() && !s.dynamic)
                .count(),
            4
        );
        assert_eq!(net.crosswalks.len(), 4);
        // Exercise each arm independently. A sign must hold the vehicle behind
        // the stop line, then let it enter the same compiled connector.
        for sign in &net.signals {
            assert_eq!(sign.sign, Some(movara_core::TrafficSign::Stop));
            let approach = sign.lane_indices[0];
            let mut single = net.clone();
            single.entry_lanes = vec![approach];
            let config = movara_core::TrafficFlowConfig {
                target_vehicle_count: 1,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(0),
                ..Default::default()
            };
            let mut world =
                movara_core::OpenWorldTraffic::new_with_clear_junctions(single, config, 2026)?;
            let mut stopped = 0;
            for _ in 0..1000 {
                world.step(0.02)?;
                let car = &world.vehicles()[0];
                if car.lane_index != approach {
                    break;
                }
                if car.speed == 0. {
                    assert!(
                        car.s_along_lane + config.vehicle_length / 2.
                            < net.driving_lanes[approach].length - 4.5
                    );
                    stopped += 1;
                }
            }
            assert!(stopped >= 50);
            assert!(net.driving_lanes[world.vehicles()[0].lane_index].is_junction_lane);
        }
        assert_eq!(
            net.driving_lanes
                .iter()
                .filter(|l| l.is_junction_lane)
                .count(),
            12
        );
        let mut p: RoadProject = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert!(
            p.clone_project()
                .compile()?
                .unwrap()
                .signalized_junctions
                .is_empty()
        );
        assert_eq!(
            p.transact(p.base(), ProjectAction::Undo)?
                .unwrap()
                .signalized_junctions
                .len(),
            1
        );
        p.transact(p.base(), ProjectAction::Redo)?;
        let shifted = LayoutEdit::Street {
            extensions: vec![],
            through: None,
            id: "2".into(),
            start: [90., -60.],
            end: [90., 60.],
            crossing: false,
        };
        let net = apply(&mut p, shifted)?.unwrap();
        assert!(net.crosswalks.is_empty());
        assert!(p.controls.is_empty());
        assert!(apply(&mut p, stop).is_err());
        let net = p.transact(p.base(), ProjectAction::Undo)?.unwrap();
        assert_eq!(net.signals.len(), 4);
        assert_eq!(p.junction_control(&id), Some(JunctionControl::AllStop));
        p.transact(p.base(), ProjectAction::Redo)?;
        assert!(p.controls.is_empty());
        Ok(())
    }
}
