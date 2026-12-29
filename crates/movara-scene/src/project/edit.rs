//! Apply a single edit to the private transaction candidate.
use super::*;
impl LayoutEdit {
    /// Record inverse operations in application order, reversed once per transaction.
    pub(super) fn apply(
        &self,
        layout: &mut ProjectLayout,
        controls: &mut BTreeMap<String, JunctionSettings>,
        undo: &mut Inverse,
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
            Self::RoadLanes { .. }
                | Self::SpeedBoards { .. }
                | Self::AutoShoulders { .. }
                | Self::FillShoulders { .. }
                | Self::RoadCycleways { .. }
                | Self::RoadSidewalks { .. }
                | Self::RoadLaneCount { .. }
                | Self::InsertRoadPoint { .. }
                | Self::SplitRoad { .. }
                | Self::MergeRoads { .. }
                | Self::DetachRoadEnd { .. }
        ) {
            layout.validate_authoring()?;
            for road in layout.roads.iter().filter(|r| r.auto_junctions) {
                crate::compile::validate_axis(road)?;
            }
        }
        let mut add_divided = |layout: &mut ProjectLayout,
                               start,
                               end,
                               lanes,
                               width,
                               median,
                               edge|
         -> Result<(), CoreError> {
            let first = carriageway::next_id(layout)?;
            for road in carriageway::divided(first, start, end, lanes, width, median, edge)? {
                HistoryOp::AddRoad {
                    road: Box::new(road),
                    index: None,
                }
                .apply(layout, controls, undo, junction_ids)?;
            }
            undo.push(HistoryOp::DividedRoads {
                groups: layout.divided_roads.clone(),
            });
            layout.divided_roads.push(crate::model::DividedRoad {
                forward: first.to_string(),
                reverse: (first + 1).to_string(),
                median,
            });
            Ok(())
        };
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
                HistoryOp::AddRoad {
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
                undo.push(HistoryOp::AddRoad {
                    road: Box::new(std::mem::replace(&mut layout.roads[at], road)),
                    index: Some(at),
                });
                undo.push(HistoryOp::RemoveRoad { id });
                for new in [through, ramp] {
                    HistoryOp::AddRoad {
                        road: Box::new(new),
                        index: None,
                    }
                    .apply(layout, controls, undo, junction_ids)?;
                }
                HistoryOp::JunctionRecord {
                    id: jid,
                    index: layout.junctions.len(),
                    record: Some(Box::new(junction)),
                }
                .apply(layout, controls, undo, junction_ids)?;
            }
            Self::PairCarriageways { id, opposite } => {
                corridor::pair(layout, &id, opposite.as_deref(), undo)?
            }
            Self::CreateHighway {
                start,
                end,
                lanes,
                width,
                median,
                shoulder,
            } => add_divided(
                layout,
                start,
                end,
                lanes,
                width,
                median,
                carriageway::Edge::Shoulder(shoulder),
            )?,
            Self::CreateDividedStreet {
                start,
                end,
                lanes,
                width,
                median,
                cycleway,
                sidewalk,
            } => add_divided(
                layout,
                start,
                end,
                lanes,
                width,
                median,
                carriageway::Edge::Street { sidewalk, cycleway },
            )?,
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
                HistoryOp::AddRoad {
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
                    HistoryOp::AddRoad {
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
            Self::RoadProfile { id, points } => {
                let at = index(&id)?;
                let r = &mut layout.roads[at];
                let elevations = r.elevations.clone();
                crate::compile::profile::set(r, points)?;
                undo.push(HistoryOp::RoadElevations { id, elevations });
            }
            Self::ExplicitPath { id } => {
                let (points, tangents) =
                    crate::compile::bezier::primitive_controls(&layout.roads[index(&id)?])?;
                Self::RoadPath {
                    id,
                    points,
                    tangents,
                    radii: vec![],
                }
                .apply(layout, controls, undo, junction_ids)?;
            }
            Self::InsertRoadPoint { id, station } => {
                let road = &layout.roads[index(&id)?];
                if !road.has_reference() {
                    road_edit::insert_point(road, station)?.apply(
                        layout,
                        controls,
                        undo,
                        junction_ids,
                    )?;
                } else {
                    let at = index(&id)?;
                    undo.push(HistoryOp::AddRoad {
                        road: Box::new(road.clone()),
                        index: Some(at),
                    });
                    undo.push(HistoryOp::RemoveRoad { id });
                    reference::insert(&mut layout.roads[at], station)?;
                }
            }
            Self::DetachRoadEnd { id, start, point } => {
                road_edit::detach(layout, &layout.roads[index(&id)?], start, point)?.apply(
                    layout,
                    controls,
                    undo,
                    junction_ids,
                )?;
            }
            Self::SplitRoad {
                id,
                station,
                new_id,
            } => {
                let i = index(&id)?;
                let parts = road_edit::split(&layout.roads[i], station, new_id)?;
                road_edit::replace(layout, controls, undo, junction_ids, &[i], parts)?;
            }
            Self::MergeRoads { id, other } => {
                let (i, j) = (index(&id)?, index(&other)?);
                let merged = road_edit::merge(&layout.roads[i], &layout.roads[j])?;
                road_edit::replace(layout, controls, undo, junction_ids, &[i, j], [merged])?;
            }
            Self::DrawCurve {
                id,
                start,
                through,
                end,
                crossing,
            } => {
                let i = layout.roads.len();
                HistoryOp::AddRoad {
                    road: Box::new(crate::curved_road(id, start, through, end, crossing)?),
                    index: None,
                }
                .apply(layout, controls, undo, junction_ids)?;
                road_edit::cross_section::auto_shoulders(layout, undo, i, 1.8)?;
            }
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
            Self::JunctionCurves { id, curves } => {
                let settings = controls.entry(id.clone()).or_default();
                let previous = std::mem::replace(&mut settings.curves, curves);
                if *settings == JunctionSettings::default() {
                    controls.remove(&id);
                }
                undo.push(Self::JunctionCurves {
                    id,
                    curves: previous,
                });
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
            Self::JunctionMovements { id, links } => {
                let settings = controls.entry(id.clone()).or_default();
                let previous = std::mem::replace(&mut settings.links, links);
                if *settings == JunctionSettings::default() {
                    controls.remove(&id);
                }
                undo.push(Self::JunctionMovements {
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
                undo.push(HistoryOp::AddRoad {
                    road: Box::new(r.clone()),
                    index: Some(at),
                });
                undo.push(HistoryOp::RemoveRoad { id });
                if !r.reference_base.is_empty() {
                    r.geometries = std::mem::take(&mut r.reference_base);
                }
                r.reference_controls = initial_controls(r);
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
                undo.push(HistoryOp::AddRoad {
                    road: Box::new(r.clone()),
                    index: Some(at),
                });
                undo.push(HistoryOp::RemoveRoad { id });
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
            Self::RoadPath {
                id,
                points,
                radii,
                tangents,
            } => {
                let road = &layout.roads[index(&id)?];
                let geometries = crate::compile::editable_geometry(&points, &radii, &tangents)?;
                HistoryOp::RoadGeometry {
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
            Self::PrependRoad { id, start } | Self::ExtendRoad { id, end: start } => {
                let front = matches!(self, Self::PrependRoad { .. });
                let mut road = layout.roads[index(&id)?].clone();
                if !road.control_points.is_empty() {
                    let mut points = road.control_points;
                    if points.first() == points.last() {
                        return Err(invalid("A closed road has no open endpoints"));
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
                    return Self::RoadPath {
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
                    undo.push(HistoryOp::AddRoad {
                        road: Box::new(std::mem::replace(&mut layout.roads[at], road)),
                        index: Some(at),
                    });
                    undo.push(HistoryOp::RemoveRoad { id });
                    carriageway::join_destination(layout, &mut next, front, undo)?;
                    return HistoryOp::AddRoad {
                        road: Box::new(next),
                        index: None,
                    }
                    .apply(layout, controls, undo, junction_ids);
                }
                if front {
                    crate::project::construction::prepend_road(&mut road, start)?;
                } else {
                    crate::project::construction::extend_road(&mut road, start)?;
                }
                HistoryOp::RoadGeometry {
                    elevations: None,
                    id,
                    points: vec![],
                    radii: vec![],
                    tangents: vec![],
                    auto_width: road.junction_crosswalk_width,
                    geometries: road.spec.geometries,
                }
                .apply(layout, controls, undo, junction_ids)?
            }
            Self::RoadLanes {
                id,
                forward,
                reverse,
            } => {
                let start = index(&id)?;
                road_edit::resize(layout, undo, start, [forward, reverse])?;
            }
            Self::AutoShoulders { id, width } => {
                let i = index(&id)?;
                road_edit::cross_section::auto_shoulders(layout, undo, i, width)?;
            }
            Self::FillShoulders { width } => {
                road_edit::cross_section::fill_shoulders(layout, undo, width)?;
            }
            Self::RoadCycleways {
                id,
                left,
                right,
                automatic,
                median_guardrail,
                bike_guardrail,
            } => {
                let i = index(&id)?;
                road_edit::cross_section::cycleways(
                    layout,
                    undo,
                    i,
                    [left, right],
                    automatic,
                    median_guardrail,
                    bike_guardrail,
                )?;
            }
            Self::RoadWalks { id, left, right } => {
                let i = index(&id)?;
                let road = &mut layout.roads[i];
                if !road.auto_junctions || road.roundabout || road.lane_sections.len() != 1 {
                    return Err(invalid("Choose a drawn road to change sidewalks"));
                }
                undo.push(HistoryOp::AddRoad {
                    road: Box::new(road.clone()),
                    index: Some(i),
                });
                undo.push(HistoryOp::RemoveRoad { id });
                let s = &mut road.lane_sections[0];
                section::set_walk(&mut s.right, -1, right);
                section::set_walk(&mut s.left, 1, left);
            }
            Self::RoadSidewalks { id, left, right } => {
                let start = index(&id)?;
                road_edit::sidewalks(layout, undo, start, [right, left])?;
            }
            Self::RoadLaneCount {
                road,
                side,
                start,
                end,
                count,
                mode,
            } => {
                let i = index(&road)?;
                let r = &mut layout.roads[i];
                undo.push(HistoryOp::AddRoad {
                    road: Box::new(r.clone()),
                    index: Some(i),
                });
                undo.push(HistoryOp::RemoveRoad { id: road });
                road_edit::change_count(r, side, [start, end], count, mode)?;
            }
            Self::RoadTapers { road, lane, tapers } => {
                let at = index(&road)?;
                let r = &mut layout.roads[at];
                if !r.auto_junctions {
                    return Err(invalid("Choose a drawn road for a lane transition"));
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
                undo.push(Self::RoadTapers {
                    road,
                    lane,
                    tapers: previous,
                });
            }
            Self::RoadMarking { ref road, lane, .. }
            | Self::RoadMarkingRange { ref road, lane, .. } => {
                let at = index(road)?;
                let marks = super::paint::apply(&mut layout.roads[at], lane, self)?;
                undo.push(HistoryOp::BoundaryMarks {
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
                    return Err(invalid("Choose a lane or sidewalk on a drawn road"));
                }
                let l = r
                    .spec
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
                target.widths = section::widths(&target.lane_type, &points, r.spec.length)?;
                undo.push(Self::LaneWidths {
                    road,
                    lane,
                    points: previous,
                })
            }
            Self::LaneStencils { id, mut stencils } => {
                let i = index(&id)?;
                let road = &mut layout.roads[i];
                if !road.auto_junctions || road.roundabout {
                    return Err(invalid("Choose a drawn road for markings"));
                }
                std::mem::swap(&mut road.stencils, &mut stencils);
                undo.push(Self::LaneStencils { id, stencils });
            }
            Self::SpeedBoards { id, boards } => {
                let at = index(&id)?;
                let road = &mut layout.roads[at];
                if !road.auto_junctions || road.roundabout {
                    return Err(invalid("Choose a drawn road for speed signs"));
                }
                let previous = road.speed_boards();
                road.signals = section::speed_boards(road, &boards)?;
                undo.push(Self::SpeedBoards {
                    id,
                    boards: previous,
                });
            }
            Self::RoadCrosswalks {
                id,
                auto_width,
                crossings,
            } => {
                let at = index(&id)?;
                let road = &mut layout.roads[at];
                if !road.auto_junctions {
                    return Err(invalid("Choose a drawn road for crosswalks"));
                }
                let inverse = Self::RoadCrosswalks {
                    id,
                    auto_width: road.junction_crosswalk_width,
                    crossings: section::manual_points(road),
                };
                section::set_crossings(road, auto_width, &crossings)?;
                undo.push(inverse)
            }
            Self::RoadCrossing { id, crossing } => {
                let r = &layout.roads[index(&id)?];
                Self::RoadCrosswalks {
                    auto_width: crossing.then(|| r.junction_crosswalk_width.unwrap_or(3.)),
                    crossings: section::manual_points(r),
                    id,
                }
                .apply(layout, controls, undo, junction_ids)?
            }
            Self::Road {
                id,
                extensions,
                start,
                through,
                end,
                crossing,
            } => {
                let number = id.parse::<i64>().map_err(invalid)?;
                let mut next = if let Some(middle) = through {
                    crate::curved_road(number, start, middle, end, crossing)?
                } else {
                    crate::straight_road(number, start, end, crossing)?
                };
                for point in extensions {
                    crate::project::construction::extend_road(&mut next, point)?;
                }
                HistoryOp::RoadGeometry {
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
                    geometries: next.spec.geometries,
                    points: vec![],
                    radii: vec![],
                    tangents: vec![],
                }
                .apply(layout, controls, undo, junction_ids)?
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
            Self::DeleteSelection { ids } => removal::delete(layout, &ids, undo)?,
            Self::DrawRoad {
                start,
                through,
                end,
                crossing,
                counts,
                target,
                auto_shoulder,
            } => {
                let i = layout.roads.len();
                let road =
                    road_edit::connection(layout, start, through, end, crossing, counts, target)?;
                HistoryOp::AddRoad {
                    road: Box::new(road),
                    index: None,
                }
                .apply(layout, controls, undo, junction_ids)?;
                let width = auto_shoulder.unwrap_or(1.8);
                if width != 0. {
                    road_edit::cross_section::auto_shoulders(layout, undo, i, width)?;
                }
            }
        }
        Ok(())
    }
}

fn section_lane(
    road: &mut AuthoredRoad,
    section: usize,
    lane: i32,
) -> Result<&mut crate::model::AuthoredLane, CoreError> {
    road.spec
        .lane_sections
        .get_mut(section)
        .and_then(|s| s.left.iter_mut().chain(&mut s.right).find(|l| l.id == lane))
        .ok_or_else(|| {
            invalid(format!(
                "Unknown road {} section {section} lane {lane}",
                road.spec.id
            ))
        })
}
