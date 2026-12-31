//! Parametric road definitions in metres, radians and seconds. Z points up.
//! The compiler accepts the same layout from native tools and file importers.
mod boards;
mod context;
mod curve;
mod infrastructure;
mod lateral;
mod layers;
mod objects;
mod properties;
mod rail;
mod sign_rules;
mod source_record;

pub use boards::{BoardLinks, BoardSign, DisplayArea, MessageBoard, StaticBoard};
pub use context::{
    ControllerBinding, CrossPath, CrossPathEnd, CrossPathLink, DeviceKind, DeviceReference,
    JunctionContext, JunctionGroup, MapContext, MapOffset, SignalController, SignalDetails,
    SignalPosition, SignalTarget, UserAttribute, VirtualJunction,
};
pub(crate) use curve::{LaneDistances, LanePath, RoadAxis};
pub use infrastructure::{
    Infrastructure, ObjectReference, RoadStructure, StructureKind, SurfaceFile,
};
pub use lateral::{LateralSurface, ShapeSection, SurfaceStrip};
pub use layers::{LaneLayer, LaneLinks};
pub use objects::{
    ObjectBorder, ObjectDetails, ObjectMarking, ObjectMaterial, ObjectOutline, ObjectPolyline,
    ObjectRepeat, ObjectSurface, ObjectVertex, ParkingSpace, VertexPosition,
};
pub use properties::{LaneAccess, LaneHeight, LaneMaterial, LaneProperties, LaneRule};
pub use rail::{
    Platform, PlatformSegment, RailStation, Railroad, StationSize, SwitchPartner, SwitchPosition,
    TrackContact, TrackSwitch,
};
pub use sign_rules::{SignRule, SignUser};
pub use source_record::{SourceChild, SourceRecord};

use crate::error::CoreError;
use crate::math::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoadLayout {
    #[serde(default, skip_serializing_if = "MapContext::is_empty")]
    pub context: MapContext,
    pub name: String,
    pub roads: Vec<RoadSpec>,
    pub junctions: Vec<JunctionSpec>,
}

pub(crate) const STATION_TOLERANCE: f64 = 1e-4;

/// Cubic polynomial `a + b*ds + c*ds^2 + d*ds^3` valid for `s >= s0`.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CubicPoly {
    pub s0: f64,
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
}

impl CubicPoly {
    pub fn eval(&self, s: f64) -> f64 {
        let ds = s - self.s0;
        self.a + ds * (self.b + ds * (self.c + ds * self.d))
    }

    pub fn deriv(&self, s: f64) -> f64 {
        let ds = s - self.s0;
        self.b + ds * (2.0 * self.c + 3.0 * self.d * ds)
    }
}

/// Parametric geometry primitive inside `<planView>`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PlanGeometryKind {
    Line,
    Arc {
        curvature: f64,
    },
    Spiral {
        curv_start: f64,
        curv_end: f64,
    },
    ParamPoly3 {
        a_u: f64,
        b_u: f64,
        c_u: f64,
        d_u: f64,
        a_v: f64,
        b_v: f64,
        c_v: f64,
        d_v: f64,
        /// True when `pRange="arcLength"`, false when `pRange="normalized"` (default `[0, 1]`).
        arc_length_range: bool,
    },
}

/// One `<geometry>` element in `<planView>`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlanGeometry {
    pub s: f64,
    pub x: f64,
    pub y: f64,
    pub hdg: f64,
    pub length: f64,
    pub kind: PlanGeometryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkElementType {
    Road,
    Junction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContactPoint {
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadLinkTarget {
    pub element_type: LinkElementType,
    pub element_id: String,
    pub contact_point: Option<ContactPoint>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaneSpeed {
    pub s_offset: f64,
    pub mps: f64,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RoadSpeed {
    LimitMps(f64),
    Undefined,
    Unlimited,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadType {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    pub s: f64,
    pub kind: String,
    pub speed: Option<RoadSpeed>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaneSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_data: Vec<UserAttribute>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper: Option<LaneTaper>,
    pub id: i32,
    pub lane_type: String,
    #[serde(default)]
    pub level: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<LaneDirection>,
    pub widths: Vec<CubicPoly>,
    #[serde(default)]
    pub road_marks: Vec<RoadMarkSpec>,
    #[serde(default, skip_serializing_if = "LaneLinks::is_empty")]
    pub predecessors: LaneLinks,
    #[serde(default, skip_serializing_if = "LaneLinks::is_empty")]
    pub successors: LaneLinks,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub road_works: bool,
    pub speeds: Vec<LaneSpeed>,
    #[serde(default, skip_serializing_if = "LaneProperties::is_empty")]
    pub properties: LaneProperties,
}

/// Stations are in reference order. Either end can be the wide end.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LaneTaper {
    pub wide: f64,
    pub tip: f64,
    pub mode: TaperMode,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaperMode {
    Shared,
    Inner,
    Outer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaneDirection {
    Standard,
    Reversed,
    Both,
}

impl LaneSpec {
    /// An automatic edge strip, which can be closed to cyclists by
    /// width or road type. OpenDRIVE lane type carries current access.
    pub const CYCLE_SHOULDER: &str = "movara.cycleShoulder";

    pub fn set_automatic_shoulder(&mut self) {
        self.user_data.retain(|v| v.code != Self::CYCLE_SHOULDER);
        self.user_data.push(UserAttribute {
            code: Self::CYCLE_SHOULDER.into(),
            value: Some("true".into()),
            records: vec![],
        });
    }

    pub fn automatic_shoulder(&self) -> bool {
        self.user_data
            .iter()
            .any(|v| v.code == Self::CYCLE_SHOULDER && v.value.as_deref() == Some("true"))
    }

    /// GB 5768.3-2009 figures 43–46. Use posted speeds as a proxy when
    /// authoring a new mark. Imported marks retain their explicit dimensions.
    pub fn guide_arrow_length(&self, local_s: f64, road_type: Option<&RoadType>) -> f64 {
        let speed = self
            .speeds
            .iter()
            .rev()
            .find(|r| r.s_offset <= local_s)
            .map(|r| r.mps)
            .or_else(|| match road_type?.speed? {
                RoadSpeed::LimitMps(v) => Some(v),
                _ => None,
            });
        // Round away sub-millimetre/s precision loss in exported speed limits.
        let kmh = (speed.unwrap_or_default() * 3600.).round() / 1000.;
        if kmh <= 40. {
            3.
        } else if kmh <= 60. && road_type.is_some_and(|r| r.kind.starts_with("town")) {
            4.5
        } else if kmh < 100. {
            6.
        } else {
            9.
        }
    }

    /// Travel of the primary traversal relative to increasing road station.
    pub fn forward<L>(&self, road: &RoadSpec<L>) -> bool {
        ((self.id < 0) == road.right_hand_traffic)
            ^ (self.direction == Some(LaneDirection::Reversed))
    }

    pub fn bidirectional(&self) -> bool {
        self.direction == Some(LaneDirection::Both)
            || (self.direction.is_none() && self.lane_type == "bidirectional")
    }

    pub fn is_travel_lane(&self) -> bool {
        self.id != 0
            && (Self::is_motor_lane_type(&self.lane_type)
                || matches!(self.lane_type.as_str(), "biking" | "bicycle"))
    }

    pub fn is_motor_lane_type(kind: &str) -> bool {
        matches!(
            kind,
            "driving"
                | "bidirectional"
                | "entry"
                | "exit"
                | "onRamp"
                | "offRamp"
                | "connectingRamp"
        )
    }

    pub(crate) fn width_at(&self, road_id: &str, local_s: f64) -> Result<f64, CoreError> {
        let width = active_poly(&self.widths, local_s).map_or(0.0, |p| p.eval(local_s));
        if !width.is_finite() || width < -1e-9 {
            return Err(map_error(format!(
                "road {road_id} lane {} has invalid width {width} at sOffset={local_s}",
                self.id
            )));
        }
        // Tapering widths can be a few ulps below zero at section boundaries.
        Ok(width.max(0.0))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "L: Serialize", deserialize = "L: Deserialize<'de>"))]
pub struct LaneSection<L = LaneSpec> {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_data: Vec<UserAttribute>,
    /// Explicit termination is available on temporary sections only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    pub s: f64,
    #[serde(default)]
    pub center: Option<L>,
    /// Left lanes (`id > 0`), sorted ascending by `id` (innermost `1` first).
    pub left: Vec<L>,
    /// Right lanes (`id < 0`), sorted descending by `id` (innermost `-1` first).
    pub right: Vec<L>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalSpec {
    #[serde(default, skip_serializing_if = "SignalDetails::is_empty")]
    pub details: SignalDetails,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<SignalTarget>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temporary: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invalidated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approach: Option<ApproachKey>,
    pub stop_line: bool,
    pub id: String,
    pub name: String,
    pub s: f64,
    pub t: f64,
    pub z_offset: f64,
    pub h_offset: f64,
    pub orientation: String,
    pub dynamic: bool,
    pub signal_type: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub subtype: String,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    /// Inclusive OpenDRIVE lane ID ranges.
    #[serde(default)]
    pub validity: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalReferenceSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_data: Vec<UserAttribute>,
    pub id: String,
    pub s: f64,
    pub t: f64,
    pub orientation: String,
    pub validity: Vec<(i32, i32)>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PavementKind {
    /// Individual painted stripes in the neutral area of a fork or merge.
    Gore,
    StopLine,
    YieldLine,
    StopText,
    ArrowMergeLeft,
    ArrowMergeRight,
    ArrowUturn,
    ArrowThroughUturn,
    ArrowLeftUturn,
    ArrowLeft,
    ArrowRight,
    ArrowThrough,
    ArrowLeftThrough,
    ArrowThroughRight,
    ArrowLeftRight,
    ArrowLeftThroughRight,
    OtherStencil,
}

/// OpenDRIVE roadMark name for the second stop line of a left-turn bay.
pub const LEFT_WAIT_LINE: &str = "Left turn waiting line";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OutlinePoint {
    /// A local analytic segment, retained separately from point-based outlines.
    CurveLocal {
        id: Option<u64>,
        u: f64,
        v: f64,
        z: f64,
        height: f64,
        length: f64,
        hdg: f64,
        kind: PlanGeometryKind,
    },
    Local {
        id: Option<u64>,
        u: f64,
        v: f64,
        z: f64,
        height: f64,
    },
    Road {
        id: Option<u64>,
        s: f64,
        t: f64,
        dz: f64,
        height: f64,
    },
}

/// Side is -1 before the junction, +1 after.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ApproachKey {
    pub junction: String,
    pub road: String,
    pub visit: usize,
    pub side: i32,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossingOwner {
    Midblock,
    /// A mid-block crossing from a protected refuge to an outer footway.
    Refuge,
    Approach(ApproachKey),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadObjectSpec {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temporary: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invalidated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossing_owner: Option<CrossingOwner>,
    pub pavement: Option<PavementKind>,
    pub outlines: Vec<ObjectOutline>,
    #[serde(default, skip_serializing_if = "ObjectDetails::is_empty")]
    pub details: ObjectDetails,
    pub id: String,
    pub name: String,
    pub object_type: String,
    pub s: f64,
    pub t: f64,
    pub z_offset: f64,
    pub hdg: f64,
    pub length: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadSpec<L = LaneSpec> {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shifted_reference: bool,
    #[serde(default, skip_serializing_if = "Infrastructure::is_empty")]
    pub infrastructure: Infrastructure,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub railroad: Option<Railroad>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_data: Vec<UserAttribute>,
    pub id: String,
    pub name: String,
    pub length: f64,
    /// `None` when `junction="-1"`; `Some(junction_id)` when inside a junction.
    pub junction_id: Option<String>,
    /// True for right-hand traffic (`rule="RHT"` or omitted).
    pub right_hand_traffic: bool,
    pub types: Vec<RoadType>,
    pub predecessor: Option<RoadLinkTarget>,
    pub successor: Option<RoadLinkTarget>,
    pub geometries: Vec<PlanGeometry>,
    pub elevations: Vec<CubicPoly>,
    /// Bank in radians, positive when the left road edge is higher.
    pub bank_angles: Vec<CubicPoly>,
    #[serde(default, skip_serializing_if = "LateralSurface::is_flat")]
    pub lateral_surface: LateralSurface,
    pub lane_offsets: Vec<CubicPoly>,
    pub lane_sections: Vec<LaneSection<L>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temporary_lanes: Option<LaneLayer>,
    pub signals: Vec<SignalSpec>,
    #[serde(default)]
    pub signal_references: Vec<SignalReferenceSpec>,
    pub objects: Vec<RoadObjectSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionLaneLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap_zone: Option<f64>,
    pub from: i32,
    pub to: i32,
}

impl RoadSpec {
    /// Signed reference-line offset of the lane's inner edge in road
    /// coordinates. The station is local to the specified lane section.
    pub fn lane_inner_offset(
        &self,
        section: usize,
        id: i32,
        station: f64,
    ) -> Result<f64, CoreError> {
        let section = self
            .lane_sections
            .get(section)
            .ok_or_else(|| map_error("Invalid section for lane offset"))?;
        let s = section.s + station;
        let mut t = active_poly(&self.lane_offsets, s).map_or(0., |p| p.eval(s));
        let side = if id > 0 {
            &section.left
        } else {
            &section.right
        };
        for lane in side {
            if lane.id == id {
                return Ok(t);
            }
            t += f64::from(id.signum()) * lane.width_at(&self.id, station)?;
        }
        Err(map_error(format!(
            "road {} has no lane {id} in section at {}",
            self.id, section.s
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionConnection {
    /// Ordinals of the incoming and outgoing passes at a generated crossing.
    #[serde(default)]
    pub visits: [usize; 2],
    pub id: String,
    pub incoming_road: String,
    pub connecting_road: String,
    pub contact_point: ContactPoint,
    pub lane_links: Vec<JunctionLaneLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionSpec {
    /// Design centre and radius in metres. Independent of turn counts and sampling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub central_island: Option<(crate::Vec3, f64)>,
    #[serde(default, skip_serializing_if = "JunctionContext::is_empty")]
    pub context: JunctionContext,
    /// Direct connections lead to an exterior road without a connector.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
    /// Disabled directed edges at connector entrances or downstream forks.
    /// A pair of exterior lanes restricts only that approach-to-exit movement.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub blocked_entries: std::collections::BTreeSet<[crate::LaneKey; 2]>,
    pub id: String,
    pub name: String,
    /// Orientation of the local east-west signal group, in radians.
    #[serde(default)]
    pub signal_heading: f64,
    pub connections: Vec<JunctionConnection>,
}

/// OpenDRIVE roadMark attributes and ordered stroke definitions. Offsets are in metres.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadMarkSpec {
    pub s_offset: f64,
    pub kind: String,
    pub color: String,
    pub weight: String,
    pub material: String,
    pub width: f64,
    pub height: f64,
    /// Relative to increasing/decreasing lane IDs, independent of travel direction.
    pub lane_change: String,
    pub type_name: Option<String>,
    pub type_width: Option<f64>,
    pub lines: Vec<RoadMarkLine>,
    pub sway: Vec<CubicPoly>,
}

/// A repeating type/line or a single explicit/line, relative to the parent roadMark.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadMarkLine {
    pub explicit: bool,
    pub length: f64,
    pub space: f64,
    pub t_offset: f64,
    pub s_offset: f64,
    pub width: f64,
    pub color: String,
    pub rule: String,
}

/// Evaluated 3D pose on a road reference line or lane centerline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurveSample3D {
    pub position: Vec3,
    pub heading: f64,
    /// Pitch in radians in Z-up frame (positive slope `dz/ds > 0` => negative pitch around local +Y).
    pub pitch: f64,
    /// Bank in the direction of travel, positive when the left edge is higher.
    pub roll: f64,
    /// Signed horizontal curvature in travel direction (1/m), positive for a left turn.
    pub curvature: f64,
    pub width: f64,
}

impl CurveSample3D {
    /// Unit cross-section direction in the vertical plane normal to the plan tangent.
    pub(crate) fn lateral_axis(&self) -> Vec3 {
        let (sin, cos) = self.heading.sin_cos();
        let (rise, run) = self.roll.sin_cos();
        Vec3::new(-sin * run, cos * run, rise)
    }
}

pub(crate) fn map_error(reason: impl Into<String>) -> CoreError {
    CoreError::MapValidation {
        reason: reason.into(),
    }
}

pub(crate) fn parameter_error(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::InvalidParameter {
        field: field.to_owned(),
        reason: reason.into(),
    }
}

pub(crate) fn checked_station(s: f64, start: f64, end: f64) -> Result<f64, CoreError> {
    if !s.is_finite() || s < start - STATION_TOLERANCE || s > end + STATION_TOLERANCE {
        return Err(parameter_error(
            "s",
            format!("{s} is outside [{start}, {end}]"),
        ));
    }
    if !start.is_finite() || !end.is_finite() || end < start {
        return Err(map_error("invalid station interval"));
    }
    Ok(s.clamp(start, end))
}

pub(crate) fn active_poly(polys: &[CubicPoly], s: f64) -> Option<&CubicPoly> {
    let count = polys.partition_point(|poly| poly.s0 <= s);
    count.checked_sub(1).map(|index| &polys[index])
}

fn ordered(mut stations: impl Iterator<Item = f64>) -> bool {
    let mut last = -1.;
    stations.all(|s| {
        let valid = s.is_finite() && s >= 0. && s > last;
        last = s;
        valid
    })
}

impl RoadLayout {
    /// Check ordering before using binary search or sampling a saved or edited layout.
    pub fn validate_geometry(&self) -> Result<(), CoreError> {
        self.validate_device_references()?;
        self.validate_infrastructure()?;
        self.validate_railroad()?;
        for road in &self.roads {
            for o in &road.objects {
                o.validate_details(road)?;
            }
            let id = &road.id;
            let mut end = 0.;
            for g in &road.geometries {
                if !g.length.is_finite() || g.length <= 0. || (g.s - end).abs() > STATION_TOLERANCE
                {
                    return Err(map_error(format!("road {id} invalid geometry at {}", g.s)));
                }
                end = g.s + g.length;
            }
            if id.trim().is_empty()
                || !road.length.is_finite()
                || road.length <= 0.
                || road.geometries.is_empty()
                || (end - road.length).abs() > STATION_TOLERANCE
                || !ordered(road.geometries.iter().map(|g| g.s))
                || !ordered(road.elevations.iter().map(|p| p.s0))
                || !ordered(road.bank_angles.iter().map(|p| p.s0))
                || !ordered(road.lane_offsets.iter().map(|p| p.s0))
            {
                return Err(map_error(format!(
                    "invalid geometry or profile on road {id}"
                )));
            }
            road.lateral_surface.validate(road)?;
            if !ordered(road.types.iter().map(|t| t.s)) || road.types.iter().any(|t| {
                t.s >= road.length
                    || matches!(t.speed,Some(RoadSpeed::LimitMps(v)) if !v.is_finite() || v < 0.)
            }) {
                return Err(map_error(format!(
                    "invalid road type or speed on road {id}"
                )));
            }
            layers::validate(road)?;
        }
        Ok(())
    }
}

// Check both one-sided endpoints and every interior extremum. A sampled
// centerline can miss a short overlap between independent cubic borders.
pub(crate) fn nonnegative(p: CubicPoly, end: f64) -> bool {
    minimum(p, end).is_some_and(|(value, _)| value >= -1e-9)
}

fn minimum(p: CubicPoly, end: f64) -> Option<(f64, f64)> {
    let first = p.eval(p.s0);
    if !first.is_finite() {
        return None;
    }
    let mut result = (first, p.s0);
    let mut check = |s| {
        let value = p.eval(s);
        if value < result.0 {
            result = (value, s);
        }
        value.is_finite().then_some(())
    };
    check(end)?;
    let mut stationary = |ds| {
        if ds > 0. && ds < end - p.s0 {
            check(p.s0 + ds)?;
        }
        Some(())
    };
    if p.d == 0. {
        if p.c != 0. {
            stationary(-p.b / (2. * p.c))?;
        }
    } else {
        let disc = p.c * p.c - 3. * p.d * p.b;
        if disc > 0. {
            let q = -p.c - disc.sqrt().copysign(p.c);
            stationary(q / (3. * p.d))?;
            stationary(p.b / q)?;
        }
    }
    Some(result)
}
