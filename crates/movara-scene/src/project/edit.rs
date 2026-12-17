//! Apply a single edit to the private transaction candidate.
use super::*;
impl LayoutEdit {
    /// Record inverse operations in application order, reversed once per transaction.
    pub(super) fn apply(
        &self,
        layout: &mut RoadLayout,
        controls: &mut BTreeMap<String, JunctionSettings>,
        undo: &mut Vec<Self>,
        junction_ids: &mut JunctionIds,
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
                | Self::StreetLaneCount { .. }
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
            Self::RoadObject { road, id, set } => {
                let i = index(&road)?;
                let set = set.apply(&mut layout.roads[i], &id)?;
                undo.push(Self::RoadObject { road, id, set });
            }
            Self::SignalPosition {
                road,
                id,
                mut position,
            } => {
                let i = index(&road)?;
                let signal = layout.roads[i]
                    .signals
                    .iter_mut()
                    .find(|s| s.id == id && s.approach.is_none() && !s.invalidated)
                    .ok_or_else(|| {
                        invalid(format!("Unknown independent signal {id} on road {road}"))
                    })?;
                std::mem::swap(&mut signal.details.physical, &mut position);
                undo.push(Self::SignalPosition { road, id, position });
            }
            Self::Signal { road, id, set } => {
                let i = index(&road)?;
                let set = set.apply(&mut layout.roads[i], &id)?;
                undo.push(Self::Signal { road, id, set });
            }
            Self::TerminalRadius { id, radius } => terminal::resize(layout, &id, radius, undo)?,
            Self::PlaceRamp {
                id,
                station,
                merge,
                radius,
                angle,
            } => {
                let mut road = ramp::place(
                    &layout.roads[index(&id)?],
                    carriageway::next_id(layout)?,
                    station,
                    merge,
                    radius,
                    angle,
                )?;
                carriageway::join_destination(layout, &mut road, merge, undo)?;
                Self::AddRoad {
                    road: Box::new(road),
                    index: None,
                }
                .apply(layout, controls, undo, junction_ids)?;
            }
            Self::CreateRamp { id, merge, radius } => {
                let at = index(&id)?;
                let first = carriageway::next_id(layout)?;
                let jid = layout
                    .junctions
                    .iter()
                    .filter_map(|j| j.id.parse::<u64>().ok())
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or_else(|| invalid("No available junction ID"))?
                    .to_string();
                let mut road = layout.roads[at].clone();
                let (through, ramp, junction) =
                    ramp::create(&mut road, first, jid.clone(), merge, radius)?;
                undo.push(Self::AddRoad {
                    road: Box::new(std::mem::replace(&mut layout.roads[at], road)),
                    index: Some(at),
                });
                undo.push(Self::RemoveRoad { id });
                for new in [through, ramp] {
                    Self::AddRoad {
                        road: Box::new(new),
                        index: None,
                    }
                    .apply(layout, controls, undo, junction_ids)?;
                }
                Self::JunctionRecord {
                    id: jid,
                    index: layout.junctions.len(),
                    record: Some(Box::new(junction)),
                }
                .apply(layout, controls, undo, junction_ids)?;
            }
            Self::PairCarriageways { id, opposite } => {
                corridor::pair(layout, &id, opposite.as_deref(), undo)?
            }
            Self::DividedRoads { groups } => undo.push(Self::DividedRoads {
                groups: std::mem::replace(&mut layout.divided_roads, groups),
            }),
            Self::CreateHighway {
                start,
                end,
                lanes,
                width,
                median,
                shoulder,
            } => {
                let first = carriageway::next_id(layout)?;
                for road in carriageway::highway(first, start, end, lanes, width, median, shoulder)?
                {
                    Self::AddRoad {
                        road: Box::new(road),
                        index: None,
                    }
                    .apply(layout, controls, undo, junction_ids)?;
                }
                undo.push(Self::DividedRoads {
                    groups: layout.divided_roads.clone(),
                });
                layout
                    .divided_roads
                    .push(movara_core::road_layout::DividedRoad {
                        forward: first.to_string(),
                        reverse: (first + 1).to_string(),
                        median,
                    });
            }
            Self::CreateCircle {
                center,
                radius,
                width,
                lanes,
            } => {
                let road = roundabout::circular_road(
                    carriageway::next_id(layout)?,
                    center,
                    radius,
                    width,
                    lanes,
                    0.,
                )?;
                Self::AddRoad {
                    road: Box::new(road),
                    index: None,
                }
                .apply(layout, controls, undo, junction_ids)?;
            }
            Self::CreateRoundabout {
                center,
                radius,
                width,
                arms,
                lanes,
                rotation,
                length,
                crossing,
            } => {
                let first = carriageway::next_id(layout)?;
                for road in roundabout::create(
                    first, center, radius, width, arms, lanes, rotation, length, crossing,
                )? {
                    Self::AddRoad {
                        road: Box::new(road),
                        index: None,
                    }
                    .apply(layout, controls, undo, junction_ids)?;
                }
            }
            Self::ResizeRoundabout { id, radius, width } => {
                for change in roundabout::resize(layout, &id, radius, width)? {
                    change.apply(layout, controls, undo, junction_ids)?;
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
                let previous = road.elevations.clone();
                crate::road_project::profile::replace(road, elevations)?;
                undo.push(Self::StreetElevations {
                    id,
                    elevations: previous,
                });
            }
            Self::InsertStreetPoint { id, station } => {
                let road = &layout.roads[index(&id)?];
                if !road.has_reference() {
                    streets::insert_point(road, station)?.apply(
                        layout,
                        controls,
                        undo,
                        junction_ids,
                    )?;
                } else {
                    let at = index(&id)?;
                    undo.push(Self::AddRoad {
                        road: Box::new(road.clone()),
                        index: Some(at),
                    });
                    undo.push(Self::RemoveRoad { id });
                    reference::insert(&mut layout.roads[at], station)?;
                }
            }
            Self::DetachStreetEnd { id, start, point } => {
                streets::detach(layout, &layout.roads[index(&id)?], start, point)?.apply(
                    layout,
                    controls,
                    undo,
                    junction_ids,
                )?;
            }
            Self::SplitStreet {
                id,
                station,
                new_id,
            } => {
                let i = index(&id)?;
                let parts = streets::split(&layout.roads[i], station, new_id)?;
                streets::replace(layout, controls, undo, junction_ids, &[i], parts)?;
            }
            Self::MergeStreets { id, other } => {
                let (i, j) = (index(&id)?, index(&other)?);
                let merged = streets::merge(&layout.roads[i], &layout.roads[j])?;
                streets::replace(layout, controls, undo, junction_ids, &[i, j], [merged])?;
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
            .apply(layout, controls, undo, junction_ids)?,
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
            Self::JunctionApproaches { id, approaches } => {
                if layout.junctions.iter().any(|j| j.id == id) {
                    return Err(invalid("Choose a generated junction"));
                }
                let settings = controls.entry(id.clone()).or_default();
                let previous = std::mem::replace(&mut settings.approaches, approaches);
                if *settings == JunctionSettings::default() {
                    controls.remove(&id);
                }
                undo.push(Self::JunctionApproaches {
                    id,
                    approaches: previous,
                });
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
            Self::ResetReferenceLine { id } => {
                let at = index(&id)?;
                let r = &mut layout.roads[at];
                if !r.has_reference() {
                    return Err(invalid("Select an imported reference point"));
                }
                undo.push(Self::AddRoad {
                    road: Box::new(r.clone()),
                    index: Some(at),
                });
                undo.push(Self::RemoveRoad { id });
                if !r.reference_base.is_empty() {
                    r.geometries = std::mem::take(&mut r.reference_base);
                }
                r.reference_controls = import_controls(r);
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
                .apply(layout, controls, undo, junction_ids)?;
            }
            Self::ReferenceControls {
                id,
                controls: points,
            } => {
                let at = index(&id)?;
                let r = &mut layout.roads[at];
                undo.push(Self::AddRoad {
                    road: Box::new(r.clone()),
                    index: Some(at),
                });
                undo.push(Self::RemoveRoad { id });
                reference::rebuild(r, points)?;
            }
            Self::MoveReferencePoint {
                id,
                index: point,
                offset: [dx, dy],
            } => {
                let mut points = layout.roads[index(&id)?].reference_controls.clone();
                let p = points.get_mut(point).ok_or_else(|| {
                    invalid(format!("Unknown reference point {point} on road {id}"))
                })?;
                p.dx = dx;
                p.dy = dy;
                Self::ReferenceControls {
                    id,
                    controls: points,
                }
                .apply(layout, controls, undo, junction_ids)?;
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
                    points: if points.len() > 2 || tangents.iter().any(Option::is_some) {
                        points
                    } else {
                        vec![]
                    },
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
                    auto_width: road.junction_crosswalk_width,
                }
                .apply(layout, controls, undo, junction_ids)?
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
                    .apply(layout, controls, undo, junction_ids);
                }
                if !road.auto_junctions {
                    let at = index(&id)?;
                    let mut next = carriageway::extend(
                        &mut road,
                        carriageway::next_id(layout)?,
                        front,
                        start,
                    )?;
                    undo.push(Self::AddRoad {
                        road: Box::new(std::mem::replace(&mut layout.roads[at], road)),
                        index: Some(at),
                    });
                    undo.push(Self::RemoveRoad { id });
                    carriageway::join_destination(layout, &mut next, front, undo)?;
                    return Self::AddRoad {
                        road: Box::new(next),
                        index: None,
                    }
                    .apply(layout, controls, undo, junction_ids);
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
                .apply(layout, controls, undo, junction_ids)?
            }
            Self::StreetLanes {
                id,
                forward,
                reverse,
            } => {
                let start = index(&id)?;
                streets::resize(layout, undo, start, [forward, reverse])?;
            }
            Self::StreetWalks { id, left, right } => {
                let i = index(&id)?;
                let road = &mut layout.roads[i];
                if !road.auto_junctions || road.roundabout || road.lane_sections.len() != 1 {
                    return Err(invalid("Choose a drawn street to change sidewalks"));
                }
                undo.push(Self::AddRoad {
                    road: Box::new(road.clone()),
                    index: Some(i),
                });
                undo.push(Self::RemoveRoad { id });
                let s = &mut road.lane_sections[0];
                section::set_walk(&mut s.right, -1, right);
                section::set_walk(&mut s.left, 1, left);
            }
            Self::StreetSidewalks { id, left, right } => {
                let start = index(&id)?;
                streets::sidewalks(layout, undo, start, [right, left])?;
            }
            Self::StreetLaneCount {
                road,
                side,
                start,
                end,
                count,
                mode,
            } => {
                let i = index(&road)?;
                let r = &mut layout.roads[i];
                undo.push(Self::AddRoad {
                    road: Box::new(r.clone()),
                    index: Some(i),
                });
                undo.push(Self::RemoveRoad { id: road });
                streets::change_count(r, side, [start, end], count, mode)?;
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
                let target = side
                    .iter_mut()
                    .find(|l| l.lane_type == "driving" && l.id == lane)
                    .ok_or_else(|| invalid("Choose a driving lane for the transition"))?;
                let previous = std::mem::replace(&mut target.tapers, tapers);
                undo.push(Self::StreetTapers {
                    road,
                    lane,
                    tapers: previous,
                });
            }
            Self::StreetMarking { ref road, lane, .. }
            | Self::StreetMarkingRange { ref road, lane, .. }
            | Self::BoundaryMarks { ref road, lane, .. } => {
                let at = index(road)?;
                let marks = super::paint::apply(&mut layout.roads[at], lane, self)?;
                undo.push(Self::BoundaryMarks {
                    road: road.clone(),
                    lane,
                    marks,
                });
            }
            Self::ImportedSeamWidth {
                road,
                section,
                lane,
                width,
            } => {
                let at = index(&road)?;
                let r = &mut layout.roads[at];
                if !crate::width_seams(r)
                    .iter()
                    .any(|s| s.section == section && s.lane == lane)
                {
                    return Err(invalid(
                        "Select a continuous lane shared by two imported sections",
                    ));
                }
                let s = &mut r.lane_sections[section];
                let target = s
                    .left
                    .iter_mut()
                    .chain(&mut s.right)
                    .find(|l| l.id == lane)
                    .unwrap();
                undo.push(Self::ImportedSeamWidth {
                    road,
                    section,
                    lane,
                    width: std::mem::replace(&mut target.seam_width, width),
                });
            }
            Self::ImportedLaneWidths {
                road,
                section,
                lane,
                points,
            } => {
                let at = index(&road)?;
                let r = &mut layout.roads[at];
                if r.auto_junctions || !r.has_reference() {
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
                .apply(layout, controls, undo, junction_ids)?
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
                .apply(layout, controls, undo, junction_ids)?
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
            Self::LaneAccess {
                road,
                section,
                lane,
                mut access,
            } => {
                let at = index(&road)?;
                let target = section_lane(&mut layout.roads[at], section, lane)?;
                std::mem::swap(&mut target.properties.access, &mut access);
                undo.push(Self::LaneAccess {
                    road,
                    section,
                    lane,
                    access,
                })
            }
            Self::LaneSpeeds {
                road,
                section,
                lane,
                mut speeds,
            } => {
                let at = index(&road)?;
                let target = section_lane(&mut layout.roads[at], section, lane)?;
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
            Self::DeleteRoads { ids } => removal::delete(layout, &ids, undo)?,
            Self::JunctionRecord { id, index, record } => {
                if record.as_ref().is_some_and(|r| r.id != id) || index > layout.junctions.len() {
                    return Err(invalid("Invalid junction record"));
                }
                let existing = layout.junctions.iter().position(|j| j.id == id);
                if existing.is_some_and(|at| at != index) || existing.is_none() && record.is_none()
                {
                    return Err(invalid("Unexpected junction position"));
                }
                let previous = existing.map(|at| Box::new(layout.junctions.remove(at)));
                if let Some(j) = record {
                    layout.junctions.insert(index, *j);
                }
                undo.push(Self::JunctionRecord {
                    id,
                    index,
                    record: previous,
                });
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

fn section_lane(
    road: &mut RoadSpec,
    section: usize,
    lane: i32,
) -> Result<&mut movara_core::road_layout::LaneSpec, CoreError> {
    road.lane_sections
        .get_mut(section)
        .and_then(|s| s.left.iter_mut().chain(&mut s.right).find(|l| l.id == lane))
        .ok_or_else(|| {
            invalid(format!(
                "Unknown road {} section {section} lane {lane}",
                road.id
            ))
        })
}
