//! Serializable authoring commands and junction overrides.
use super::*;
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoadSettings {
    pub name: Option<String>,
    pub types: Option<Vec<RoadType>>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LayoutEdit {
    /// Resolve snapped contacts against the candidate, including earlier edits in the same batch.
    DrawRoad {
        start: [f64; 2],
        through: Option<[f64; 2]>,
        end: [f64; 2],
        crossing: bool,
        counts: [usize; 2],
        target: Option<[usize; 2]>,
        /// Metres of pavement beyond the motor lane. Omit for the local
        /// street default. Set to zero to supply a custom section.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(optional))]
        auto_shoulder: Option<f64>,
    },
    #[cfg_attr(feature = "ts-export", ts(skip))]
    RoadObject {
        road: String,
        id: String,
        set: RoadObjectSettings,
    },
    #[cfg_attr(feature = "ts-export", ts(skip))]
    SignalPosition {
        road: String,
        id: String,
        position: Option<movara_core::road_layout::SignalPosition>,
    },
    #[cfg_attr(feature = "ts-export", ts(skip))]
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
    CreateHighway {
        start: [f64; 2],
        end: [f64; 2],
        lanes: usize,
        width: f64,
        median: f64,
        shoulder: f64,
    },
    CreateDividedStreet {
        start: [f64; 2],
        end: [f64; 2],
        lanes: usize,
        width: f64,
        median: f64,
        sidewalk: f64,
        cycleway: f64,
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
    RoadProfile {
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
    JunctionCurves {
        id: String,
        curves: Vec<MovementCurve>,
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
    JunctionMovements {
        id: String,
        links: BTreeSet<MovementRule>,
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
    #[cfg_attr(feature = "ts-export", ts(skip))]
    ReferenceControls {
        id: String,
        controls: Vec<ReferenceControl>,
    },
    MoveReferencePoint {
        id: String,
        index: usize,
        offset: [f64; 2],
    },
    RoadPath {
        id: String,
        points: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        radii: Vec<Option<f64>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tangents: Vec<Option<RoadTangent>>,
    },
    ExplicitPath {
        id: String,
    },
    InsertRoadPoint {
        id: String,
        station: f64,
    },
    SplitRoad {
        id: String,
        station: f64,
        new_id: String,
    },
    MergeRoads {
        id: String,
        other: String,
    },
    DetachRoadEnd {
        id: String,
        start: bool,
        point: [f64; 2],
    },
    PrependRoad {
        id: String,
        start: [f64; 2],
    },
    ExtendRoad {
        id: String,
        end: [f64; 2],
    },
    Road {
        id: String,
        #[serde(default)]
        extensions: Vec<[f64; 2]>,
        through: Option<[f64; 2]>,
        start: [f64; 2],
        end: [f64; 2],
        crossing: bool,
    },
    RoadLanes {
        id: String,
        forward: usize,
        reverse: usize,
    },
    /// Fill missing urban edges, preserving explicit cycleways and buffers.
    AutoShoulders {
        id: String,
        width: f64,
    },
    /// Backfill missing paved edges on local axes as one undoable transaction.
    FillShoulders {
        width: f64,
    },
    RoadCycleways {
        id: String,
        left: Option<f64>,
        right: Option<f64>,
        /// Templates distinguish a safety strip from a dedicated bike lane.
        /// Without a template keep the current treatment of each side.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts-export", ts(optional))]
        automatic: Option<[bool; 2]>,
        median_guardrail: bool,
        bike_guardrail: bool,
    },
    RoadWalks {
        id: String,
        left: bool,
        right: bool,
    },
    RoadSidewalks {
        id: String,
        left: f64,
        right: f64,
    },
    RoadLaneCount {
        road: String,
        side: i32,
        start: f64,
        end: f64,
        count: usize,
        mode: movara_core::road_layout::TaperMode,
    },
    #[cfg_attr(feature = "ts-export", ts(skip))]
    RoadTapers {
        road: String,
        lane: i32,
        tapers: Vec<movara_core::road_layout::LaneTaper>,
    },
    RoadMarkingRange {
        road: String,
        lane: i32,
        start: f64,
        end: f64,
        pattern: String,
        color: String,
        width: f64,
    },
    RoadMarking {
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
    LaneStencils {
        id: String,
        stencils: Vec<crate::model::LaneStencil>,
    },
    SpeedBoards {
        id: String,
        boards: Vec<crate::model::SpeedBoard>,
    },
    RoadCrosswalks {
        id: String,
        auto_width: Option<f64>,
        crossings: Vec<[f64; 2]>,
    },
    RoadCrossing {
        id: String,
        crossing: bool,
    },
    Roads {
        id: String,
        set: RoadSettings,
    },
    #[cfg_attr(feature = "ts-export", ts(skip))]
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
    /// Remove source roads together and detach their surviving neighbours.
    DeleteSelection {
        ids: BTreeSet<String>,
    },
}

fn one_lane() -> usize {
    1
}

impl LayoutEdit {
    pub(super) fn changes_lane_count(&self) -> bool {
        matches!(
            self,
            Self::RoadLanes { .. } | Self::RoadLaneCount { .. } | Self::RoadTapers { .. }
        )
    }
}
