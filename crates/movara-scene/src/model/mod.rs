//! Authoring data. Road and lane geometry use the same units and analytic curves as the runtime.
mod junction;
mod span;
use crate::invalid;
pub(crate) use junction::JunctionSettings;
pub use junction::{
    ApproachControl, ApproachLayout, ApproachSign, JunctionControl, JunctionGeometry,
    MovementCurve, MovementRule,
};
use movara_core::{
    CoreError,
    road_layout::{
        JunctionSpec, LaneSection, LaneSpec, LaneTaper, MapContext, PlanGeometry, RoadLayout,
        RoadSpec,
    },
};
use serde::{Deserialize, Serialize};
pub use span::RoadSpan;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectLayout {
    #[serde(default, skip_serializing_if = "MapContext::is_empty")]
    pub context: MapContext,
    pub name: String,
    pub roads: Vec<AuthoredRoad>,
    pub junctions: Vec<JunctionSpec>,
    /// Authoring groups. Members retain their own road-relative coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub divided_roads: Vec<DividedRoad>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plaza_walks: Vec<Vec<movara_core::Vec3>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DividedRoad {
    pub forward: String,
    pub reverse: String,
    pub median: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RampAnchor {
    pub road: String,
    pub station: f64,
    pub merge: bool,
    pub radius: f64,
}
/// A displacement in world XY at a fixed station on the original analytic axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReferenceControl {
    pub s: f64,
    pub dx: f64,
    pub dy: f64,
}

/// Anchor heading (radians), incoming and outgoing lengths (metres).
/// Independent guides also specify incoming and outgoing bearings (radians).
/// All directions point along increasing road station.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RoadTangent {
    Linked([f64; 3]),
    Independent([f64; 5]),
}

impl RoadTangent {
    pub fn components(self) -> [f64; 5] {
        match self {
            Self::Linked([h, a, b]) => [h, a, b, h, h],
            Self::Independent(v) => v,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthoredRoad {
    pub spec: RoadSpec<AuthoredLane>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stencils: Vec<LaneStencil>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub median_guardrail: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bike_guardrail: bool,
    /// A tangent ramp attaches to an authored station, never a generated fragment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_anchor: Option<RampAnchor>,
    /// Local road axes are split by the scene compiler before building the network.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_junctions: bool,
    /// A circular, one-way reference line with priority over its radial approaches.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub roundabout: bool,
    /// Width of crossings generated at junction arms. Mid-block crossings are explicit objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub junction_crosswalk_width: Option<f64>,
    /// Editable tangent-intersection points. Repeat the first point to close a loop.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub control_points: Vec<[f64; 2]>,
    /// Radii in control order, excluding open endpoints or the repeated loop vertex.
    /// An empty list uses automatic radii throughout.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corner_radii: Vec<Option<f64>>,
    /// Optional cubic handles in control point order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tangents: Vec<Option<RoadTangent>>,
    /// Interior controls on explicit roads. The endpoints keep their existing connections.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reference_controls: Vec<ReferenceControl>,
    /// Unedited plan used to locate/reset anchors after a spline rebuild.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reference_base: Vec<PlanGeometry>,
}

impl std::ops::Deref for AuthoredRoad {
    type Target = RoadSpec<AuthoredLane>;
    fn deref(&self) -> &Self::Target {
        &self.spec
    }
}
impl std::ops::DerefMut for AuthoredRoad {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.spec
    }
}

impl AuthoredRoad {
    /// Only local axes use the editor's ground-relative frame. Explicit
    /// cycleways retain their authored access, including on bridges.
    pub fn shoulder_cycling(&self) -> bool {
        self.auto_junctions
            && !self.roundabout
            && self.ramp_anchor.is_none()
            && self.types.iter().all(|t| {
                matches!(
                    t.kind.as_str(),
                    "town"
                        | "townLocal"
                        | "townCollector"
                        | "townArterial"
                        | "townPlayStreet"
                        | "lowSpeed"
                )
            })
            && crate::compile::profile::range(self, 0., self.length)
                .iter()
                .all(|z| z.abs() < 2.)
    }

    pub fn has_reference(&self) -> bool {
        !self.reference_controls.is_empty() || !self.reference_base.is_empty()
    }
    fn into_spec(self) -> RoadSpec {
        let mut road = map_lanes(self.spec, |l| l.spec);
        road.shifted_reference |= !self.reference_base.is_empty();
        road
    }
}

pub type AuthoredSection = LaneSection<AuthoredLane>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthoredLane {
    pub spec: LaneSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tapers: Vec<LaneTaper>,
    /// Section-local target widths over the original imported polynomials.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub width_controls: Vec<[f64; 2]>,
    /// Shared target at the next section in increasing reference order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seam_width: Option<f64>,
}

impl std::ops::Deref for AuthoredLane {
    type Target = LaneSpec;
    fn deref(&self) -> &Self::Target {
        &self.spec
    }
}
impl std::ops::DerefMut for AuthoredLane {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.spec
    }
}

impl std::borrow::BorrowMut<LaneSpec> for AuthoredLane {
    fn borrow_mut(&mut self) -> &mut LaneSpec {
        &mut self.spec
    }
}
impl std::borrow::Borrow<LaneSpec> for AuthoredLane {
    fn borrow(&self) -> &LaneSpec {
        &self.spec
    }
}

fn map_lanes<L, T>(r: RoadSpec<L>, mut map: impl FnMut(L) -> T) -> RoadSpec<T> {
    RoadSpec {
        shifted_reference: r.shifted_reference,
        infrastructure: r.infrastructure,
        railroad: r.railroad,
        user_data: r.user_data,
        id: r.id,
        name: r.name,
        length: r.length,
        junction_id: r.junction_id,
        right_hand_traffic: r.right_hand_traffic,
        types: r.types,
        predecessor: r.predecessor,
        successor: r.successor,
        geometries: r.geometries,
        elevations: r.elevations,
        bank_angles: r.bank_angles,
        lateral_surface: r.lateral_surface,
        lane_offsets: r.lane_offsets,
        temporary_lanes: r.temporary_lanes,
        signals: r.signals,
        signal_references: r.signal_references,
        objects: r.objects,

        lane_sections: r
            .lane_sections
            .into_iter()
            .map(|s| LaneSection {
                user_data: s.user_data,
                length: s.length,
                s: s.s,
                center: s.center.map(&mut map),
                left: s.left.into_iter().map(&mut map).collect(),
                right: s.right.into_iter().map(&mut map).collect(),
            })
            .collect(),
    }
}
impl From<RoadLayout> for ProjectLayout {
    fn from(layout: RoadLayout) -> Self {
        Self {
            plaza_walks: vec![],
            context: layout.context,
            name: layout.name,
            junctions: layout.junctions,
            divided_roads: vec![],
            roads: layout
                .roads
                .into_iter()
                .map(|r| AuthoredRoad {
                    spec: map_lanes(r, |lane| AuthoredLane {
                        spec: lane,
                        tapers: vec![],
                        width_controls: vec![],
                        seam_width: None,
                    }),
                    auto_junctions: false,
                    roundabout: false,
                    junction_crosswalk_width: None,
                    control_points: vec![],
                    corner_radii: vec![],
                    tangents: vec![],
                    reference_controls: vec![],
                    stencils: vec![],
                    reference_base: vec![],
                    median_guardrail: false,
                    bike_guardrail: false,
                    ramp_anchor: None,
                })
                .collect(),
        }
    }
}
impl ProjectLayout {
    pub(crate) fn into_geometry(self) -> RoadLayout {
        RoadLayout {
            context: self.context,
            name: self.name,
            roads: self
                .roads
                .into_iter()
                .map(AuthoredRoad::into_spec)
                .collect(),
            junctions: self.junctions,
        }
    }
    // Sampling and contact discovery require valid station domains before cuts.
    pub(crate) fn validate_authoring(&self) -> Result<(), CoreError> {
        self.validate_controls()?;
        self.clone().into_geometry().validate_geometry()
    }

    pub(crate) fn validate_controls(&self) -> Result<(), CoreError> {
        for road in &self.roads {
            let id = &road.id;
            for section in &road.lane_sections {
                for lane in section
                    .left
                    .iter()
                    .chain(&section.right)
                    .chain(&section.center)
                {
                    if (!lane.tapers.is_empty() && (!road.auto_junctions || lane.id == 0))
                        || (lane.taper.is_some() && road.auto_junctions)
                        || (lane.id == 0
                            && (lane.seam_width.is_some() || !lane.width_controls.is_empty()))
                    {
                        return Err(invalid(format!(
                            "Road {id} lane {} has incompatible width controls",
                            lane.id
                        )));
                    }
                }
            }
            if !road.tangents.is_empty() && (!road.auto_junctions || road.control_points.is_empty())
            {
                return Err(invalid(format!(
                    "Road {id} needs an editable path for tangent handles"
                )));
            }
            if road.has_reference() {
                if road.auto_junctions || !road.control_points.is_empty() {
                    return Err(invalid(format!(
                        "road {id} has conflicting reference controls"
                    )));
                }
                let mut prev = ReferenceControl {
                    s: 0.,
                    dx: 0.,
                    dy: 0.,
                };
                let end = ReferenceControl {
                    s: road.length,
                    ..prev
                };
                for &p in road.reference_controls.iter().chain([&end]) {
                    let span = p.s - prev.s;
                    if !span.is_finite()
                        || span <= 0.
                        || !p.dx.is_finite()
                        || !p.dy.is_finite()
                        || (road.reference_base.is_empty() && (p.dx != 0. || p.dy != 0.))
                    {
                        return Err(invalid(format!(
                            "Road {id}: invalid reference controls near s={:.2} m",
                            p.s
                        )));
                    }
                    prev = p;
                }
            }
        }
        Ok(())
    }
}

/// A physical speed sign on one carriageway, keyed by reference station and lane sign.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedBoard {
    pub station: f64,
    pub side: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub face: Option<BoardFace>,
    /// None lifts the posted limit when the face is unspecified.
    pub kph: Option<f64>,
    /// Inclusive OpenDRIVE lane ranges. An absent list applies to the
    /// complete carriageway. Keep separate ranges separate when editing.
    #[serde(default)]
    pub validity: Vec<(i32, i32)>,
    /// Sign centre above the road. None uses the standard mounting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub height_m: Option<f64>,
}

impl AuthoredRoad {
    pub fn speed_boards(&self) -> Vec<SpeedBoard> {
        if !self.auto_junctions {
            return Vec::new();
        }
        self.signals
            .iter()
            .map(|sign| SpeedBoard {
                station: sign.s,
                side: if sign.orientation == "+" { -1 } else { 1 },
                kph: sign.value,
                face: BoardFace::decode(&sign.signal_type),
                validity: sign.validity.clone(),
                height_m: (sign.z_offset != 0.).then_some(sign.z_offset),
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum BoardFace {
    Stop,
    Yield,
    NoEntry,
    NoParking,
    NoStopping,
    KeepRight,
    StraightOnly,
    CyclePath,
    Parking,
    PedestrianCrossing,
}
impl BoardFace {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Stop => "206",
            Self::Yield => "205",
            Self::NoEntry => "267",
            Self::NoParking => "286",
            Self::NoStopping => "283",
            Self::KeepRight => "222",
            Self::StraightOnly => "209-30",
            Self::CyclePath => "237",
            Self::Parking => "314",
            Self::PedestrianCrossing => "350",
        }
    }
    pub(crate) fn decode(code: &str) -> Option<Self> {
        use BoardFace::*;
        [
            Stop,
            Yield,
            NoEntry,
            NoParking,
            NoStopping,
            KeepRight,
            StraightOnly,
            CyclePath,
            Parking,
            PedestrianCrossing,
        ]
        .into_iter()
        .find(|v| v.code() == code)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct LaneStencil {
    pub station: f64,
    pub lane: i32,
    pub length: f64,
    pub kind: movara_core::road_layout::PavementKind,
    pub text: String,
}
