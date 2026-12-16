//! Pure-Rust ASAM OpenDRIVE (`.xodr`, 1.4–1.9) importer.
//!
//! Coordinate convention: OpenDRIVE native right-handed Z-up (`+X` east, `+Y` north, `+Z` up),
//! matching `movara-core` with zero axis swapping.

use std::path::Path;

use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;

mod borders;
mod connections;
mod context;
mod landings;
mod layers;
mod markings;
mod plan;
mod properties;
use crate::road_layout::*;

/// File metadata is separate from the editable road layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenDriveMap {
    pub rev_major: u16,
    pub rev_minor: u16,
    pub layout: RoadLayout,
    /// Selected elements retained only in the original document.
    pub source_only: std::collections::BTreeMap<String, usize>,
    /// Source inconsistencies reconciled using independent evidence in the map.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl crate::RoadNetwork {
    pub fn from_opendrive(map: &OpenDriveMap, sample_step_m: f64) -> Result<Self, CoreError> {
        Self::from_layout(&map.layout, sample_step_m)
    }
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
    if rev_major != 1 || !(4..=9).contains(&rev_minor) {
        return Err(xml_error(
            header,
            format!("unsupported OpenDRIVE revision {rev_major}.{rev_minor}"),
        ));
    }
    let mut warnings = Vec::new();
    let mut corrections = Vec::new();
    let mut roads = children(root, "road")
        .map(|node| parse_road(node, &mut corrections))
        .collect::<Result<Vec<_>, _>>()?;
    let mut junctions = children(root, "junction")
        .map(parse_junction)
        .collect::<Result<Vec<_>, _>>()?;
    check_ids("road", roads.iter().map(|road| road.id.as_str()))?;
    check_ids(
        "junction",
        junctions.iter().map(|junction| junction.id.as_str()),
    )?;
    for correction in corrections {
        warnings.push(correction.verify(&roads, &junctions)?);
    }
    let mut source_only = std::collections::BTreeMap::new();
    let dangling = connections::reconcile(&mut roads, &mut junctions, &mut warnings)?;
    landings::reconcile(&roads, &mut junctions, &mut warnings)?;
    context::reconcile_stop_lines(&mut roads, &mut warnings);
    if dangling != 0 {
        source_only.insert("laneLink".into(), dangling);
    }
    let mut skipped = 0;
    for road in &mut roads {
        road.split_work_zone_contacts(&mut warnings)?;
        layers::contacts::reconcile(road, &mut warnings)?;
        skipped += layers::remove_empty_marks(&mut road.lane_sections, road.length);
        if let Some(temp) = &mut road.temporary_lanes {
            skipped += layers::remove_empty_marks(&mut temp.lane_sections, road.length);
        }
    }
    if skipped > 0 {
        source_only.insert("roadMark".into(), skipped);
    }
    for node in root.descendants().filter(Node::is_element) {
        let tag = node.tag_name().name();
        let unused_border = tag == "border"
            && !node.parent_element().is_some_and(|lane| {
                lane.has_tag_name("lane") && children(lane, "width").next().is_none()
            });
        let lane_property = matches!(tag, "access" | "height" | "material" | "rule")
            && node
                .parent_element()
                .is_some_and(|lane| lane.has_tag_name("lane"));
        if lane_property {
            continue;
        }
        if unused_border
            || matches!(
                tag,
                "userData"
                    | "shape"
                    | "access"
                    | "material"
                    | "height"
                    | "surface"
                    | "railroad"
                    | "junctionGroup"
                    | "station"
                    | "include"
                    | "repeat"
                    | "positionRoad"
                    | "positionInertial"
                    | "semantics"
                    | "board"
            )
        {
            *source_only.entry(tag.to_owned()).or_default() += 1;
        }
    }
    let context = context::map(root, header)?;
    for j in &junctions {
        for binding in &j.context.controllers {
            if !context.controllers.iter().any(|c| c.id == binding.id) {
                warnings.push(format!(
                    "Junction {} refers to controller {} without a controller definition",
                    j.id, binding.id
                ));
            }
        }
    }
    Ok(OpenDriveMap {
        warnings,
        source_only,
        rev_major,
        rev_minor,
        layout: RoadLayout {
            context,
            name: header.attribute("name").unwrap_or_default().to_owned(),
            roads,
            junctions,
        },
    })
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

fn geometry_primitive<'a, 'i>(node: Node<'a, 'i>) -> Result<Node<'a, 'i>, CoreError> {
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
    Ok(primitive)
}

fn geometry_kind(primitive: Node<'_, '_>) -> Result<PlanGeometryKind, CoreError> {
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
    Ok(kind)
}

fn parse_geometry(node: Node<'_, '_>, out: &mut Vec<PlanGeometry>) -> Result<(), CoreError> {
    let primitive = geometry_primitive(node)?;
    let s = number(node, "s")?;
    let length = number(node, "length")?;
    if s < 0.0 || length <= 0.0 || !(s + length).is_finite() {
        return Err(xml_error(
            node,
            "geometry requires a nonnegative start and positive finite length",
        ));
    }
    let x = number(node, "x")?;
    let y = number(node, "y")?;
    let hdg = number(node, "hdg")?;
    if primitive.has_tag_name("poly3") {
        return CubicPoly {
            s0: 0.,
            a: number(primitive, "a")?,
            b: number(primitive, "b")?,
            c: number(primitive, "c")?,
            d: number(primitive, "d")?,
        }
        .convert_poly3([x, y, hdg], s, length, out)
        .map_err(|err| xml_error(primitive, err));
    }
    let kind = geometry_kind(primitive)?;
    out.push(PlanGeometry {
        s,
        x,
        y,
        hdg,
        length,
        kind,
    });
    Ok(())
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
    // Some ASAM examples repeat the identical offset at a section seam.
    // Distinct records at one station remain an error.
    if tag == "laneOffset" {
        polys.dedup();
    }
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

fn speed_mps(node: Node<'_, '_>) -> Result<f64, CoreError> {
    let factor = match node.attribute("unit").unwrap_or("m/s") {
        "m/s" => 1.0,
        "km/h" => 1.0 / 3.6,
        "mph" => 0.44704,
        _ => return Err(xml_error(node, "unsupported speed unit")),
    };
    let v = number(node, "max")?;
    if v < 0.0 {
        return Err(xml_error(node, "negative speed limit"));
    }
    Ok(v * factor)
}

fn parse_lane(node: Node<'_, '_>) -> Result<LaneSpec, CoreError> {
    let id = scalar(node, "id")?;
    let lane_type = if id == 0 && !node.has_attribute("type") {
        "none".to_owned()
    } else {
        identifier(node, "type")?
    };
    let widths = parse_polys(node, "width", "sOffset")?;
    if id != 0
        && widths.is_empty()
        && children(node, "border").next().is_none()
        && (LaneSpec::is_motor_lane_type(&lane_type) || lane_type == "sidewalk")
    {
        return Err(xml_error(node, "lane requires width or border records"));
    }
    if widths.first().is_some_and(|width| width.s0 != 0.0) {
        return Err(xml_error(node, "first lane width must start at offset 0"));
    }
    let link = optional_child(node, "link")?;
    let mut speeds = Vec::new();
    for speed in children(node, "speed") {
        let s_offset = optional_number(speed, "sOffset")?;
        if s_offset < 0.
            || speeds
                .last()
                .is_some_and(|p: &LaneSpeed| p.s_offset >= s_offset)
        {
            return Err(xml_error(
                speed,
                "lane speed offsets must be nonnegative and increasing",
            ));
        }
        speeds.push(LaneSpeed {
            s_offset,
            mps: speed_mps(speed)?,
        });
    }
    Ok(LaneSpec {
        properties: properties::parse(node)?,
        tapers: vec![],
        width_controls: vec![],
        seam_width: None,
        id,
        lane_type,
        direction: match node.attribute("direction") {
            None => None,
            Some("standard") => Some(LaneDirection::Standard),
            Some("reversed") => Some(LaneDirection::Reversed),
            Some("both") => Some(LaneDirection::Both),
            Some(other) => {
                return Err(xml_error(node, format!("unknown lane direction {other:?}")));
            }
        },
        widths,
        road_marks: markings::parse_marks(node)?,
        predecessors: layers::links(link, "predecessor")?,
        road_works: layers::flag(node, "roadWorks")?,
        successors: layers::links(link, "successor")?,
        speeds,
    })
}

fn parse_section(node: Node<'_, '_>, offset: bool, length: f64) -> Result<LaneSection, CoreError> {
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
        if let Some(group) = optional_child(node, name)? {
            borders::normalize(group, &mut lanes, offset, length)?;
        }
        Ok(lanes)
    };
    let center = if let Some(center) = optional_child(node, "center")? {
        let lane = required_child(center, "lane")?;
        if children(lane, "border").next().is_some() {
            return Err(xml_error(lane, "center lane cannot have a border"));
        }
        let spec = parse_lane(lane)?;
        if spec.id != 0 {
            return Err(xml_error(lane, "center lane ID must be 0"));
        }
        Some(spec)
    } else {
        None
    };
    Ok(LaneSection {
        length: node
            .attribute("length")
            .map(|_| number(node, "length"))
            .transpose()?,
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
        details: context::signal(node)?,
        dependencies: context::targets(node, "dependency", "id")?,
        temporary: layers::flag(node, "temporary")?,
        invalidated: layers::flag(node, "invalidated")?,
        approach: None,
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
    let mut outlines = Vec::new();
    for outline in children(node, "outline")
        .chain(children(node, "outlines").flat_map(|group| children(group, "outline")))
    {
        let mut points = Vec::new();
        for point in outline.children().filter(Node::is_element) {
            let p = match point.tag_name().name() {
                "curveLocal" => {
                    let kind = geometry_kind(geometry_primitive(point)?)?;
                    let length = number(point, "length")?;
                    if length <= 0. || matches!(kind, PlanGeometryKind::Spiral { .. }) {
                        return Err(xml_error(point, "invalid local outline curve"));
                    }
                    OutlinePoint::CurveLocal {
                        u: number(point, "u")?,
                        v: number(point, "v")?,
                        z: number(point, "z")?,
                        height: number(point, "height")?,
                        hdg: number(point, "hdg")?,
                        length,
                        kind,
                    }
                }
                "cornerLocal" => OutlinePoint::Local {
                    u: number(point, "u")?,
                    v: number(point, "v")?,
                    z: number(point, "z")?,
                    height: optional_number(point, "height")?,
                },
                "cornerRoad" => OutlinePoint::Road {
                    s: number(point, "s")?,
                    t: number(point, "t")?,
                    dz: number(point, "dz")?,
                    height: optional_number(point, "height")?,
                },
                _ => continue,
            };
            points.push(p);
        }
        outlines.push(points);
    }
    let radius = node
        .attribute("radius")
        .map(|_| number(node, "radius"))
        .transpose()?;
    if radius
        .is_some_and(|r| r <= 0. || node.has_attribute("length") || node.has_attribute("width"))
    {
        return Err(xml_error(
            node,
            "object radius must be positive and separate from length and width",
        ));
    }
    Ok(RoadObjectSpec {
        temporary: layers::flag(node, "temporary")?,
        invalidated: layers::flag(node, "invalidated")?,
        radius,
        crossing_owner: None,
        outlines,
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

fn parse_road(
    node: Node<'_, '_>,
    corrections: &mut Vec<plan::LengthCorrection>,
) -> Result<RoadSpec, CoreError> {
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
    let mut types = Vec::new();
    for item in children(node, "type") {
        let s = number(item, "s")?;
        if s < 0. || s >= length || types.last().is_some_and(|prev: &RoadType| prev.s >= s) {
            return Err(xml_error(
                item,
                "road type stations must increase within the road",
            ));
        }
        let speed = match optional_child(item, "speed")? {
            None => None,
            Some(speed) => match attr(speed, "max")? {
                "undefined" => Some(RoadSpeed::Undefined),
                "no limit" => Some(RoadSpeed::Unlimited),
                _ => Some(RoadSpeed::LimitMps(speed_mps(speed)?)),
            },
        };
        types.push(RoadType {
            s,
            kind: identifier(item, "type")?,
            speed,
        });
    }
    let plan = required_child(node, "planView")?;
    let mut geometries = Vec::new();
    for item in children(plan, "geometry") {
        parse_geometry(item, &mut geometries)?;
    }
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
    let length = if !geometries.is_empty() && (end - length).abs() <= STATION_TOLERANCE {
        length
    } else if end > length
        && successor
            .as_ref()
            .is_some_and(|link| link.element_type == LinkElementType::Junction)
    {
        // Provisional. Require independent station and connector evidence after all roads are parsed.
        corrections.push(plan::LengthCorrection {
            id: id.clone(),
            declared: length,
        });
        end
    } else {
        return Err(xml_error(
            plan,
            "planView does not cover the declared road length",
        ));
    };
    let elevations = match optional_child(node, "elevationProfile")? {
        Some(profile) => parse_polys(profile, "elevation", "s")?,
        None => Vec::new(),
    };
    let (permanent, temporary_lanes) = layers::parse(node, length)?;
    let LaneLayer {
        lane_offsets,
        lane_sections,
    } = permanent;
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
        auto_junctions: false,
        roundabout: false,
        junction_crosswalk_width: None,
        control_points: vec![],
        corner_radii: vec![],
        tangents: vec![],
        reference_controls: vec![],
        id,
        name: node.attribute("name").unwrap_or_default().to_owned(),
        length,
        junction_id,
        right_hand_traffic,
        types,
        predecessor,
        successor,
        geometries,
        elevations,
        bank_angles: match optional_child(node, "lateralProfile")? {
            Some(profile) => parse_polys(profile, "superelevation", "s")?,
            None => Vec::new(),
        },
        lane_offsets,
        lane_sections,
        temporary_lanes,
        signals,
        signal_references,
        objects,
    })
}

fn parse_junction(node: Node<'_, '_>) -> Result<JunctionSpec, CoreError> {
    let direct = match node.attribute("type") {
        None | Some("default" | "virtual") => false,
        Some("direct") => true,
        _ => return Err(xml_error(node, "unsupported junction type")),
    };
    let connections = children(node, "connection")
        .map(|part| {
            Ok(JunctionConnection {
                visits: [0; 2],
                id: identifier(part, "id")?,
                incoming_road: identifier(part, "incomingRoad")?,
                connecting_road: identifier(
                    part,
                    if direct {
                        "linkedRoad"
                    } else {
                        "connectingRoad"
                    },
                )?,
                contact_point: contact_point(part, attr(part, "contactPoint")?)?,
                lane_links: children(part, "laneLink")
                    .map(|link| {
                        let overlap_zone = link
                            .attribute("overlapZone")
                            .map(|_| number(link, "overlapZone"))
                            .transpose()?;
                        if overlap_zone.is_some_and(|x| !direct || x < 0.) {
                            return Err(xml_error(
                                link,
                                "expected a nonnegative direct junction overlap",
                            ));
                        }
                        Ok(JunctionLaneLink {
                            overlap_zone,
                            from: scalar(link, "from")?,
                            to: scalar(link, "to")?,
                        })
                    })
                    .collect::<Result<_, CoreError>>()?,
            })
        })
        .collect::<Result<_, CoreError>>()?;
    Ok(JunctionSpec {
        context: context::junction(node)?,
        direct,
        blocked_entries: Default::default(),
        signal_heading: 0.,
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
    if map.layout.name.trim().is_empty()
        && let Some(name) = path.file_stem().and_then(|s| s.to_str())
    {
        map.layout.name = name.to_owned();
    }
    Ok(map)
}
