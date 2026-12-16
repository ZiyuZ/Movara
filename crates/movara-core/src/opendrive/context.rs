use super::*;

fn sequence(n: Node<'_, '_>) -> Result<Option<u64>, CoreError> {
    n.attribute("sequence")
        .map(|_| scalar(n, "sequence"))
        .transpose()
}

pub(super) fn targets(
    node: Node<'_, '_>,
    name: &'static str,
    key: &str,
) -> Result<Vec<SignalTarget>, CoreError> {
    children(node, name)
        .map(|n| {
            Ok(SignalTarget {
                signal_id: identifier(n, key)?,
                kind: n.attribute("type").map(str::to_owned),
            })
        })
        .collect()
}

pub(super) fn map(root: Node<'_, '_>, header: Node<'_, '_>) -> Result<MapContext, CoreError> {
    let geo_reference = optional_child(header, "geoReference")?.map(|n| {
        n.children()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect()
    });
    let offset = optional_child(header, "offset")?
        .map(|n| -> Result<_, CoreError> {
            Ok(MapOffset {
                x: number(n, "x")?,
                y: number(n, "y")?,
                z: number(n, "z")?,
                heading: number(n, "hdg")?,
            })
        })
        .transpose()?;
    let controllers = children(root, "controller")
        .map(|n| {
            let controls = targets(n, "control", "signalId")?;
            if controls.is_empty() {
                return Err(xml_error(n, "controller has no signals"));
            }
            Ok(SignalController {
                id: identifier(n, "id")?,
                name: n.attribute("name").map(str::to_owned),
                sequence: sequence(n)?,
                controls,
            })
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    check_ids("controller", controllers.iter().map(|v| v.id.as_str()))?;
    let junction_groups = children(root, "junctionGroup")
        .map(|g| {
            let kind = identifier(g, "type")?;
            if !matches!(
                kind.as_str(),
                "roundabout" | "unknown" | "complexJunction" | "highwayInterchange"
            ) {
                return Err(xml_error(g, "unknown junction group type"));
            }
            Ok(JunctionGroup {
                id: identifier(g, "id")?,
                kind,
                name: g.attribute("name").map(str::to_owned),
                members: children(g, "junctionReference")
                    .map(|m| identifier(m, "junction"))
                    .collect::<Result<_, _>>()?,
            })
        })
        .collect::<Result<_, CoreError>>()?;
    Ok(MapContext {
        user_data: attributes(header),
        stations: rail::stations(root)?,
        junction_groups,
        geo_reference,
        offset,
        controllers,
    })
}

pub(super) fn junction(node: Node<'_, '_>) -> Result<JunctionContext, CoreError> {
    let span = if node.attribute("type") == Some("virtual") {
        if children(node, "connection").next().is_some() {
            return Err(xml_error(
                node,
                "virtual vehicle junctions require interior road contacts",
            ));
        }
        Some(VirtualJunction {
            main_road: identifier(node, "mainRoad")?,
            start: number(node, "sStart")?,
            end: number(node, "sEnd")?,
            orientation: node
                .attribute("orientation")
                .map(|_| signal_orientation(node))
                .transpose()?,
        })
    } else {
        None
    };
    let paths = children(node, "crossPath")
        .map(|p| {
            let endpoint = |key: &str, name: &'static str| -> Result<_, CoreError> {
                let links = children(p, name)
                    .map(|l| {
                        Ok(CrossPathLink {
                            station: number(l, "s")?,
                            from: scalar(l, "from")?,
                            to: scalar(l, "to")?,
                        })
                    })
                    .collect::<Result<Vec<_>, CoreError>>()?;
                if links.is_empty() {
                    return Err(xml_error(p, format!("missing {name}")));
                }
                Ok(CrossPathEnd {
                    road: identifier(p, key)?,
                    links,
                })
            };
            Ok(CrossPath {
                id: identifier(p, "id")?,
                crossing_road: identifier(p, "crossingRoad")?,
                start: endpoint("roadAtStart", "startLaneLink")?,
                end: endpoint("roadAtEnd", "endLaneLink")?,
            })
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    check_ids("crossPath", paths.iter().map(|v| v.id.as_str()))?;
    let controllers = children(node, "controller")
        .map(|n| {
            Ok(ControllerBinding {
                id: identifier(n, "id")?,
                kind: n.attribute("type").map(str::to_owned),
                sequence: sequence(n)?,
            })
        })
        .collect::<Result<_, CoreError>>()?;
    let priorities = children(node, "priority")
        .map(|n| Ok([identifier(n, "high")?, identifier(n, "low")?]))
        .collect::<Result<_, CoreError>>()?;
    Ok(JunctionContext {
        surfaces: infrastructure::surfaces(node)?,
        user_data: attributes(node),
        span,
        paths,
        priorities,
        controllers,
    })
}

pub(super) fn signal(node: Node<'_, '_>) -> Result<SignalDetails, CoreError> {
    let optional = |key: &str| node.attribute(key).map(|_| number(node, key)).transpose();
    let dimension = |key: &str| {
        let value = optional(key)?;
        if value.is_some_and(|v| v < 0.) {
            return Err(xml_error(node, format!("negative signal {key}")));
        }
        Ok(value)
    };
    let physical = match (
        optional_child(node, "positionRoad")?,
        optional_child(node, "positionInertial")?,
    ) {
        (None, None) => None,
        (Some(_), Some(_)) => {
            return Err(xml_error(node, "signal has conflicting physical anchors"));
        }
        (Some(n), None) => Some(SignalPosition::Road {
            road: identifier(n, "roadId")?,
            s: number(n, "s")?,
            t: number(n, "t")?,
            z_offset: number(n, "zOffset")?,
            h_offset: number(n, "hOffset")?,
            pitch: angle(n, "pitch")?,
            roll: angle(n, "roll")?,
        }),
        (None, Some(n)) => Some(SignalPosition::Inertial {
            x: number(n, "x")?,
            y: number(n, "y")?,
            z: number(n, "z")?,
            hdg: number(n, "hdg")?,
            pitch: angle(n, "pitch")?,
            roll: angle(n, "roll")?,
        }),
    };
    Ok(SignalDetails {
        boards: boards::panels(node)?,
        message_boards: boards::messages(node)?,
        rules: sign_rules::parse(node)?,
        physical,
        user_data: attributes(node),
        country_revision: node.attribute("countryRevision").map(str::to_owned),
        text: node.attribute("text").map(str::to_owned),
        width: dimension("width")?,
        length: dimension("length")?,
        height: dimension("height")?,
        pitch: optional("pitch")?,
        roll: optional("roll")?,
        references: references(node)?,
    })
}

pub(super) fn references(node: Node<'_, '_>) -> Result<Vec<DeviceReference>, CoreError> {
    children(node, "reference")
        .map(|r| {
            Ok(DeviceReference {
                id: identifier(r, "elementId")?,
                element: match attr(r, "elementType")? {
                    "signal" => DeviceKind::Signal,
                    "object" => DeviceKind::Object,
                    _ => return Err(xml_error(r, "expected an object or signal reference")),
                },
                role: r.attribute("type").map(str::to_owned),
            })
        })
        .collect()
}

// Some sources renumber a stop line but retain its old ID on the light. Require
// the reverse dependency and independent evidence of the target's role.
pub(super) fn reconcile_stop_lines(roads: &mut [RoadSpec], warnings: &mut Vec<String>) {
    use std::collections::BTreeSet;
    fn stop_line(r: &DeviceReference) -> bool {
        r.role
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("stopline"))
    }
    fn linked(line: &SignalSpec, light: &SignalSpec) -> bool {
        !line.dynamic
            && line.orientation == light.orientation
            && (line.s - light.s).abs() <= 1.0
            && line
                .dependencies
                .iter()
                .any(|d| d.signal_id == light.id && d.kind.as_deref() == Some("trafficLight"))
    }
    let code = |s: &SignalSpec| {
        (
            s.country.clone(),
            s.details.country_revision.clone(),
            s.signal_type.clone(),
            s.subtype.clone(),
        )
    };
    let mut known = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for road in roads.iter() {
        for light in &road.signals {
            ids.insert(light.id.clone());
            if light.dynamic {
                for r in light
                    .details
                    .references
                    .iter()
                    .filter(|r| stop_line(r) && r.element == DeviceKind::Signal)
                {
                    if let Some(line) = road
                        .signals
                        .iter()
                        .find(|s| s.id == r.id && linked(s, light))
                    {
                        known.insert(code(line));
                    }
                }
            }
        }
    }
    for road in roads {
        for i in 0..road.signals.len() {
            let light = &road.signals[i];
            if !light.dynamic {
                continue;
            }
            let mut refs = light
                .details
                .references
                .iter()
                .enumerate()
                .filter(|(_, r)| stop_line(r));
            let Some((j, r)) = refs.next() else { continue };
            if refs.next().is_some() || r.element != DeviceKind::Signal || ids.contains(&r.id) {
                continue;
            }
            let mut candidates = road.signals.iter().filter(|s| linked(s, light));
            let Some(line) = candidates.next() else {
                continue;
            };
            if candidates.next().is_some() || !(line.stop_line || known.contains(&code(line))) {
                continue;
            }
            warnings.push(format!("Road {} signal {}: replaced missing stopline {} with {} using the reciprocal trafficLight dependency",road.id,light.id,r.id,line.id));
            road.signals[i].details.references[j].id = line.id.clone();
        }
    }
}

fn angle(n: Node<'_, '_>, key: &str) -> Result<Option<f64>, CoreError> {
    n.attribute(key).map(|_| number(n, key)).transpose()
}

pub(super) fn attribute(n: Node<'_, '_>) -> Option<UserAttribute> {
    let parent = n.parent_element()?;
    if !matches!(
        parent.tag_name().name(),
        "header"
            | "road"
            | "laneSection"
            | "center"
            | "lane"
            | "junction"
            | "signal"
            | "signalReference"
            | "staticBoard"
            | "vmsBoard"
            | "sign"
            | "object"
    ) || n
        .children()
        .any(|c| c.is_text() && c.text().is_some_and(|s| !s.trim().is_empty()))
        || n.attributes()
            .any(|a| a.namespace().is_some() || !matches!(a.name(), "code" | "value"))
    {
        return None;
    }
    let records = n
        .children()
        .filter(Node::is_element)
        .map(SourceRecord::read)
        .collect::<Option<Vec<_>>>()?;
    let code = n
        .attribute("code")
        .or_else(|| records.first().map(SourceRecord::tag))?;
    Some(UserAttribute {
        code: code.into(),
        value: n.attribute("value").map(str::to_owned),
        records,
    })
}
pub(super) fn attributes(n: Node<'_, '_>) -> Vec<UserAttribute> {
    children(n, "userData").filter_map(attribute).collect()
}
