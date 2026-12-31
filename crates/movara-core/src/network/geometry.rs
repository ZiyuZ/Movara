//! Road topology, pose sampling, and the curvature-based speed envelope.
mod cross_paths;
mod crosswalk;
mod links;
mod outlines;
mod rails;
mod signals;

use links::lane_edges;
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use crate::error::CoreError;
use crate::math::{Pose3, Vec3, normalize_angle};

use crate::road_layout::{
    ContactPoint, CurveSample3D, LaneDistances, LanePath, LaneSpec, LinkElementType, RoadAxis,
    RoadLayout, RoadLinkTarget, RoadSpec, RoadSpeed, RoadType, SignalSpec, checked_station,
    map_error, parameter_error,
};
use crate::signal::ApproachDirection;
use crate::signal::SignalGroup;

use super::{
    Crosswalk3D, DirectedLane, LaneKey, RoadNetwork, SignalMarker3D, SignalizedJunction,
    TrafficSign,
};

pub const DEFAULT_SPEED_LIMIT_MPS: f64 = 13.89;
const COMFORT_LATERAL_ACCEL: f64 = 2.4;
const CURVE_APPROACH_DECEL: f64 = 1.5;
pub(crate) const CURVE_LOOKAHEAD_M: f64 = 60.0;
const MIN_EXIT_WIDTH_M: f64 = 2.0;
pub(crate) const TURN_MIN_ANGLE_RAD: f64 = 25.0 * PI / 180.0;

impl RoadNetwork {
    /// Build a runtime [`RoadNetwork`] from a parametric [`RoadLayout`].
    ///
    /// - `sample_step_m`: target longitudinal sampling interval (must be finite and `> 0`, e.g. `2.0`).
    /// - Resolves lane-section internal links, road-to-road links (`start`/`end`), and junction
    ///   `<connection><laneLink>` topology.
    pub fn from_layout(map: &RoadLayout, sample_step_m: f64) -> Result<Self, CoreError> {
        positive_parameter("sample_step_m", sample_step_m)?;
        map.validate_geometry()?;
        let mut roads = BTreeMap::new();
        let mut junction_ids = BTreeMap::new();
        for road in &map.roads {
            if roads.insert(road.id.as_str(), road).is_some() {
                return Err(map_error(format!("duplicate road ID {}", road.id)));
            }
        }
        for junction in &map.junctions {
            if !junction.signal_heading.is_finite() {
                return Err(map_error(format!(
                    "invalid signal heading for junction {}",
                    junction.id
                )));
            }
            if junction_ids
                .insert(junction.id.as_str(), junction)
                .is_some()
            {
                return Err(map_error(format!("duplicate junction ID {}", junction.id)));
            }
        }
        let mut network = Self {
            name: map.name.clone(),
            static_objects: Vec::new(),
            view: super::NetworkView {
                plaza_walks: Vec::new(),
                bounds_min: Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY),
                bounds_max: Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
                road_surfaces: Vec::new(),
                guardrails: Vec::new(),
                street_posts: None,
                junction_corners: BTreeMap::new(),
                road_markings: Vec::new(),
                sidewalks: Vec::new(),
                sidewalk_widths: Vec::new(),
                crosswalks: Vec::new(),
                pavement_marks: Vec::new(),
                signals: Vec::new(),
                junction_centers: BTreeMap::new(),
                corner_plantings: Vec::new(),
                junction_islands: BTreeMap::new(),
            },
            driving_lanes: Vec::new(),
            restricted_turns: Default::default(),
            axes: map.roads.iter().map(RoadAxis::from).collect(),
            entry_lanes: Vec::new(),
            exit_lanes: Vec::new(),
            sidewalk_keys: Vec::new(),
            sidewalk_profiles: BTreeMap::new(),
            sidewalk_links: Vec::new(),
            signalized_junctions: Vec::new(),
        };
        let mut indices = BTreeMap::new();
        let mut crossing_links = BTreeMap::new();
        let crossing_roads = cross_paths::crossing_roads(map);
        let invalidated: BTreeSet<_> = map
            .roads
            .iter()
            .flat_map(|r| &r.signals)
            .filter(|s| s.invalidated)
            .map(|s| s.id.as_str())
            .collect();
        let mut references = BTreeMap::<&str, Vec<super::SignalReference>>::new();
        for (road_index, road) in map.roads.iter().enumerate() {
            if road.lane_sections.is_empty() {
                return Err(map_error(format!("road {} has no lane sections", road.id)));
            }
            for link in road.predecessor.iter().chain(&road.successor) {
                let id = link.element_id.as_str();
                let exists = match link.element_type {
                    LinkElementType::Road => roads.contains_key(id),
                    LinkElementType::Junction => junction_ids.contains_key(id),
                };
                if !exists {
                    return Err(map_error(format!(
                        "road {} links to unknown {:?} {id}",
                        road.id, link.element_type
                    )));
                }
            }
            if let Some(junction) = &road.junction_id
                && !junction_ids.contains_key(junction.as_str())
            {
                return Err(map_error(format!(
                    "road {} belongs to unknown junction {junction}",
                    road.id
                )));
            }
            let first_lane = network.driving_lanes.len();
            let first_walk = network.sidewalk_keys.len();
            for (section_index, section) in road.lane_sections.iter().enumerate() {
                let end = road
                    .lane_sections
                    .get(section_index + 1)
                    .map_or(road.length, |next| next.s);
                let length = end - section.s;
                if !length.is_finite() || length <= 0.0 {
                    return Err(map_error(format!(
                        "road {} section {section_index} has invalid length",
                        road.id
                    )));
                }
                let mut intervals = (length / sample_step_m).ceil().max(1.0);
                let taper_lane = |lanes: &[crate::road_layout::LaneSpec]| {
                    lanes.iter().find(|l| l.taper.is_some()).map(|l| l.id)
                };
                let left = taper_lane(&section.left);
                let right = taper_lane(&section.right);
                if left.is_some() || right.is_some() {
                    intervals = intervals.max(24.);
                }
                if road.geometries.iter().any(|g| {
                    matches!(
                        g.kind,
                        crate::road_layout::PlanGeometryKind::ParamPoly3 { .. }
                    )
                }) {
                    intervals = intervals.max((length / 0.5).ceil()).max(12.);
                }
                if intervals >= usize::MAX as f64 {
                    return Err(parameter_error(
                        "sample_step_m",
                        "requested too many lane samples",
                    ));
                }
                let steps = intervals as usize;
                network.sample_surfaces(road, section_index, length, steps)?;
                for lane in section.left.iter().chain(&section.right) {
                    let driving = lane.is_travel_lane();
                    if !driving
                        && (!matches!(lane.lane_type.as_str(), "sidewalk" | "walking")
                            || crossing_roads.contains(road.id.as_str()))
                    {
                        continue;
                    }
                    for opposite in [false, true] {
                        if opposite && !(driving && lane.bidirectional()) {
                            continue;
                        }
                        let forward = lane.forward(road) ^ opposite;
                        let path = LanePath::compile(road, road_index, section_index, lane.id)?;
                        let mut polyline = Vec::new();
                        let mut widths = Vec::new();
                        let mut stations = Vec::new();
                        polyline
                            .try_reserve_exact(steps + 1)
                            .map_err(|err| parameter_error("sample_step_m", err.to_string()))?;
                        widths
                            .try_reserve_exact(steps + 1)
                            .map_err(|err| parameter_error("sample_step_m", err.to_string()))?;
                        let mut min_width = f64::INFINITY;
                        for index in 0..=steps {
                            let step = if forward { index } else { steps - index };
                            let s = if step == steps {
                                end
                            } else {
                                section.s + length * (step as f64 / intervals)
                            };
                            let sample = path.evaluate(&network.axes[road_index], s, forward)?;
                            network.include_bound(sample.position);
                            polyline.push(sample.position);
                            min_width = min_width.min(sample.width);
                            widths.push(sample.width);
                            if driving {
                                stations.push(s);
                            }
                        }
                        if driving {
                            let key = LaneKey {
                                opposite,
                                road_id: road.id.clone(),
                                section_index,
                                lane_id: lane.id,
                            };
                            let index = network.driving_lanes.len();
                            if indices.insert(key.clone(), index).is_some() {
                                return Err(map_error(format!("duplicate lane {key:?}")));
                            }
                            let distances = LaneDistances::compile(road, &path)?;
                            for s in &mut stations {
                                *s = distances.lane_s(*s, forward);
                            }
                            let (speed_limit, speed_changes) =
                                speed_profile(road, lane, section.s, end, forward, &distances)?;
                            let opposing_lane = if opposite {
                                network.driving_lanes[index - 1].opposing_lane = Some(index);
                                Some(index - 1)
                            } else {
                                None
                            };
                            network.driving_lanes.push(DirectedLane {
                                opposing_lane,
                                path,
                                index,
                                key,
                                is_junction_lane: road.junction_id.is_some(),
                                taper_lane: (if lane.id > 0 { left } else { right })
                                    .filter(|id| id.abs_diff(lane.id) <= 1),
                                junction_id: None,
                                bicycle_only: matches!(
                                    lane.lane_type.as_str(),
                                    "biking" | "bicycle"
                                ),
                                length: distances.length(),
                                distances,
                                stations,
                                road_s_start: if forward { section.s } else { end },
                                road_s_direction: if forward { 1.0 } else { -1.0 },
                                speed_limit,
                                speed_changes,
                                polyline,
                                widths,
                                predecessors: Vec::new(),
                                successors: Vec::new(),
                                left_adjacent_lane: None,
                                merge_into: None,
                                right_adjacent_lane: None,
                                signal_group: None,
                                signal_junction_id: None,
                                approach_direction: None,
                                left_turn_only: false,
                                left_wait_entry: false,
                                right_turn_only: false,
                                closed_motor: false,
                                closed_cycle: false,
                            });
                        } else {
                            network.sidewalk_keys.push(LaneKey {
                                opposite: false,
                                road_id: road.id.clone(),
                                section_index,
                                lane_id: lane.id,
                            });
                            if widths.iter().any(|w| *w > min_width + 1e-6) {
                                network
                                    .sidewalk_profiles
                                    .insert(network.view.sidewalks.len(), widths);
                            }
                            network.view.sidewalks.push(polyline);
                            network.view.sidewalk_widths.push(min_width);
                        }
                    }
                }
            }
            for object in road.objects.iter().filter(|o| !o.invalidated) {
                rails::read(road, object, sample_step_m, &mut network.view.guardrails)?;
                if let Some(kind) = object.pavement {
                    let (center, heading) =
                        road_marker(road, object.s, object.t, object.z_offset, object.hdg)?;
                    let mut lane_index = None;
                    if !matches!(
                        kind,
                        crate::road_layout::PavementKind::Gore
                            | crate::road_layout::PavementKind::StopLine
                            | crate::road_layout::PavementKind::YieldLine
                    ) {
                        let section = road
                            .lane_sections
                            .partition_point(|section| section.s <= object.s)
                            .saturating_sub(1);
                        for lane in &network.driving_lanes[first_lane..] {
                            if lane.key.section_index != section {
                                continue;
                            }
                            let sample =
                                road.eval_lane_center(section, lane.key.lane_id, object.s)?;
                            if (center.x - sample.position.x).hypot(center.y - sample.position.y)
                                < 0.5 * sample.width
                            {
                                lane_index = Some(lane.index);
                                break;
                            }
                        }
                    }
                    let contours = if kind == crate::road_layout::PavementKind::Gore {
                        let rings = outlines::project(road, object)?;
                        if rings.is_empty()
                            || rings
                                .iter()
                                .zip(&object.outlines)
                                .any(|(r, o)| r.len() < 3 || o.closed == Some(false))
                        {
                            return Err(map_error(format!(
                                "Road {} gore {} needs closed paint outlines",
                                road.id, object.id
                            )));
                        }
                        for &p in rings.iter().flatten() {
                            network.include_bound(p);
                        }
                        rings
                    } else {
                        Vec::new()
                    };
                    network.view.pavement_marks.push(super::PavementMark {
                        contours,
                        kind,
                        grade: -road.eval_reference_line(object.s)?.pitch.tan() * object.hdg.cos(),
                        lane_index,
                        road_s: object.s,
                        id: object.id.clone(),
                        name: object.name.clone(),
                        center,
                        heading,
                        length: object.length,
                        width: object.width,
                    });
                }
            }
            for object in road
                .objects
                .iter()
                .filter(|object| !object.invalidated && object.object_type == "crosswalk")
            {
                if !object.outlines.is_empty() {
                    let crossing = crosswalk::compile(road, object)?;
                    for &p in crossing.contours.iter().flatten() {
                        network.include_bound(p);
                    }
                    network.view.crosswalks.push(crossing);
                    continue;
                }
                positive_parameter("crosswalk.length", object.length)?;
                positive_parameter("crosswalk.width", object.width)?;
                if let Some(junction) = crosswalk::adjacent_junction(road, object) {
                    crossing_links.insert(network.view.crosswalks.len(), junction);
                }
                let (center, heading) =
                    road_marker(road, object.s, object.t, object.z_offset, object.hdg)?;
                let (sin, cos) = heading.sin_cos();
                for x in [-0.5 * object.length, 0.5 * object.length] {
                    for y in [-0.5 * object.width, 0.5 * object.width] {
                        let corner = Vec3::new(
                            center.x + x * cos - y * sin,
                            center.y + x * sin + y * cos,
                            center.z,
                        );
                        if !corner.x.is_finite() || !corner.y.is_finite() {
                            return Err(map_error(format!(
                                "crosswalk {} has non-finite bounds",
                                object.id
                            )));
                        }
                        network.include_bound(corner);
                    }
                }
                let landings = if object.crossing_owner.is_some()
                    && object.crossing_owner != Some(crate::road_layout::CrossingOwner::Refuge)
                {
                    let section = road
                        .lane_sections
                        .partition_point(|s| s.s <= object.s)
                        .saturating_sub(1);
                    let sidewalk = |side| {
                        network.sidewalk_keys[first_walk..]
                            .iter()
                            .position(|k| k.section_index == section && k.lane_id.signum() == side)
                            .map(|index| first_walk + index)
                            .ok_or_else(|| {
                                map_error(format!(
                                    "Crosswalk {} needs sidewalks on both sides",
                                    object.id
                                ))
                            })
                    };
                    Some([sidewalk(-1)?, sidewalk(1)?])
                } else {
                    None
                };
                network.view.crosswalks.push(Crosswalk3D {
                    centerline: vec![],
                    contours: vec![],
                    landing_points: None,
                    landings,
                    owner: object.crossing_owner.clone(),
                    signal_junction_id: None,
                    signal_group: signal_group_for_direction(heading.cos(), heading.sin()),
                    id: object.id.clone(),
                    center,
                    heading,
                    length: object.length,
                    width: object.width,
                });
            }
            let signal_lanes = |s: f64, orientation: &str, validity: &[(i32, i32)]| {
                let section = road
                    .lane_sections
                    .partition_point(|section| section.s <= s)
                    .saturating_sub(1);
                network.driving_lanes[first_lane..]
                    .iter()
                    .filter(|lane| lane.key.section_index == section)
                    .filter(|lane| {
                        let id = lane.key.lane_id;
                        // Some exporters use the sign facing direction for references.
                        // Explicit validity identifies the intended lanes unambiguously.
                        if !validity.is_empty()
                            && !validity.iter().any(|&(a, b)| (a..=b).contains(&id))
                        {
                            return false;
                        }
                        orientation == "none"
                            || orientation == if lane.road_s_direction > 0. { "+" } else { "-" }
                    })
                    .map(|lane| lane.index)
                    .collect::<Vec<_>>()
            };
            for reference in road
                .signal_references
                .iter()
                .filter(|s| !invalidated.contains(s.id.as_str()))
            {
                let s = checked_station(reference.s, 0., road.length)?;
                references
                    .entry(&reference.id)
                    .or_default()
                    .push(super::SignalReference {
                        road_id: road.id.clone(),
                        road_s: s,
                        lane_indices: signal_lanes(
                            s,
                            if reference.validity.is_empty() {
                                &reference.orientation
                            } else {
                                "none"
                            },
                            &reference.validity,
                        ),
                    });
            }
            for signal in road.signals.iter().filter(|s| !s.invalidated) {
                let offset = signal.h_offset + if signal.orientation == "-" { PI } else { 0.0 };
                let (_, logical_heading) =
                    road_marker(road, signal.s, signal.t, signal.z_offset, offset)?;
                let (position, heading, mount_height) =
                    signals::physical_pose(signal, road, &roads)?;
                let signal_group = is_vehicle_traffic_light(signal).then(|| {
                    let (sin, cos) = logical_heading.sin_cos();
                    signal_group_for_direction(cos, sin)
                });
                let lane_indices = signal_lanes(signal.s, &signal.orientation, &signal.validity);
                let mut approach_lanes = Vec::new();
                if signal_group.is_some() {
                    for &i in &lane_indices {
                        let lane = &network.driving_lanes[i];
                        if !lane.bicycle_only {
                            let pose = network.sample_lane_pose(i, lane.lane_station(signal.s)?)?;
                            if (pose.yaw - logical_heading).cos() > 0. {
                                approach_lanes.push(super::SignalLane {
                                    key: lane.key.clone(),
                                    lane_index: i,
                                    position: pose.position,
                                    left_turn_only: false,
                                    through_only: false,
                                    right_turn_only: false,
                                });
                            }
                        }
                    }
                }
                let (sign, conditional) = signal.compiled_sign()?;
                network.view.signals.push(SignalMarker3D {
                    signal_type: signal.signal_type.clone(),
                    junction_id: None,
                    approach: None,
                    approach_lanes,
                    mast: None,
                    stop_line: signal.stop_line,
                    sign,
                    conditional,
                    lane_indices,
                    references: Vec::new(),
                    road_s: signal.s,
                    id: signal.id.clone(),
                    name: signal.name.clone(),
                    position,
                    heading,
                    dynamic: signal.dynamic,
                    z_offset: mount_height,
                    signal_group,
                });
            }
        }
        for index in 0..network.view.signals.len() {
            let signal = &mut network.view.signals[index];
            if let Some(list) = references.remove(signal.id.as_str()) {
                signal.references = list;
            }
            let position = signal.position;
            network.include_bound(position);
        }
        if let Some((id, refs)) = references.first_key_value() {
            return Err(map_error(format!(
                "road {} references unknown signal {id}",
                refs[0].road_id
            )));
        }
        if !network.view.bounds_min.x.is_finite() {
            for road in &map.roads {
                for geometry in &road.geometries {
                    network.include_bound(road.eval_reference_line(geometry.s)?.position);
                }
                network.include_bound(road.eval_reference_line(road.length)?.position);
            }
            if !network.view.bounds_min.x.is_finite() {
                return Err(map_error("road network has no geometry"));
            }
        }

        cross_paths::compile(map, &roads, &mut network)?;
        network.sidewalk_links = sidewalk_links(map, &roads, &network.sidewalk_keys)?;
        let edges = lane_edges(map, &roads, &network.driving_lanes, &indices)?;
        for (from, to) in edges {
            network.driving_lanes[from].successors.push(to);
            network.driving_lanes[to].predecessors.push(from);
        }

        // For tapered lanes ending inside a multi-section road without an explicit link,
        // connect to the nearest same-side driving lane in the adjacent section so vehicles
        // merge smoothly instead of despawning mid-map.
        let mut merge_edges = Vec::new();
        for index in 0..network.driving_lanes.len() {
            let lane = &mut network.driving_lanes[index];
            if !lane.successors.is_empty() || lane.path.zero_width() {
                continue;
            }
            // An unlinked lane that fades out ends at the last drivable station.
            // Linking at the painted tip would route vehicles into the neighboring
            // lane before the topology recognizes them as merged.
            if lane
                .widths
                .last()
                .is_some_and(|width| *width < MIN_EXIT_WIDTH_M)
                && let Some(last_wide) = lane
                    .widths
                    .iter()
                    .rposition(|width| *width >= MIN_EXIT_WIDTH_M)
            {
                if last_wide > 0 {
                    lane.length = lane.stations[last_wide];
                    lane.stations.truncate(last_wide + 1);
                    lane.polyline.truncate(last_wide + 1);
                    lane.widths.truncate(last_wide + 1);
                    continue;
                }
                let excess = lane.widths[0] - MIN_EXIT_WIDTH_M;
                if excess > 0.0 {
                    let fraction = excess / (lane.widths[0] - lane.widths[1]);
                    let road_s = lane.road_s_start
                        + (lane.road_at(lane.stations[1]) - lane.road_s_start) * fraction;
                    lane.length = lane.lane_station(road_s)?;
                    lane.stations.truncate(2);
                    lane.stations[1] = lane.length;
                    lane.polyline[1] = lane
                        .path
                        .evaluate(
                            &network.axes[lane.path.axis],
                            road_s,
                            lane.road_s_direction > 0.,
                        )?
                        .position;
                    lane.widths[1] = MIN_EXIT_WIDTH_M;
                    lane.polyline.truncate(2);
                    lane.widths.truncate(2);
                    continue;
                }
            }
            let lane = &network.driving_lanes[index];
            let road = roads[lane.key.road_id.as_str()];
            let forward = lane.road_s_direction > 0.;
            let next_sec = if forward {
                (lane.key.section_index + 1 < road.lane_sections.len())
                    .then_some(lane.key.section_index + 1)
            } else {
                lane.key.section_index.checked_sub(1)
            };
            if let Some(sec_idx) = next_sec {
                let exit_pt = *lane.polyline.last().expect("non-empty polyline");
                let target_side = if lane.key.lane_id > 0 {
                    &road.lane_sections[sec_idx].left
                } else {
                    &road.lane_sections[sec_idx].right
                };
                if let Some((to_idx, dist)) = target_side
                    .iter()
                    .filter(|cand| {
                        cand.is_travel_lane()
                            && (!lane.bicycle_only
                                || matches!(cand.lane_type.as_str(), "biking" | "bicycle"))
                            && (lane.bicycle_only
                                || !matches!(cand.lane_type.as_str(), "biking" | "bicycle"))
                    })
                    .filter_map(|cand| {
                        let to_idx = *indices.get(&LaneKey {
                            opposite: cand.forward(road) != forward,
                            road_id: lane.key.road_id.clone(),
                            section_index: sec_idx,
                            lane_id: cand.id,
                        })?;
                        if network.driving_lanes[to_idx].path.zero_width() {
                            return None;
                        }
                        let entry_pt = network.driving_lanes[to_idx].polyline[0];
                        let dist = ((exit_pt.x - entry_pt.x).powi(2)
                            + (exit_pt.y - entry_pt.y).powi(2)
                            + (exit_pt.z - entry_pt.z).powi(2))
                        .sqrt();
                        Some((to_idx, dist))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    && dist <= 2.2
                {
                    merge_edges.push((index, to_idx));
                }
            }
        }
        for (from, to) in merge_edges {
            network.driving_lanes[from].successors.push(to);
            network.driving_lanes[to].predecessors.push(from);
        }

        network.bind_adjacent_lanes();
        // A single-route taper reserves the neighbouring path for the
        // surviving lane. The ending lane has no longitudinal exit.
        let mut internal_starts = BTreeSet::new();
        let mut shared_exits = BTreeSet::new();
        for road in &map.roads {
            let Some(section) = road.lane_sections.first() else {
                continue;
            };
            for side in [&section.left, &section.right] {
                let Some((i, t)) = side
                    .iter()
                    .enumerate()
                    .find_map(|(i, l)| l.taper.as_ref().map(|t| (i, t)))
                else {
                    continue;
                };
                if i == 0 {
                    continue;
                }
                let outer = &side[i];
                if t.mode == crate::road_layout::TaperMode::Shared {
                    // At a free tip both paths share one physical portal. Spawn
                    // on the inner path only and count one exit in reverse.
                    let tip_link = if t.tip == 0. {
                        &road.predecessor
                    } else {
                        &road.successor
                    };
                    if tip_link.is_none() {
                        let key = LaneKey {
                            opposite: false,
                            road_id: road.id.clone(),
                            section_index: 0,
                            lane_id: outer.id,
                        };
                        if let Some(&index) = indices.get(&key) {
                            if (t.tip > t.wide) == outer.forward(road) {
                                shared_exits.insert(index);
                            } else {
                                internal_starts.insert(index);
                            }
                        }
                    }
                    continue;
                }
                let inner = &side[i - 1];
                let (ending, through) = if t.mode == crate::road_layout::TaperMode::Inner {
                    (outer, inner)
                } else {
                    (inner, outer)
                };
                let wide_link = if t.wide == 0. {
                    &road.predecessor
                } else {
                    &road.successor
                };
                let link = wide_link
                    .as_ref()
                    .ok_or_else(|| map_error("Missing wide approach to lane transition"))?;
                let approach = |id| {
                    indices
                        .get(&LaneKey {
                            opposite: false,
                            road_id: link.element_id.clone(),
                            section_index: 0,
                            lane_id: id,
                        })
                        .copied()
                        .ok_or_else(|| map_error("Missing lane at transition"))
                };
                let source = approach(ending.id)?;
                if (t.tip > t.wide) == outer.forward(road) {
                    let target = approach(through.id)?;
                    let lane = &mut network.driving_lanes[source];
                    if !lane.successors.is_empty()
                        || ![lane.left_adjacent_lane, lane.right_adjacent_lane]
                            .contains(&Some(target))
                    {
                        return Err(map_error(
                            "Keep the merging lanes adjacent before the transition",
                        ));
                    }
                    lane.merge_into = Some(target);
                } else {
                    internal_starts.insert(source);
                }
            }
        }
        network.bind_signals(&roads, &junction_ids, &crossing_links)?;

        for lane in &mut network.driving_lanes {
            lane.predecessors.sort_unstable();
            lane.predecessors.dedup();
            lane.successors.sort_unstable();
            lane.successors.dedup();
            // Trimming the narrow tip of a taper may also trim speed changes.
            lane.speed_changes.retain(|&(at, _)| at < lane.length);
            lane.validate_speeds()?;
            if !lane.bicycle_only
                && !lane.path.zero_width()
                && lane.predecessors.is_empty()
                && !internal_starts.contains(&lane.index)
                && !lane.is_junction_lane
                && lane.length >= 4.0
            {
                // An exit with every incoming movement prohibited is still
                // inside the junction. It must not become a new spawn point.
                let road = roads[lane.key.road_id.as_str()];
                let (section, link) = if lane.road_s_direction > 0. {
                    (0, &road.predecessor)
                } else {
                    (road.lane_sections.len() - 1, &road.successor)
                };
                if lane.key.section_index != section
                    || !link
                        .as_ref()
                        .is_some_and(|l| l.element_type == LinkElementType::Junction)
                {
                    network.entry_lanes.push(lane.index);
                }
            }
            if lane.successors.is_empty()
                && lane.merge_into.is_none()
                && !shared_exits.contains(&lane.index)
            {
                network.exit_lanes.push(lane.index);
            }
        }
        // At a zero-width tip the centre of the pavement lies on the edge
        // of the adjacent lane. Placement and driving clients need the
        // same blended path as the simulation. Avoid duplicating all other
        // lane samples on the wire.
        for surface in &mut network.view.road_surfaces {
            if let Some(&i) = indices.get(&surface.key) {
                let lane = &network.driving_lanes[i];
                if lane.taper_lane == Some(lane.key.lane_id)
                    || (lane.road_s_direction > 0.) != (lane.key.lane_id < 0)
                {
                    surface.travel_path = Some(lane.polyline.clone());
                }
            }
        }
        // Keep the original left indication on the connector. Only the
        // entrance to its waiting area can follow a preceding through phase.
        for road in map.roads.iter().filter(|r| {
            r.junction_id.is_some()
                && r.objects.iter().any(|o| {
                    !o.invalidated
                        && o.name == crate::road_layout::LEFT_WAIT_LINE
                        && o.pavement == Some(crate::road_layout::PavementKind::StopLine)
                })
        }) {
            let Some(link) = network
                .driving_lanes
                .iter()
                .find(|l| l.key.road_id == road.id && l.is_junction_lane)
            else {
                continue;
            };
            let [source] = link.predecessors.as_slice() else {
                continue;
            };
            let (src, dst) = (*source, link.index);
            let entry = &network.driving_lanes[src];
            if !entry.left_turn_only
                || entry.successors != [dst]
                || entry.signal_junction_id.is_none()
            {
                continue;
            }
            let binding = (
                entry.signal_junction_id,
                entry.signal_group,
                entry.approach_direction,
            );
            network.driving_lanes[src].left_wait_entry = true;
            let turn = &mut network.driving_lanes[dst];
            (
                turn.signal_junction_id,
                turn.signal_group,
                turn.approach_direction,
            ) = binding;
            turn.left_turn_only = true;
        }
        network.compile_corners(map)?;
        network.view.place_signal_masts();
        network.compile_turn_permissions(map, &indices)?;
        network.compile_posted_access();

        network.validate_sidewalks()?;
        Ok(network)
    }

    /// Travel station is plan-view arc length from the directed lane entrance.
    /// Pose, signed XY curvature and width are independent of the mesh sampling interval.
    pub fn sample_lane_geometry(
        &self,
        lane_index: usize,
        s: f64,
    ) -> Result<CurveSample3D, CoreError> {
        let lane = self
            .driving_lanes
            .get(lane_index)
            .ok_or_else(|| parameter_error("lane_index", format!("unknown lane {lane_index}")))?;
        let road_s = lane.road_station(s)?;
        let axis = self
            .axes
            .get(lane.path.axis)
            .filter(|a| a.id == lane.key.road_id)
            .ok_or_else(|| map_error(format!("Missing road axis for lane {lane_index}")))?;
        lane.path.evaluate(axis, road_s, lane.road_s_direction > 0.)
    }

    pub fn sample_lane_pose(&self, lane_index: usize, s: f64) -> Result<Pose3, CoreError> {
        let sample = self.sample_lane_geometry(lane_index, s)?;
        Ok(Pose3 {
            position: sample.position,
            yaw: sample.heading,
            pitch: sample.pitch,
            roll: sample.roll,
        })
    }

    fn bind_adjacent_lanes(&mut self) {
        let mut sections = BTreeMap::<_, Vec<usize>>::new();
        for lane in &self.driving_lanes {
            if !lane.is_junction_lane && !lane.bicycle_only {
                sections
                    .entry((lane.key.road_id.clone(), lane.key.section_index))
                    .or_default()
                    .push(lane.index);
            }
        }
        for indices in sections.values() {
            for &source in indices {
                let lane = &self.driving_lanes[source];
                let mut adjacent = [None; 2];
                'candidate: for &target in indices {
                    let other = &self.driving_lanes[target];
                    if source == target
                        || lane.road_s_direction != other.road_s_direction
                        || (lane.road_at(lane.length) - other.road_at(other.length)).abs() > 0.01
                        || lane.polyline.len() != other.polyline.len()
                    {
                        continue;
                    }
                    let mut first_offset: Option<f64> = None;
                    let mut distance_sum = 0.0;
                    for index in 0..lane.polyline.len() - 1 {
                        let Some(a) = sample_segment_pose(&lane.polyline, index, 0.0) else {
                            continue 'candidate;
                        };
                        let Some(b) = sample_segment_pose(&other.polyline, index, 0.0) else {
                            continue 'candidate;
                        };
                        if (a.yaw - b.yaw).cos() < 0.978 {
                            continue 'candidate;
                        }
                        let (sin, cos) = a.yaw.sin_cos();
                        // With linear centerline samples, the extrema of separation
                        // along this segment occur at its two endpoints.
                        for point in [index, index + 1] {
                            let a = lane.polyline[point];
                            let b = other.polyline[point];
                            let (dx, dy) = (b.x - a.x, b.y - a.y);
                            let lateral = dy * cos - dx * sin;
                            let spacing = (lane.widths[point] + other.widths[point]) * 0.5;
                            if (a.z - b.z).abs() > 0.75
                                || (dx * cos + dy * sin).abs() > 0.8
                                || lateral.abs() < 2.1_f64.max(0.75 * spacing)
                                || lateral.abs() > 5.5_f64.min(1.25 * spacing)
                                || first_offset
                                    .is_some_and(|first| first.signum() != lateral.signum())
                            {
                                continue 'candidate;
                            }
                            first_offset.get_or_insert(lateral);
                            distance_sum += lateral.abs();
                        }
                    }
                    let side = usize::from(first_offset.is_some_and(|offset| offset < 0.0));
                    if adjacent[side].is_none_or(|(_, best)| distance_sum < best) {
                        adjacent[side] = Some((target, distance_sum));
                    }
                }
                let lane = &mut self.driving_lanes[source];
                lane.left_adjacent_lane = adjacent[0].map(|(index, _)| index);
                lane.right_adjacent_lane = adjacent[1].map(|(index, _)| index);
            }
        }
    }

    pub(crate) fn include_bound(&mut self, point: Vec3) {
        let min = self.view.bounds_min;
        let max = self.view.bounds_max;
        self.view.bounds_min =
            Vec3::new(min.x.min(point.x), min.y.min(point.y), min.z.min(point.z));
        self.view.bounds_max =
            Vec3::new(max.x.max(point.x), max.y.max(point.y), max.z.max(point.z));
    }
}

pub(crate) fn sample_segment_pose(points: &[Vec3], index: usize, fraction: f64) -> Option<Pose3> {
    let a = points[index];
    let b = points[index + 1];
    let position = blend_point(a, b, fraction);
    if ![position.x, position.y, position.z]
        .into_iter()
        .all(f64::is_finite)
    {
        return None;
    }
    let segment = unit_segment_direction(a, b)?;
    let mut start_tangent = segment;
    let mut end_tangent = segment;
    if index > 0 {
        let previous = unit_segment_direction(points[index - 1], a)?;
        start_tangent = vertex_direction(previous, segment);
    }
    if let Some(&next) = points.get(index + 2) {
        end_tangent = vertex_direction(segment, unit_segment_direction(b, next)?);
    }
    let yaw_a = start_tangent.y.atan2(start_tangent.x);
    let yaw_b = end_tangent.y.atan2(end_tangent.x);
    let pitch = |tangent: Vec3| -tangent.z.atan2(tangent.x.hypot(tangent.y));
    let pitch_a = pitch(start_tangent);
    Some(Pose3 {
        position,
        yaw: normalize_angle(yaw_a + fraction * normalize_angle(yaw_b - yaw_a)),
        pitch: pitch_a + fraction * (pitch(end_tangent) - pitch_a),
        roll: 0.0,
    })
}

pub(crate) fn blend_point(a: Vec3, b: Vec3, fraction: f64) -> Vec3 {
    let blend = |start: f64, end: f64| start * (1.0 - fraction) + end * fraction;
    Vec3::new(blend(a.x, b.x), blend(a.y, b.y), blend(a.z, b.z))
}

fn unit_segment_direction(from: Vec3, to: Vec3) -> Option<Vec3> {
    let x = to.x - from.x;
    let y = to.y - from.y;
    let z = to.z - from.z;
    let scale = x.abs().max(y.abs()).max(z.abs());
    if scale == 0.0 || ![x, y, z].into_iter().all(f64::is_finite) {
        return None;
    }
    let (x, y, z) = (x / scale, y / scale, z / scale);
    let norm = x.hypot(y).hypot(z);
    Some(Vec3::new(x / norm, y / norm, z / norm))
}

fn vertex_direction(incoming: Vec3, outgoing: Vec3) -> Vec3 {
    let sum = Vec3::new(
        incoming.x + outgoing.x,
        incoming.y + outgoing.y,
        incoming.z + outgoing.z,
    );
    if sum.x.hypot(sum.y).hypot(sum.z) <= 1e-12 {
        outgoing
    } else {
        // Yaw and pitch depend only on direction, so the sum need not be rescaled.
        sum
    }
}

pub(crate) fn signal_group_for_direction(x: f64, y: f64) -> SignalGroup {
    // At a diagonal, rounding of sampled lane endpoints can flip the dominant
    // axis. Split the two diagonals by slope, keeping opposite headings together.
    let delta = x.abs() - y.abs();
    let east_west = if delta.abs() <= 1e-9 * x.abs().max(y.abs()) {
        x.is_sign_positive() == y.is_sign_positive()
    } else {
        delta > 0.0
    };
    if east_west {
        SignalGroup::EastWest
    } else {
        SignalGroup::NorthSouth
    }
}

pub(crate) fn positive_parameter(field: &str, value: f64) -> Result<(), CoreError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(parameter_error(field, "must be finite and positive"));
    }
    Ok(())
}

pub(crate) fn validate_speed_limit(value: f64) -> Result<(), CoreError> {
    if !value.is_finite() || value < 0.0 {
        return Err(parameter_error(
            "speed_limit",
            "must be finite and nonnegative",
        ));
    }
    Ok(())
}

fn road_marker(
    road: &RoadSpec,
    s: f64,
    t: f64,
    z: f64,
    yaw: f64,
) -> Result<(Vec3, f64), CoreError> {
    let reference = road.eval_reference_line(s)?;
    let (lateral, rise) = road.surface_offset(s, t, reference.roll)?;
    let position = Vec3::new(
        reference.position.x - reference.heading.sin() * lateral,
        reference.position.y + reference.heading.cos() * lateral,
        reference.position.z + rise + z,
    );
    let heading = reference.heading + yaw;
    if ![position.x, position.y, position.z, heading]
        .into_iter()
        .all(f64::is_finite)
    {
        return Err(map_error(format!(
            "road {} has a non-finite marker at s={s}",
            road.id
        )));
    }
    Ok((position, normalize_angle(heading)))
}

// Merge in increasing reference s. A lane override lasts until the end
// of its lane section, including across later road type changes.
fn speed_profile(
    road: &RoadSpec,
    lane: &LaneSpec,
    start: f64,
    end: f64,
    forward: bool,
    distances: &LaneDistances,
) -> Result<(f64, Vec<(f64, f64)>), CoreError> {
    let base = |t: &RoadType| match t.speed {
        Some(RoadSpeed::LimitMps(v)) => Ok(v),
        None | Some(RoadSpeed::Undefined) => Ok(DEFAULT_SPEED_LIMIT_MPS),
        Some(RoadSpeed::Unlimited) => Err(map_error(format!(
            "road {} at s={} has no speed limit, an unrestricted cruise policy is required",
            road.id, t.s
        ))),
    };
    let until = lane
        .speeds
        .first()
        .map_or(end - start, |rule| rule.s_offset);
    let mut limit = DEFAULT_SPEED_LIMIT_MPS;
    let mut changes = Vec::new();
    if until > 0. {
        let first = road.types.partition_point(|t| t.s <= start);
        if first > 0 {
            limit = base(&road.types[first - 1])?;
        }
        for rule in &road.types[first..] {
            if rule.s >= end || rule.s - start >= until {
                break;
            }
            changes.push((rule.s - start, base(rule)?));
        }
    }
    for rule in &lane.speeds {
        if rule.s_offset >= end - start {
            return Err(map_error(format!(
                "road {} lane {} speed offset {} outside section at {start}",
                road.id, lane.id, rule.s_offset
            )));
        }
        if rule.s_offset == 0. {
            limit = rule.mps;
        } else {
            changes.push((rule.s_offset, rule.mps));
        }
    }
    for (at, _) in &mut changes {
        *at = distances.lane_s(start + *at, forward);
    }
    if !forward {
        for (_, next) in &mut changes {
            std::mem::swap(&mut limit, next);
        }
        changes.reverse();
    }
    Ok((limit, changes))
}

fn section_at(road: &RoadSpec, contact: ContactPoint) -> usize {
    match contact {
        ContactPoint::Start => 0,
        ContactPoint::End => road.lane_sections.len() - 1,
    }
}

fn lane_at(road: &RoadSpec, section: usize, lane_id: i32) -> Result<&LaneSpec, CoreError> {
    let lanes = &road.lane_sections[section];
    let side = if lane_id > 0 {
        &lanes.left
    } else {
        &lanes.right
    };
    side.iter().find(|lane| lane.id == lane_id).ok_or_else(|| {
        map_error(format!(
            "road {} section {section} has no lane {lane_id}",
            road.id
        ))
    })
}

fn linked_section<'a>(
    roads: &BTreeMap<&str, &'a RoadSpec>,
    road: &'a RoadSpec,
    section: usize,
    at_end: bool,
    link: Option<&RoadLinkTarget>,
) -> Result<Option<(&'a RoadSpec, usize, ContactPoint)>, CoreError> {
    if at_end && section + 1 < road.lane_sections.len() {
        return Ok(Some((road, section + 1, ContactPoint::Start)));
    }
    if !at_end && section > 0 {
        return Ok(Some((road, section - 1, ContactPoint::End)));
    }
    let Some(link) = link.filter(|l| l.element_type == LinkElementType::Road) else {
        return Ok(None);
    };
    let target = roads[link.element_id.as_str()];
    let contact = link.contact_point.ok_or_else(|| {
        map_error(format!(
            "road link from {} to {} lacks contactPoint",
            road.id, target.id
        ))
    })?;
    Ok(Some((target, section_at(target, contact), contact)))
}

fn sidewalk_links(
    map: &RoadLayout,
    roads: &BTreeMap<&str, &RoadSpec>,
    keys: &[LaneKey],
) -> Result<Vec<[super::SidewalkEnd; 2]>, CoreError> {
    let indices: BTreeMap<_, _> = keys.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let endpoint = |road: &RoadSpec, section_index, lane_id, at_end| {
        let key = LaneKey {
            opposite: false,
            road_id: road.id.clone(),
            section_index,
            lane_id,
        };
        let forward = lane_at(road, section_index, lane_id).ok()?.forward(road);
        indices.get(&key).map(|&path| super::SidewalkEnd {
            path,
            at_end: at_end == forward,
        })
    };
    let mut links = BTreeSet::new();
    let mut join = |a, b| {
        let mut edge = [a, b];
        edge.sort();
        links.insert(edge);
    };
    for (path, key) in keys.iter().enumerate() {
        let road = roads[key.road_id.as_str()];
        let lane = lane_at(road, key.section_index, key.lane_id)?;
        for (end, id, link) in [
            (false, &lane.predecessors.permanent, &road.predecessor),
            (true, &lane.successors.permanent, &road.successor),
        ]
        .into_iter()
        .flat_map(|(end, ids, road)| ids.iter().map(move |&id| (end, id, road)))
        {
            let Some((other, section, contact)) =
                linked_section(roads, road, key.section_index, end, link.as_ref())?
            else {
                continue;
            };
            if let Some(target) = endpoint(other, section, id, contact == ContactPoint::End) {
                join(
                    super::SidewalkEnd {
                        path,
                        at_end: end == lane.forward(road),
                    },
                    target,
                );
            } else if id != 0 {
                lane_at(other, section, id)?;
            }
        }
    }
    // A bidirectional sidewalk can enter a junction from either end of a road.
    // Prefer the connecting road's explicit back link, then the junction reference.
    for junction in &map.junctions {
        for c in &junction.connections {
            let (Some(&from), Some(&to)) = (
                roads.get(c.incoming_road.as_str()),
                roads.get(c.connecting_road.as_str()),
            ) else {
                return Err(map_error(format!(
                    "unknown road in junction {} connection {}",
                    junction.id, c.id
                )));
            };
            let entry = section_at(to, c.contact_point);
            for link in &c.lane_links {
                let Some(b) = endpoint(to, entry, link.to, c.contact_point == ContactPoint::End)
                else {
                    continue;
                };
                let back = match c.contact_point {
                    ContactPoint::Start => &to.predecessor,
                    ContactPoint::End => &to.successor,
                };
                let references = |l: &Option<RoadLinkTarget>| {
                    l.as_ref().is_some_and(|l| {
                        l.element_type == LinkElementType::Junction && l.element_id == junction.id
                    })
                };
                let contact = back
                    .as_ref()
                    .filter(|l| l.element_type == LinkElementType::Road && l.element_id == from.id)
                    .and_then(|l| l.contact_point)
                    .or_else(|| {
                        match (references(&from.predecessor), references(&from.successor)) {
                            (true, false) => Some(ContactPoint::Start),
                            (false, true) => Some(ContactPoint::End),
                            _ => None,
                        }
                    })
                    .ok_or_else(|| {
                        map_error(format!(
                            "ambiguous sidewalk endpoint on road {} at junction {}",
                            from.id, junction.id
                        ))
                    })?;
                let a = endpoint(
                    from,
                    section_at(from, contact),
                    link.from,
                    contact == ContactPoint::End,
                )
                .ok_or_else(|| {
                    map_error(format!(
                        "missing sidewalk on road {} lane {} at junction {}",
                        from.id, link.from, junction.id
                    ))
                })?;
                join(a, b);
            }
        }
    }
    Ok(links.into_iter().collect())
}

/// Returns `true` when two vertical intervals `[z_a, z_a + h_a]` and `[z_b, z_b + h_b]`
/// do not overlap (e.g., overpass vs tunnel separated in Z).
pub fn are_vertically_separated(z_a: f64, height_a: f64, z_b: f64, height_b: f64) -> bool {
    (z_a + height_a) < z_b || (z_b + height_b) < z_a
}

/// Share the same continuous curvature evaluations between motor traffic and cyclists.
/// A two-vertex lane proxy can still represent a complete bend.
pub(crate) fn curve_speed_limits(
    network: &RoadNetwork,
    lane: &DirectedLane,
) -> Result<(Vec<f64>, Vec<f64>), CoreError> {
    let intervals = lane.polyline.len() - 1;
    let mut cars = Vec::with_capacity(intervals + 1);
    let mut bikes = Vec::with_capacity(intervals + 1);
    for index in 0..=intervals {
        let s = lane.length * (index as f64 / intervals as f64);
        let curvature = network.sample_lane_geometry(lane.index, s)?.curvature.abs();
        let limit = |accel: f64| {
            if curvature > 1e-6 {
                (accel / curvature).sqrt()
            } else {
                f64::INFINITY
            }
        };
        cars.push(limit(COMFORT_LATERAL_ACCEL));
        bikes.push(limit(1.2));
    }
    Ok((cars, bikes))
}

/// Speed attainable now while still reaching a downstream constraint.
/// Advance the braking point, never the physical location of the sign.
#[derive(Clone, Copy)]
pub(crate) struct SpeedEnvelope {
    pub decel: f64,
    pub reserve_m: f64,
    pub range_m: f64,
}

impl SpeedEnvelope {
    pub fn constant(decel: f64) -> Self {
        Self {
            decel,
            reserve_m: 0.,
            range_m: CURVE_LOOKAHEAD_M,
        }
    }

    pub fn approaching(self, target: f64, distance: f64) -> f64 {
        (target * target + 2. * self.decel * (distance - self.reserve_m).max(0.)).sqrt()
    }
}

pub(crate) fn curve_approach_speed(
    lane: &DirectedLane,
    limits: &[f64],
    station: f64,
    offset: f64,
) -> f64 {
    curve_approach_speed_with_decel(lane, limits, station, offset, CURVE_APPROACH_DECEL)
}

pub(crate) fn curve_approach_speed_with_decel(
    lane: &DirectedLane,
    limits: &[f64],
    station: f64,
    offset: f64,
    decel: f64,
) -> f64 {
    curve_envelope(
        lane,
        limits,
        station,
        offset,
        SpeedEnvelope::constant(decel),
    )
}

pub(crate) fn curve_envelope(
    lane: &DirectedLane,
    limits: &[f64],
    station: f64,
    offset: f64,
    profile: SpeedEnvelope,
) -> f64 {
    let spacing = lane.length / (limits.len() - 1) as f64;
    let start = ((station / spacing) as usize).min(limits.len() - 1);
    let mut target = f64::INFINITY;
    for (index, &limit) in limits.iter().enumerate().skip(start) {
        let distance = offset + (index as f64 * spacing - station).max(0.0);
        if distance > profile.range_m {
            break;
        }
        target = target.min(profile.approaching(limit, distance));
    }
    target
}

/// Returns true only for dynamic vehicle intersection traffic lights, excluding
/// flashing warning beacons (`1000008`), pedestrian/auxiliary signals (`1000002`,
/// `1000007`, `1000011`, `1000013`), and single-light warning fixtures.
fn is_vehicle_traffic_light(signal: &SignalSpec) -> bool {
    if signal.invalidated
        || !signal.dynamic
        || !signal.details.message_boards.is_empty()
        || !signal.details.boards.is_empty()
        || (!signal.details.rules.is_empty() && !signal.details.rules.iter().any(|rule|
            matches!(rule,crate::road_layout::SignRule::Priority{class:Some(c)} if c=="trafficLight")
        ))
    {
        return false;
    }
    let kind = signal.signal_type.trim();
    !matches!(
        kind,
        "1000002"
            | "1000007"
            | "1000008"
            | "1000011"
            | "1000013"
            | "1000014"
            | "1000015"
            | "1000016"
    )
}

// Numeric codes follow the German catalog, also used by the bundled countryless maps.
impl SignalSpec {
    /// Import diagnostics and live rules must agree on which faces can be applied.
    pub(crate) fn compiled_sign(
        &self,
    ) -> Result<(Option<TrafficSign>, Option<super::ConditionalSign>), CoreError> {
        let sign = traffic_sign(self)?;
        if !self.dynamic && self.details.rules.len() > 1 {
            let conditional =
                sign.and_then(|s| super::ConditionalSign::compile(s, &self.details.rules[1..]));
            Ok((None, conditional))
        } else {
            Ok((sign, None))
        }
    }
}

fn traffic_sign(signal: &SignalSpec) -> Result<Option<TrafficSign>, CoreError> {
    use crate::road_layout::SignRule;
    if !signal.dynamic && !signal.details.rules.is_empty() {
        // The remaining elements must all qualify this rule.
        return match &signal.details.rules[..1] {
            [SignRule::Speed { class: Some(c), .. }] if c == "maximumEnd" => {
                Ok(Some(TrafficSign::EndSpeedLimit))
            }
            [SignRule::Priority { class: Some(c) }] if c == "stop" => Ok(Some(TrafficSign::Stop)),
            [SignRule::Priority { class: Some(c) }] if c == "yield" => Ok(Some(TrafficSign::Yield)),
            [
                SignRule::Speed {
                    class: Some(c),
                    value,
                    unit,
                },
            ] if c == "maximum" => speed_sign(
                &signal.id,
                value.or(signal.value),
                unit.as_deref().or(signal.unit.as_deref()),
            )
            .map(Some),
            _ => Ok(None),
        };
    }
    if !matches!(
        signal.country.to_ascii_uppercase().as_str(),
        "" | "DE" | "DEU" | "OPENDRIVE"
    ) {
        return Ok(None);
    }
    if signal.dynamic {
        return Ok((signal.signal_type == "1000008").then_some(TrafficSign::FlashingYellow));
    }
    Ok(match signal.signal_type.as_str() {
        "267" => Some(TrafficSign::NoEntry),
        "209-30" => Some(TrafficSign::StraightOnly),
        "222" => Some(TrafficSign::KeepRight),
        "237" => Some(TrafficSign::CyclePath),
        "350" => Some(TrafficSign::PedestrianCrossing),
        "283" => Some(TrafficSign::NoStopping),
        "286" => Some(TrafficSign::NoParking),
        "314" => Some(TrafficSign::Parking),
        "205" => Some(TrafficSign::Yield),
        "206" => Some(TrafficSign::Stop),
        "278" => Some(TrafficSign::EndSpeedLimit),
        "274" => Some(speed_sign(
            &signal.id,
            signal.value,
            signal.unit.as_deref(),
        )?),
        _ => None,
    })
}

fn speed_sign(id: &str, value: Option<f64>, unit: Option<&str>) -> Result<TrafficSign, CoreError> {
    let value = value
        .filter(|v| v.is_finite() && *v > 0.)
        .ok_or_else(|| map_error(format!("signal {id} needs a positive speed")))?;
    let mps = match unit {
        Some("km/h") => value / 3.6,
        Some("mph") => value * 0.44704,
        Some("m/s") => value,
        _ => {
            return Err(map_error(format!(
                "signal {id} needs a supported speed unit"
            )));
        }
    };
    Ok(TrafficSign::SpeedLimit { mps })
}
