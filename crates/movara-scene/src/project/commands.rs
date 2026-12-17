//! Serializable authoring commands and junction overrides.
use super::*;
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

/// Geometry of one incoming arm, addressed independently of compiled cuts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproachLayout {
    pub road: String,
    #[serde(default)]
    pub visit: usize,
    pub side: i32,
    pub geometry: JunctionGeometry,
    pub crossing: Option<f64>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approaches: Vec<ApproachLayout>,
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
    RoadObject {
        road: String,
        id: String,
        set: RoadObjectSettings,
    },
    SignalPosition {
        road: String,
        id: String,
        position: Option<movara_core::road_layout::SignalPosition>,
    },
    Signal {
        road: String,
        id: String,
        set: SignalSettings,
    },
    TerminalRadius {
        id: String,
        radius: f64,
    },
    PlaceRamp {
        id: String,
        station: f64,
        merge: bool,
        radius: f64,
        angle: f64,
    },
    CreateRamp {
        id: String,
        merge: bool,
        radius: f64,
    },
    PairCarriageways {
        id: String,
        opposite: Option<String>,
    },
    DividedRoads {
        groups: Vec<movara_core::road_layout::DividedRoad>,
    },
    CreateHighway {
        start: [f64; 2],
        end: [f64; 2],
        lanes: usize,
        width: f64,
        median: f64,
        shoulder: f64,
    },
    CreateCircle {
        center: [f64; 2],
        radius: f64,
        width: f64,
        #[serde(default = "one_lane")]
        lanes: usize,
    },
    CreateRoundabout {
        center: [f64; 2],
        radius: f64,
        width: f64,
        arms: usize,
        #[serde(default = "one_lane")]
        lanes: usize,
        rotation: f64,
        length: f64,
        crossing: bool,
    },
    ResizeRoundabout {
        id: String,
        radius: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<f64>,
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
    JunctionApproaches {
        id: String,
        approaches: Vec<ApproachLayout>,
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
    ResetReferenceLine {
        id: String,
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
    StreetWalks {
        id: String,
        left: bool,
        right: bool,
    },
    StreetSidewalks {
        id: String,
        left: f64,
        right: f64,
    },
    StreetLaneCount {
        road: String,
        side: i32,
        start: f64,
        end: f64,
        count: usize,
        mode: movara_core::road_layout::TaperMode,
    },
    StreetTapers {
        road: String,
        lane: i32,
        tapers: Vec<movara_core::road_layout::LaneTaper>,
    },
    StreetMarkingRange {
        road: String,
        lane: i32,
        start: f64,
        end: f64,
        pattern: String,
        color: String,
        width: f64,
    },
    BoundaryMarks {
        road: String,
        lane: i32,
        marks: Vec<movara_core::road_layout::RoadMarkSpec>,
    },
    StreetMarking {
        road: String,
        lane: i32,
        pattern: String,
        color: String,
        width: f64,
    },
    ImportedSeamWidth {
        road: String,
        section: usize,
        lane: i32,
        width: Option<f64>,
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
    LaneAccess {
        road: String,
        section: usize,
        lane: i32,
        access: Vec<movara_core::road_layout::LaneAccess>,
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
    /// Remove source roads together and detach their surviving neighbours.
    DeleteRoads {
        ids: BTreeSet<String>,
    },
    /// Exact source junction replacement for reversible topology changes.
    JunctionRecord {
        id: String,
        index: usize,
        record: Option<Box<movara_core::road_layout::JunctionSpec>>,
    },
    /// Low-level record operation used by replacements, splits and history.
    RemoveRoad {
        id: String,
    },
}

fn one_lane() -> usize {
    1
}

impl LayoutEdit {
    pub(super) fn changes_lane_count(&self) -> bool {
        matches!(
            self,
            Self::StreetLanes { .. } | Self::StreetLaneCount { .. } | Self::StreetTapers { .. }
        )
    }
}
