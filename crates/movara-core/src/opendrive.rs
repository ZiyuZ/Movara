//! Pure-Rust ASAM OpenDRIVE (`.xodr`, 1.4–1.8) parser and analytical geometry evaluator.
//!
//! Coordinate convention: OpenDRIVE native right-handed Z-up (`+X` east, `+Y` north, `+Z` up),
//! matching `movara-core` with zero axis swapping.

use std::f64::consts::PI;
use std::path::Path;

use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::math::{Vec3, normalize_angle};

mod markings;
pub use markings::{RoadMarkLine, RoadMarkSpec};

const STATION_TOLERANCE: f64 = 1e-4;

/// Cubic polynomial `a + b*ds + c*ds^2 + d*ds^3` valid for `s >= s0`.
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaneSpec {
    pub id: i32,
    pub lane_type: String,
    pub widths: Vec<CubicPoly>,
    #[serde(default)]
    pub road_marks: Vec<RoadMarkSpec>,
    pub predecessor_id: Option<i32>,
    pub successor_id: Option<i32>,
    pub speed_limit: Option<f64>,
}

impl LaneSpec {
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
pub struct LaneSection {
    pub s: f64,
    #[serde(default)]
    pub center: Option<LaneSpec>,
    /// Left lanes (`id > 0`), sorted ascending by `id` (innermost `1` first).
    pub left: Vec<LaneSpec>,
    /// Right lanes (`id < 0`), sorted descending by `id` (innermost `-1` first).
    pub right: Vec<LaneSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalSpec {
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
    pub id: String,
    pub s: f64,
    pub t: f64,
    pub orientation: String,
    pub validity: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PavementKind {
    StopLine,
    StopText,
    ArrowLeft,
    ArrowRight,
    OtherStencil,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadObjectSpec {
    pub pavement: Option<PavementKind>,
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
pub struct RoadSpec {
    pub id: String,
    pub name: String,
    pub length: f64,
    /// `None` when `junction="-1"`; `Some(junction_id)` when inside a junction.
    pub junction_id: Option<String>,
    /// True for right-hand traffic (`rule="RHT"` or omitted).
    pub right_hand_traffic: bool,
    pub predecessor: Option<RoadLinkTarget>,
    pub successor: Option<RoadLinkTarget>,
    pub geometries: Vec<PlanGeometry>,
    pub elevations: Vec<CubicPoly>,
    pub lane_offsets: Vec<CubicPoly>,
    pub lane_sections: Vec<LaneSection>,
    pub signals: Vec<SignalSpec>,
    #[serde(default)]
    pub signal_references: Vec<SignalReferenceSpec>,
    pub objects: Vec<RoadObjectSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JunctionLaneLink {
    pub from: i32,
    pub to: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JunctionConnection {
    pub id: String,
    pub incoming_road: String,
    pub connecting_road: String,
    pub contact_point: ContactPoint,
    pub lane_links: Vec<JunctionLaneLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JunctionSpec {
    pub id: String,
    pub name: String,
    pub connections: Vec<JunctionConnection>,
}

/// Parsed OpenDRIVE document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenDriveMap {
    pub rev_major: u16,
    pub rev_minor: u16,
    pub name: String,
    pub roads: Vec<RoadSpec>,
    pub junctions: Vec<JunctionSpec>,
}

/// Evaluated 3D pose on a road reference line or lane centerline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurveSample3D {
    pub position: Vec3,
    pub heading: f64,
    /// Pitch in radians in Z-up frame (positive slope `dz/ds > 0` => negative pitch around local +Y).
    pub pitch: f64,
    pub width: f64,
}

/// Parse an OpenDRIVE XML string into [`OpenDriveMap`].
pub fn parse_xodr(xml: &str) -> Result<OpenDriveMap, CoreError> {
    let document = Document::parse(xml).map_err(|err| map_error(err.to_string()))?;
    let root = document.root_element();
    if !root.has_tag_name("OpenDRIVE") {
        return Err(map_error("expected <OpenDRIVE> root"));
    }
    let header = required_child(root, "header")?;
    let rev_major = scalar(header, "revMajor")?;
    let rev_minor = scalar(header, "revMinor")?;
    if rev_major != 1 || !(4..=8).contains(&rev_minor) {
        return Err(xml_error(
            header,
            format!("unsupported OpenDRIVE revision {rev_major}.{rev_minor}"),
        ));
    }
    let roads = children(root, "road")
        .map(parse_road)
        .collect::<Result<Vec<_>, _>>()?;
    let junctions = children(root, "junction")
        .map(parse_junction)
        .collect::<Result<Vec<_>, _>>()?;
    check_ids("road", roads.iter().map(|road| road.id.as_str()))?;
    check_ids(
        "junction",
        junctions.iter().map(|junction| junction.id.as_str()),
    )?;
    Ok(OpenDriveMap {
        rev_major,
        rev_minor,
        name: header.attribute("name").unwrap_or_default().to_owned(),
        roads,
        junctions,
    })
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

fn xml_error(node: Node<'_, '_>, reason: impl std::fmt::Display) -> CoreError {
    let position = node.document().text_pos_at(node.range().start);
    map_error(format!(
        "<{}> at {position}: {reason}",
        node.tag_name().name()
    ))
}

fn children<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(move |child| child.has_tag_name(name))
}

fn optional_child<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> Result<Option<Node<'a, 'input>>, CoreError> {
    let mut elements = children(node, name);
    let child = elements.next();
    if elements.next().is_some() {
        return Err(xml_error(node, format!("duplicate <{name}>")));
    }
    Ok(child)
}

fn required_child<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> Result<Node<'a, 'input>, CoreError> {
    optional_child(node, name)?.ok_or_else(|| xml_error(node, format!("missing <{name}>")))
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str, CoreError> {
    node.attribute(name)
        .ok_or_else(|| xml_error(node, format!("missing attribute {name}")))
}

fn identifier(node: Node<'_, '_>, name: &str) -> Result<String, CoreError> {
    let value = attr(node, name)?;
    if value.trim().is_empty() {
        return Err(xml_error(node, format!("{name} must be nonempty")));
    }
    Ok(value.to_owned())
}

fn check_ids<'a>(tag: &str, ids: impl Iterator<Item = &'a str>) -> Result<(), CoreError> {
    let mut ids = ids.collect::<Vec<_>>();
    ids.sort_unstable();
    if let Some(pair) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(map_error(format!("duplicate {tag} ID {}", pair[0])));
    }
    Ok(())
}

fn scalar<T: std::str::FromStr>(node: Node<'_, '_>, name: &str) -> Result<T, CoreError> {
    attr(node, name)?
        .trim()
        .parse()
        .map_err(|_| xml_error(node, format!("invalid numeric attribute {name}")))
}

fn number(node: Node<'_, '_>, name: &str) -> Result<f64, CoreError> {
    let value: f64 = scalar(node, name)?;
    if !value.is_finite() {
        return Err(xml_error(node, format!("{name} must be finite")));
    }
    Ok(value)
}

fn optional_number(node: Node<'_, '_>, name: &str) -> Result<f64, CoreError> {
    match node.attribute(name) {
        Some(_) => number(node, name),
        None => Ok(0.0),
    }
}

fn contact_point(node: Node<'_, '_>, value: &str) -> Result<ContactPoint, CoreError> {
    match value {
        "start" => Ok(ContactPoint::Start),
        "end" => Ok(ContactPoint::End),
        _ => Err(xml_error(node, format!("invalid contactPoint {value:?}"))),
    }
}

fn parse_road_link(node: Node<'_, '_>) -> Result<RoadLinkTarget, CoreError> {
    let element_type = match attr(node, "elementType")? {
        "road" => LinkElementType::Road,
        "junction" => LinkElementType::Junction,
        _ => return Err(xml_error(node, "elementType must be road or junction")),
    };
    Ok(RoadLinkTarget {
        element_type,
        element_id: identifier(node, "elementId")?,
        contact_point: node
            .attribute("contactPoint")
            .map(|value| contact_point(node, value))
            .transpose()?,
    })
}

fn parse_geometry(node: Node<'_, '_>) -> Result<PlanGeometry, CoreError> {
    let mut primitives = node.children().filter(Node::is_element).filter(|child| {
        !matches!(
            child.tag_name().name(),
            "userData" | "include" | "dataQuality"
        )
    });
    let primitive = primitives
        .next()
        .ok_or_else(|| xml_error(node, "missing geometry primitive"))?;
    if primitives.next().is_some() {
        return Err(xml_error(node, "expected exactly one geometry primitive"));
    }
    let kind = match primitive.tag_name().name() {
        "line" => PlanGeometryKind::Line,
        "arc" => PlanGeometryKind::Arc {
            curvature: number(primitive, "curvature")?,
        },
        "spiral" => PlanGeometryKind::Spiral {
            curv_start: number(primitive, "curvStart")?,
            curv_end: number(primitive, "curvEnd")?,
        },
        "paramPoly3" => PlanGeometryKind::ParamPoly3 {
            a_u: number(primitive, "aU")?,
            b_u: number(primitive, "bU")?,
            c_u: number(primitive, "cU")?,
            d_u: number(primitive, "dU")?,
            a_v: number(primitive, "aV")?,
            b_v: number(primitive, "bV")?,
            c_v: number(primitive, "cV")?,
            d_v: number(primitive, "dV")?,
            arc_length_range: match primitive.attribute("pRange").unwrap_or("normalized") {
                "normalized" => false,
                "arcLength" => true,
                _ => return Err(xml_error(primitive, "invalid pRange")),
            },
        },
        name => {
            return Err(xml_error(
                primitive,
                format!("unsupported geometry primitive {name}"),
            ));
        }
    };
    let s = number(node, "s")?;
    let length = number(node, "length")?;
    if s < 0.0 || length <= 0.0 || !(s + length).is_finite() {
        return Err(xml_error(
            node,
            "geometry requires a nonnegative start and positive finite length",
        ));
    }
    Ok(PlanGeometry {
        s,
        x: number(node, "x")?,
        y: number(node, "y")?,
        hdg: number(node, "hdg")?,
        length,
        kind,
    })
}

fn parse_polys(
    node: Node<'_, '_>,
    tag: &'static str,
    station: &str,
) -> Result<Vec<CubicPoly>, CoreError> {
    let mut polys = children(node, tag)
        .map(|part| {
            Ok(CubicPoly {
                s0: number(part, station)?,
                a: number(part, "a")?,
                b: number(part, "b")?,
                c: number(part, "c")?,
                d: number(part, "d")?,
            })
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    polys.sort_by(|a, b| a.s0.total_cmp(&b.s0));
    if polys.first().is_some_and(|poly| poly.s0 < 0.0)
        || polys.windows(2).any(|pair| pair[0].s0 >= pair[1].s0)
    {
        return Err(xml_error(
            node,
            format!("<{tag}> stations must be nonnegative and unique"),
        ));
    }
    Ok(polys)
}

fn parse_lane(node: Node<'_, '_>) -> Result<LaneSpec, CoreError> {
    let id = scalar(node, "id")?;
    let lane_type = identifier(node, "type")?;
    let widths = parse_polys(node, "width", "sOffset")?;
    if widths.is_empty()
        && (children(node, "border").next().is_some()
            || matches!(lane_type.as_str(), "driving" | "bidirectional" | "sidewalk"))
    {
        return Err(xml_error(
            node,
            "lane requires width records; border-only lanes are unsupported",
        ));
    }
    if widths.first().is_some_and(|width| width.s0 != 0.0) {
        return Err(xml_error(node, "first lane width must start at offset 0"));
    }
    let link = optional_child(node, "link")?;
    let lane_link = |tag| -> Result<_, CoreError> {
        match link {
            Some(link) => optional_child(link, tag)?
                .map(|part| scalar(part, "id"))
                .transpose(),
            None => Ok(None),
        }
    };
    // LaneSpec stores one limit, so keep the rule in effect earliest in the section.
    let mut speeds = Vec::new();
    for speed in children(node, "speed") {
        let offset = optional_number(speed, "sOffset")?;
        let factor = match speed.attribute("unit").unwrap_or("m/s") {
            "m/s" => 1.0,
            "km/h" => 1.0 / 3.6,
            "mph" => 0.44704,
            _ => return Err(xml_error(speed, "unsupported speed unit")),
        };
        let max = number(speed, "max")? * factor;
        if offset < 0.0 || max < 0.0 {
            return Err(xml_error(
                speed,
                "lane speed requires a nonnegative offset and maximum",
            ));
        }
        speeds.push((offset, max));
    }
    let speed_limit = speeds
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, max)| max);
    Ok(LaneSpec {
        id,
        lane_type,
        widths,
        road_marks: markings::parse_marks(node)?,
        predecessor_id: lane_link("predecessor")?,
        successor_id: lane_link("successor")?,
        speed_limit,
    })
}

fn parse_section(node: Node<'_, '_>) -> Result<LaneSection, CoreError> {
    let side = |name, left| -> Result<Vec<LaneSpec>, CoreError> {
        let mut lanes = if let Some(group) = optional_child(node, name)? {
            children(group, "lane")
                .map(parse_lane)
                .collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        if lanes
            .iter()
            .any(|lane| if left { lane.id <= 0 } else { lane.id >= 0 })
        {
            return Err(xml_error(node, format!("invalid lane ID on {name} side")));
        }
        lanes.sort_by_key(|lane| lane.id.unsigned_abs());
        if lanes.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err(xml_error(node, format!("duplicate lane ID on {name} side")));
        }
        Ok(lanes)
    };
    let center = if let Some(center) = optional_child(node, "center")? {
        let lane = required_child(center, "lane")?;
        let spec = parse_lane(lane)?;
        if spec.id != 0 {
            return Err(xml_error(lane, "center lane ID must be 0"));
        }
        Some(spec)
    } else {
        None
    };
    Ok(LaneSection {
        s: number(node, "s")?,
        center,
        left: side("left", true)?,
        right: side("right", false)?,
    })
}

fn signal_validity(node: Node<'_, '_>) -> Result<Vec<(i32, i32)>, CoreError> {
    children(node, "validity")
        .map(|range| {
            let from = scalar(range, "fromLane")?;
            let to = scalar(range, "toLane")?;
            if from > to {
                return Err(xml_error(range, "fromLane must not exceed toLane"));
            }
            Ok((from, to))
        })
        .collect::<Result<_, _>>()
}

fn signal_orientation(node: Node<'_, '_>) -> Result<String, CoreError> {
    let orientation = attr(node, "orientation")?;
    if !matches!(orientation, "+" | "-" | "none") {
        return Err(xml_error(node, "invalid signal orientation"));
    }
    Ok(orientation.to_owned())
}

fn parse_signal(node: Node<'_, '_>) -> Result<SignalSpec, CoreError> {
    let dynamic = match attr(node, "dynamic")? {
        "yes" => true,
        "no" => false,
        _ => return Err(xml_error(node, "signal dynamic must be yes or no")),
    };
    Ok(SignalSpec {
        stop_line: !dynamic
            && node.attribute("type") == Some("roadMark")
            && node.attribute("name") == Some("StopLine"),
        id: identifier(node, "id")?,
        name: node.attribute("name").unwrap_or_default().to_owned(),
        s: number(node, "s")?,
        t: number(node, "t")?,
        z_offset: number(node, "zOffset")?,
        h_offset: optional_number(node, "hOffset")?,
        orientation: signal_orientation(node)?,
        dynamic,
        signal_type: identifier(node, "type")?,
        country: node.attribute("country").unwrap_or_default().to_owned(),
        subtype: node.attribute("subtype").unwrap_or_default().to_owned(),
        value: node
            .attribute("value")
            .map(|_| number(node, "value"))
            .transpose()?,
        unit: node.attribute("unit").map(str::to_owned),
        validity: signal_validity(node)?,
    })
}

fn parse_object(node: Node<'_, '_>) -> Result<RoadObjectSpec, CoreError> {
    // Resolve exporter labels once. Native drafts set the enum directly.
    let pavement = match node.attribute("name").unwrap_or_default() {
        "StopLine" => Some(PavementKind::StopLine),
        "Stencil_STOP" => Some(PavementKind::StopText),
        "Stencil_ArrowType4L" => Some(PavementKind::ArrowLeft),
        "Stencil_ArrowType4R" => Some(PavementKind::ArrowRight),
        other if other.starts_with("Stencil_") => Some(PavementKind::OtherStencil),
        _ => None,
    };
    Ok(RoadObjectSpec {
        pavement,
        id: identifier(node, "id")?,
        name: node.attribute("name").unwrap_or_default().to_owned(),
        object_type: node.attribute("type").unwrap_or("none").to_owned(),
        s: number(node, "s")?,
        t: number(node, "t")?,
        z_offset: number(node, "zOffset")?,
        hdg: optional_number(node, "hdg")?,
        length: optional_number(node, "length")?,
        width: optional_number(node, "width")?,
        height: optional_number(node, "height")?,
    })
}

fn parse_road(node: Node<'_, '_>) -> Result<RoadSpec, CoreError> {
    let id = identifier(node, "id")?;
    let length = number(node, "length")?;
    if length <= 0.0 {
        return Err(xml_error(node, "road length must be positive"));
    }
    let junction_id = match attr(node, "junction")? {
        "-1" | "" => None,
        id => Some(id.to_owned()),
    };
    let right_hand_traffic = match node.attribute("rule") {
        Some("LHT") => false,
        Some("RHT") | None => true,
        _ => return Err(xml_error(node, "rule must be RHT or LHT")),
    };
    let mut predecessor = None;
    let mut successor = None;
    if let Some(link) = optional_child(node, "link")? {
        predecessor = optional_child(link, "predecessor")?
            .map(parse_road_link)
            .transpose()?;
        successor = optional_child(link, "successor")?
            .map(parse_road_link)
            .transpose()?;
    }
    let plan = required_child(node, "planView")?;
    let mut geometries = children(plan, "geometry")
        .map(parse_geometry)
        .collect::<Result<Vec<_>, _>>()?;
    geometries.sort_by(|a, b| a.s.total_cmp(&b.s));
    let mut end = 0.0;
    for (index, geometry) in geometries.iter().enumerate() {
        if (geometry.s - end).abs() > STATION_TOLERANCE
            || (index > 0 && geometry.s <= geometries[index - 1].s)
        {
            return Err(xml_error(
                plan,
                "geometry stations must be unique and cover the road in order",
            ));
        }
        end = geometry.s + geometry.length;
    }
    if geometries.is_empty() || (end - length).abs() > STATION_TOLERANCE {
        return Err(xml_error(
            plan,
            "planView does not cover the declared road length",
        ));
    }
    let elevations = match optional_child(node, "elevationProfile")? {
        Some(profile) => parse_polys(profile, "elevation", "s")?,
        None => Vec::new(),
    };
    let lanes = required_child(node, "lanes")?;
    let lane_offsets = parse_polys(lanes, "laneOffset", "s")?;
    let mut lane_sections = children(lanes, "laneSection")
        .map(parse_section)
        .collect::<Result<Vec<_>, _>>()?;
    lane_sections.sort_by(|a, b| a.s.total_cmp(&b.s));
    if !lane_sections
        .first()
        .is_some_and(|section| section.s == 0.0)
        || lane_sections
            .last()
            .is_some_and(|section| section.s >= length)
        || lane_sections.windows(2).any(|pair| pair[0].s >= pair[1].s)
    {
        return Err(xml_error(
            lanes,
            "lane sections must start at 0 and increase within the road",
        ));
    }
    let signals = optional_child(node, "signals")?
        .into_iter()
        .flat_map(|group| children(group, "signal"))
        .map(parse_signal)
        .collect::<Result<_, _>>()?;
    let signal_references = optional_child(node, "signals")?
        .into_iter()
        .flat_map(|group| children(group, "signalReference"))
        .map(|reference| {
            Ok(SignalReferenceSpec {
                id: identifier(reference, "id")?,
                s: number(reference, "s")?,
                t: number(reference, "t")?,
                orientation: signal_orientation(reference)?,
                validity: signal_validity(reference)?,
            })
        })
        .collect::<Result<_, CoreError>>()?;
    let objects = optional_child(node, "objects")?
        .into_iter()
        .flat_map(|group| children(group, "object"))
        .map(parse_object)
        .collect::<Result<_, _>>()?;
    Ok(RoadSpec {
        id,
        name: node.attribute("name").unwrap_or_default().to_owned(),
        length,
        junction_id,
        right_hand_traffic,
        predecessor,
        successor,
        geometries,
        elevations,
        lane_offsets,
        lane_sections,
        signals,
        signal_references,
        objects,
    })
}

fn parse_junction(node: Node<'_, '_>) -> Result<JunctionSpec, CoreError> {
    let connections = children(node, "connection")
        .map(|part| {
            Ok(JunctionConnection {
                id: identifier(part, "id")?,
                incoming_road: identifier(part, "incomingRoad")?,
                connecting_road: identifier(part, "connectingRoad")?,
                contact_point: contact_point(part, attr(part, "contactPoint")?)?,
                lane_links: children(part, "laneLink")
                    .map(|link| {
                        Ok(JunctionLaneLink {
                            from: scalar(link, "from")?,
                            to: scalar(link, "to")?,
                        })
                    })
                    .collect::<Result<_, CoreError>>()?,
            })
        })
        .collect::<Result<_, CoreError>>()?;
    Ok(JunctionSpec {
        id: identifier(node, "id")?,
        name: node.attribute("name").unwrap_or_default().to_owned(),
        connections,
    })
}

/// Read and parse an OpenDRIVE `.xodr` file from disk.
pub fn parse_xodr_file(path: &Path) -> Result<OpenDriveMap, CoreError> {
    let xml = std::fs::read_to_string(path).map_err(|err| CoreError::MapValidation {
        reason: format!("failed to read `{}`: {err}", path.display()),
    })?;
    let mut map = parse_xodr(&xml)?;
    if map.name.trim().is_empty()
        && let Some(name) = path.file_stem().and_then(|s| s.to_str())
    {
        map.name = name.to_owned();
    }
    Ok(map)
}

impl RoadSpec {
    /// Evaluate the 3D road reference line `(position, heading, pitch)` at arc-length `s`.
    ///
    /// Supports `Line`, `Arc`, `Spiral` (16-point Gauss-Legendre numerical integration), and `ParamPoly3`.
    pub fn eval_reference_line(&self, s: f64) -> Result<CurveSample3D, CoreError> {
        let s = checked_station(s, 0.0, self.length)?;
        let active = self.geometries.partition_point(|geometry| geometry.s <= s);
        let geometry = self
            .geometries
            .get(active.saturating_sub(1))
            .ok_or_else(|| map_error(format!("road {} has no plan geometry", self.id)))?;
        if !geometry.length.is_finite() || geometry.length <= 0.0 {
            return Err(map_error(format!(
                "road {} has invalid plan geometry length",
                self.id
            )));
        }
        let ds = (s - geometry.s).clamp(0.0, geometry.length);
        let hdg = geometry.hdg;
        let along = |distance: f64, angle: f64| {
            let (sin, cos) = angle.sin_cos();
            (distance * cos, distance * sin)
        };
        let (dx, dy, heading) = match geometry.kind {
            PlanGeometryKind::Line => {
                let (x, y) = along(ds, hdg);
                (x, y, hdg)
            }
            PlanGeometryKind::Arc { curvature } if curvature.abs() < 1e-12 => {
                let (x, y) = along(ds, hdg);
                (x, y, hdg)
            }
            PlanGeometryKind::Arc { curvature } => {
                let turn = curvature * ds;
                let (x, y) = along(2.0 * (0.5 * turn).sin() / curvature, hdg + 0.5 * turn);
                (x, y, hdg + turn)
            }
            PlanGeometryKind::Spiral {
                curv_start,
                curv_end,
            } => {
                let gradient = (curv_end - curv_start) / geometry.length;
                let theta = |u: f64| hdg + u * (curv_start + 0.5 * gradient * u);
                let half = ds * 0.5;
                let (mut x, mut y) = (0.0, 0.0);
                for (node, weight) in GAUSS_LEGENDRE_16 {
                    let (sin_a, cos_a) = theta(half * (1.0 - node)).sin_cos();
                    let (sin_b, cos_b) = theta(half * (1.0 + node)).sin_cos();
                    x += weight * (cos_a + cos_b);
                    y += weight * (sin_a + sin_b);
                }
                (half * x, half * y, theta(ds))
            }
            PlanGeometryKind::ParamPoly3 {
                a_u,
                b_u,
                c_u,
                d_u,
                a_v,
                b_v,
                c_v,
                d_v,
                arc_length_range,
            } => {
                let p = if arc_length_range {
                    ds
                } else {
                    ds / geometry.length
                };
                let u = CubicPoly {
                    s0: 0.0,
                    a: a_u,
                    b: b_u,
                    c: c_u,
                    d: d_u,
                };
                let v = CubicPoly {
                    s0: 0.0,
                    a: a_v,
                    b: b_v,
                    c: c_v,
                    d: d_v,
                };
                let (sin, cos) = hdg.sin_cos();
                let (u_pos, v_pos) = (u.eval(p), v.eval(p));
                let (mut du, mut dv) = (u.deriv(p), v.deriv(p));
                if du == 0.0 && dv == 0.0 && (ds == 0.0 || ds == geometry.length) {
                    // At a stationary endpoint, take the tangent from the interior.
                    let side = if ds == 0.0 { 1.0 } else { -1.0 };
                    du = side * (u.c + 3.0 * u.d * p);
                    dv = side * (v.c + 3.0 * v.d * p);
                    if du == 0.0 && dv == 0.0 {
                        (du, dv) = (u.d, v.d);
                    }
                }
                if !du.is_finite() || !dv.is_finite() || (du == 0.0 && dv == 0.0) {
                    return Err(map_error(format!(
                        "road {} has an invalid paramPoly3 tangent at s={s}",
                        self.id
                    )));
                }
                (
                    u_pos * cos - v_pos * sin,
                    u_pos * sin + v_pos * cos,
                    hdg + dv.atan2(du),
                )
            }
        };
        let (z, slope) = active_poly(&self.elevations, s)
            .map_or((0.0, 0.0), |poly| (poly.eval(s), poly.deriv(s)));
        let position = Vec3::new(geometry.x + dx, geometry.y + dy, z);
        if ![position.x, position.y, position.z, heading, slope]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err(map_error(format!(
                "road {} produces non-finite geometry at s={s}",
                self.id
            )));
        }
        Ok(CurveSample3D {
            position,
            heading: normalize_angle(heading),
            pitch: -slope.atan(),
            width: 0.0,
        })
    }

    /// Evaluate the 3D centerline of `lane_id` at `s` in `section_index`, returning
    /// `(position, travel_heading, travel_pitch, lane_width)`.
    ///
    /// Under RHT: right lanes (`lane_id < 0`) travel along `+s`; left lanes (`lane_id > 0`)
    /// travel along `-s` (so `travel_heading = normalize_angle(hdg + pi)` and `travel_pitch = -pitch`).
    pub fn eval_lane_center(
        &self,
        section_index: usize,
        lane_id: i32,
        s: f64,
    ) -> Result<CurveSample3D, CoreError> {
        let section = self.lane_sections.get(section_index).ok_or_else(|| {
            parameter_error(
                "section_index",
                format!("no section {section_index} on road {}", self.id),
            )
        })?;
        let section_end = self
            .lane_sections
            .get(section_index + 1)
            .map_or(self.length, |next| next.s);
        let s = checked_station(s, section.s, section_end)?;
        let mut sample = self.eval_reference_line(s)?;
        let lanes = if lane_id > 0 {
            &section.left
        } else {
            &section.right
        };
        let sign = if lane_id > 0 { 1.0 } else { -1.0 };
        let mut offset = active_poly(&self.lane_offsets, s).map_or(0.0, |poly| poly.eval(s));
        let local_s = s - section.s;
        for lane in lanes {
            let width = lane.width_at(&self.id, local_s)?;
            if lane.id == lane_id {
                offset += sign * 0.5 * width;
                let (sin, cos) = sample.heading.sin_cos();
                sample.position.x -= sin * offset;
                sample.position.y += cos * offset;
                if !sample.position.x.is_finite() || !sample.position.y.is_finite() {
                    return Err(map_error(format!(
                        "road {} lane {lane_id} produces a non-finite centerline at s={s}",
                        self.id
                    )));
                }
                if !travels_forward(self, lane_id) {
                    sample.heading = normalize_angle(sample.heading + PI);
                    sample.pitch = -sample.pitch;
                }
                sample.width = width;
                return Ok(sample);
            }
            offset += sign * width;
        }
        Err(parameter_error(
            "lane_id",
            format!(
                "no lane {lane_id} in road {} section {section_index}",
                self.id
            ),
        ))
    }
}

pub(crate) fn travels_forward(road: &RoadSpec, lane_id: i32) -> bool {
    (lane_id < 0) == road.right_hand_traffic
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

// Positive abscissae and weights. The other eight nodes are their reflections.
const GAUSS_LEGENDRE_16: [(f64, f64); 8] = [
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_5),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (0.458_016_777_657_227_4, 0.169_156_519_395_002_54),
    (0.617_876_244_402_643_8, 0.149_595_988_816_576_73),
    (0.755_404_408_355_003, 0.124_628_971_255_533_87),
    (0.865_631_202_387_831_8, 0.095_158_511_682_492_79),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_89),
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_095),
];
