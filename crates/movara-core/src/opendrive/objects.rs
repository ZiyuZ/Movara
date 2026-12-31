use super::*;

fn text(n: Node<'_, '_>, key: &str) -> Option<String> {
    n.attribute(key).map(str::to_owned)
}
fn value(n: Node<'_, '_>, key: &str) -> Result<Option<f64>, CoreError> {
    n.attribute(key).map(|_| number(n, key)).transpose()
}
fn flag(n: Node<'_, '_>, key: &str) -> Result<Option<bool>, CoreError> {
    n.attribute(key).map(|_| layers::flag(n, key)).transpose()
}
fn id(n: Node<'_, '_>) -> Result<Option<u64>, CoreError> {
    n.attribute("id").map(|_| scalar(n, "id")).transpose()
}

fn repeat(n: Node<'_, '_>) -> Result<ObjectRepeat, CoreError> {
    Ok(ObjectRepeat {
        s: number(n, "s")?,
        length: number(n, "length")?,
        distance: number(n, "distance")?,
        t: [number(n, "tStart")?, number(n, "tEnd")?],
        height: [number(n, "heightStart")?, number(n, "heightEnd")?],
        z_offset: [number(n, "zOffsetStart")?, number(n, "zOffsetEnd")?],
        width: [value(n, "widthStart")?, value(n, "widthEnd")?],
        object_length: [value(n, "lengthStart")?, value(n, "lengthEnd")?],
        radius: [value(n, "radiusStart")?, value(n, "radiusEnd")?],
        detached: flag(n, "detachFromReferenceLine")?,
        lateral_coefficients: [value(n, "bT")?, value(n, "cT")?, value(n, "dT")?],
    })
}

fn corners(n: Node<'_, '_>) -> Result<Vec<u64>, CoreError> {
    children(n, "cornerReference")
        .map(|r| scalar(r, "id"))
        .collect()
}
fn markings(n: Node<'_, '_>) -> Result<Vec<ObjectMarking>, CoreError> {
    optional_child(n, "markings")?
        .into_iter()
        .flat_map(|m| children(m, "marking"))
        .map(|m| {
            Ok(ObjectMarking {
                side: text(m, "side"),
                weight: text(m, "weight"),
                width: value(m, "width")?,
                color: identifier(m, "color")?,
                z_offset: value(m, "zOffset")?,
                space_length: number(m, "spaceLength")?,
                line_length: number(m, "lineLength")?,
                start_offset: number(m, "startOffset")?,
                stop_offset: number(m, "stopOffset")?,
                corners: corners(m)?,
            })
        })
        .collect()
}
fn polyline(n: Node<'_, '_>) -> Result<ObjectPolyline, CoreError> {
    let mut vertices = vec![];
    for v in n.children().filter(Node::is_element) {
        let position = match v.tag_name().name() {
            "vertexRoad" => VertexPosition::Road {
                s: value(v, "s")?,
                t: value(v, "t")?,
                dz: value(v, "dz")?,
            },
            "vertexLocal" => VertexPosition::Local {
                u: value(v, "u")?,
                v: value(v, "v")?,
                z: value(v, "z")?,
            },
            _ => continue,
        };
        vertices.push(ObjectVertex {
            id: id(v)?,
            position,
            intersection: flag(v, "intersectionPoint")?,
            radius: value(v, "radius")?,
        });
    }
    Ok(ObjectPolyline {
        id: id(n)?,
        vertices,
    })
}

fn details(n: Node<'_, '_>) -> Result<ObjectDetails, CoreError> {
    let dynamic = match n.attribute("dynamic") {
        None => None,
        Some("yes") => Some(true),
        Some("no") => Some(false),
        _ => return Err(xml_error(n, "object dynamic must be yes or no")),
    };
    let orientation = n
        .attribute("orientation")
        .map(|_| signal_orientation(n))
        .transpose()?;
    let mut materials = vec![];
    for m in children(n, "material") {
        materials.push(ObjectMaterial {
            surface: text(m, "surface"),
            road_mark_color: text(m, "roadMarkColor"),
            friction: value(m, "friction")?,
            roughness: value(m, "roughness")?,
        });
    }
    let parking = if let Some(p) = optional_child(n, "parkingSpace")? {
        Some(ParkingSpace {
            access: identifier(p, "access")?,
            restrictions: text(p, "restrictions"),
        })
    } else {
        None
    };
    let mut borders = vec![];
    if let Some(group) = optional_child(n, "borders")? {
        for b in children(group, "border") {
            borders.push(ObjectBorder {
                width: number(b, "width")?,
                kind: identifier(b, "type")?,
                outline_id: scalar(b, "outlineId")?,
                complete: flag(b, "useCompleteOutline")?,
                corners: corners(b)?,
            });
        }
    }
    let mut surface = None;
    if let Some(group) = optional_child(n, "surface")?
        && let Some(m) = optional_child(group, "CRG")?
    {
        surface = Some(ObjectSurface {
            file: text(m, "file"),
            hide_road_surface: flag(m, "hideRoadSurfaceCRG")?,
            z_scale: value(m, "zScale")?,
        });
    }
    let skeleton = optional_child(n, "skeleton")?
        .into_iter()
        .flat_map(|g| children(g, "polyline"))
        .map(polyline)
        .collect::<Result<_, _>>()?;
    Ok(ObjectDetails {
        user_data: context::attributes(n),
        subtype: text(n, "subtype"),
        orientation,
        dynamic,
        valid_length: value(n, "validLength")?,
        pitch: value(n, "pitch")?,
        roll: value(n, "roll")?,
        perpendicular: flag(n, "perpToRoad")?,
        repeats: children(n, "repeat")
            .map(repeat)
            .collect::<Result<_, _>>()?,
        materials,
        validity: signal_validity(n)?,
        parking,
        markings: markings(n)?,
        borders,
        surface,
        skeleton,
    })
}
// A crossing on an approach belongs to a particular junction, even when
// another junction is closer in plan view. Keep the relation typed so that
// exchanging objects twice does not accumulate opaque userData records.
fn crossing_owner(node: Node<'_, '_>) -> Result<Option<CrossingOwner>, CoreError> {
    let mut records =
        children(node, "userData").filter(|n| n.attribute("code") == Some("movara.crossing"));
    let Some(record) = records.next() else {
        return Ok(None);
    };
    if node.attribute("type") != Some("crosswalk") || records.next().is_some() {
        return Err(xml_error(
            record,
            "Expected one movara.crossing per crosswalk",
        ));
    }
    let mut parts = record.children().filter(Node::is_element);
    let Some(part) = parts.next() else {
        return Err(xml_error(record, "Missing crossing owner"));
    };
    if parts.next().is_some() {
        return Err(xml_error(record, "Conflicting crossing owners"));
    }
    Ok(Some(match part.tag_name().name() {
        "midblock" => CrossingOwner::Midblock,
        "refuge" => CrossingOwner::Refuge,
        "approach" => {
            let side = scalar(part, "side")?;
            if !matches!(side, -1 | 1) {
                return Err(xml_error(part, "Crossing side must be -1 or 1"));
            }
            CrossingOwner::Approach(ApproachKey {
                junction: identifier(part, "junction")?,
                road: identifier(part, "sourceRoad")?,
                visit: scalar(part, "visit")?,
                side,
            })
        }
        _ => return Err(xml_error(part, "Unknown crossing owner")),
    }))
}

pub(super) fn parse(node: Node<'_, '_>) -> Result<RoadObjectSpec, CoreError> {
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
                        id: id(point)?,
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
                    id: id(point)?,
                    u: number(point, "u")?,
                    v: number(point, "v")?,
                    z: number(point, "z")?,
                    height: optional_number(point, "height")?,
                },
                "cornerRoad" => OutlinePoint::Road {
                    id: id(point)?,
                    s: number(point, "s")?,
                    t: number(point, "t")?,
                    dz: number(point, "dz")?,
                    height: optional_number(point, "height")?,
                },
                _ => continue,
            };
            points.push(p);
        }
        outlines.push(ObjectOutline {
            id: id(outline)?,
            fill_type: text(outline, "fillType"),
            outer: flag(outline, "outer")?,
            closed: flag(outline, "closed")?,
            lane_type: text(outline, "laneType"),
            points,
            markings: markings(outline)?,
        });
    }
    // Resolve exporter labels once. Native drafts set the enum directly.
    let pavement = match node.attribute("name").unwrap_or_default() {
        "Gore" if node.attribute("type") == Some("roadMark") && !outlines.is_empty() => {
            Some(PavementKind::Gore)
        }
        "StopLine" | crate::road_layout::LEFT_WAIT_LINE => Some(PavementKind::StopLine),
        "Stencil_STOP" => Some(PavementKind::StopText),
        "Stencil_ArrowUTurn" => Some(PavementKind::ArrowUturn),
        "Stencil_ArrowThroughUTurn" => Some(PavementKind::ArrowThroughUturn),
        "Stencil_ArrowLeftUTurn" => Some(PavementKind::ArrowLeftUturn),
        "Stencil_ArrowType4L" => Some(PavementKind::ArrowLeft),
        "Stencil_ArrowType4R" => Some(PavementKind::ArrowRight),
        other if other.starts_with("Stencil_") => Some(PavementKind::OtherStencil),
        _ => None,
    };
    let mut details = details(node)?;
    let crossing_owner = crossing_owner(node)?;
    if crossing_owner.is_some() {
        details.user_data.retain(|t| t.code != "movara.crossing");
    }
    let mut pavement = pavement;
    if let Some(i) = details
        .user_data
        .iter()
        .position(|a| a.code == "movara.pavement")
    {
        let tag = details.user_data.remove(i);
        let value = tag.value.as_deref().unwrap_or_default();
        let decoder = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(value);
        let kind: PavementKind = serde::Deserialize::deserialize(decoder)
            .map_err(|_| xml_error(node, "Invalid movara.pavement kind"))?;
        if details
            .user_data
            .iter()
            .any(|a| a.code == "movara.pavement")
            || node.attribute("type") != Some("roadMark")
        {
            return Err(xml_error(
                node,
                "Expected one movara.pavement entry per road marking",
            ));
        }
        pavement = Some(kind);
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
        crossing_owner,
        outlines,
        details,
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
