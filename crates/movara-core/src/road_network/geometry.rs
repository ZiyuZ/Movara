//! Road topology, pose sampling, and the curvature-based speed envelope.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use crate::conflict_graph::ConflictGraph;
use crate::error::CoreError;
use crate::math::{Pose3, Vec3, normalize_angle};
use crate::road_layout::{
    ContactPoint, CurveSample3D, LaneDistances, LanePath, LaneSpec, LinkElementType, RoadAxis,
    RoadLayout, RoadLinkTarget, RoadSpec, RoadSpeed, RoadType, SignalSpec, checked_station,
    map_error, parameter_error, travels_forward,
};
use crate::signal::SignalGroup;
use crate::signal_control::ApproachDirection;

use super::{
    Crosswalk3D, DirectedLane, LaneKey, RoadNetwork, SignalMarker3D, SignalizedJunction,
    TrafficSign,
};

pub const DEFAULT_SPEED_LIMIT_MPS: f64 = 13.89;
const COMFORT_LATERAL_ACCEL: f64 = 2.4;
const CURVE_APPROACH_DECEL: f64 = 1.5;
pub(super) const CURVE_LOOKAHEAD_M: f64 = 60.0;
const MIN_EXIT_WIDTH_M: f64 = 2.0;
const TURN_MIN_ANGLE_RAD: f64 = 25.0 * PI / 180.0;

impl RoadNetwork {
    /// Build a runtime [`RoadNetwork`] from a parametric [`RoadLayout`].
    ///
    /// - `sample_step_m`: target longitudinal sampling interval (must be finite and `> 0`, e.g. `2.0`).
    /// - Resolves lane-section internal links, road-to-road links (`start`/`end`), and junction
    ///   `<connection><laneLink>` topology.
    pub fn from_layout(map: &RoadLayout, sample_step_m: f64) -> Result<Self, CoreError> {
        positive_parameter("sample_step_m", sample_step_m)?;
        map.validate_parameters()?;
        let mut roads = BTreeMap::new();
        let mut junction_ids = BTreeMap::new();
        for road in &map.roads {
            if road.auto_junctions
                || road
                    .lane_sections
                    .iter()
                    .flat_map(|s| s.left.iter().chain(&s.right))
                    .any(|l| {
                        !l.width_controls.is_empty() || l.seam_width.is_some() || l.tapers.len() > 1
                    })
            {
                return Err(map_error(format!(
                    "Resolve street {} in the scene compiler before building the network",
                    road.id
                )));
            }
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
                .insert(junction.id.as_str(), junction.signal_heading)
                .is_some()
            {
                return Err(map_error(format!("duplicate junction ID {}", junction.id)));
            }
        }
        let mut network = Self {
            name: map.name.clone(),
            bounds_min: Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY),
            bounds_max: Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
            driving_lanes: Vec::new(),
            restricted_turns: Default::default(),
            axes: map.roads.iter().map(RoadAxis::from).collect(),
            road_surfaces: Vec::new(),
            road_markings: Vec::new(),
            entry_lanes: Vec::new(),
            exit_lanes: Vec::new(),
            sidewalks: Vec::new(),
            sidewalk_keys: Vec::new(),
            sidewalk_links: Vec::new(),
            sidewalk_widths: Vec::new(),
            crosswalks: Vec::new(),
            pavement_marks: Vec::new(),
            signals: Vec::new(),
            signalized_junctions: Vec::new(),
            junction_centers: BTreeMap::new(),
            conflict_graph: ConflictGraph::default(),
        };
        let mut indices = BTreeMap::new();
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
                    lanes.iter().find(|l| !l.tapers.is_empty()).map(|l| l.id)
                };
                let left = taper_lane(&section.left);
                let right = taper_lane(&section.right);
                if left.is_some() || right.is_some() {
                    intervals = intervals.max(24.);
                }
                if !road.active_shifts().is_empty() {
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
                    let driving = is_travel_lane(lane);
                    if !driving && lane.lane_type != "sidewalk" {
                        continue;
                    }
                    let forward = travels_forward(road, lane.id);
                    let path = LanePath::compile(road, road_index, section_index, lane.id)?;
                    let mut polyline = Vec::new();
                    let mut widths = Vec::new();
                    let mut stations = Vec::new();
                    polyline
                        .try_reserve_exact(steps + 1)
                        .map_err(|err| parameter_error("sample_step_m", err.to_string()))?;
                    if driving {
                        widths
                            .try_reserve_exact(steps + 1)
                            .map_err(|err| parameter_error("sample_step_m", err.to_string()))?;
                    }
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
                        if driving {
                            widths.push(sample.width);
                            stations.push(s);
                        }
                    }
                    if driving {
                        let key = LaneKey {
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
                        network.driving_lanes.push(DirectedLane {
                            path,
                            index,
                            key,
                            is_junction_lane: road.junction_id.is_some(),
                            taper_lane: (if lane.id > 0 { left } else { right })
                                .filter(|id| id.abs_diff(lane.id) <= 1),
                            junction_id: None,
                            bicycle_only: matches!(lane.lane_type.as_str(), "biking" | "bicycle"),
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
                            right_turn_only: false,
                        });
                    } else {
                        network.sidewalk_keys.push(LaneKey {
                            road_id: road.id.clone(),
                            section_index,
                            lane_id: lane.id,
                        });
                        network.sidewalks.push(polyline);
                        network.sidewalk_widths.push(min_width);
                    }
                }
            }
            for object in &road.objects {
                if let Some(kind) = object.pavement {
                    let (center, heading) =
                        road_marker(road, object.s, object.t, object.z_offset, object.hdg)?;
                    let mut lane_index = None;
                    if !matches!(
                        kind,
                        crate::road_layout::PavementKind::StopLine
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
                    network.pavement_marks.push(super::PavementMark {
                        kind,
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
                .filter(|object| object.object_type == "crosswalk")
            {
                positive_parameter("crosswalk.length", object.length)?;
                positive_parameter("crosswalk.width", object.width)?;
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
                network.crosswalks.push(Crosswalk3D {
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
                            || orientation == if travels_forward(road, id) { "+" } else { "-" }
                    })
                    .map(|lane| lane.index)
                    .collect::<Vec<_>>()
            };
            for reference in &road.signal_references {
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
            for signal in &road.signals {
                let offset = signal.h_offset + if signal.orientation == "-" { PI } else { 0.0 };
                let (position, heading) =
                    road_marker(road, signal.s, signal.t, signal.z_offset, offset)?;
                let signal_group = is_vehicle_traffic_light(signal).then(|| {
                    let (sin, cos) = heading.sin_cos();
                    signal_group_for_direction(cos, sin)
                });
                let lane_indices = signal_lanes(signal.s, &signal.orientation, &signal.validity);
                network.signals.push(SignalMarker3D {
                    stop_line: signal.stop_line,
                    sign: traffic_sign(signal)?,
                    lane_indices,
                    references: Vec::new(),
                    road_s: signal.s,
                    id: signal.id.clone(),
                    name: signal.name.clone(),
                    position,
                    heading,
                    dynamic: signal.dynamic,
                    z_offset: signal.z_offset,
                    signal_group,
                });
            }
        }
        for index in 0..network.signals.len() {
            let signal = &mut network.signals[index];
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
        if !network.bounds_min.x.is_finite() {
            for road in &map.roads {
                for geometry in &road.geometries {
                    network.include_bound(road.eval_reference_line(geometry.s)?.position);
                }
                network.include_bound(road.eval_reference_line(road.length)?.position);
            }
            if !network.bounds_min.x.is_finite() {
                return Err(map_error("road network has no geometry"));
            }
        }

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
            let forward = travels_forward(road, lane.key.lane_id);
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
                        is_travel_lane(cand)
                            && (!lane.bicycle_only
                                || matches!(cand.lane_type.as_str(), "biking" | "bicycle"))
                            && (lane.bicycle_only
                                || !matches!(cand.lane_type.as_str(), "biking" | "bicycle"))
                    })
                    .filter_map(|cand| {
                        let to_idx = *indices.get(&LaneKey {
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
                    .find_map(|(i, l)| l.tapers.first().map(|t| (i, t)))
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
                            road_id: road.id.clone(),
                            section_index: 0,
                            lane_id: outer.id,
                        };
                        if let Some(&index) = indices.get(&key) {
                            if (t.tip > t.wide) == travels_forward(road, outer.id) {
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
                            road_id: link.element_id.clone(),
                            section_index: 0,
                            lane_id: id,
                        })
                        .copied()
                        .ok_or_else(|| map_error("Missing lane at transition"))
                };
                let source = approach(ending.id)?;
                if (t.tip > t.wide) == travels_forward(road, outer.id) {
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
        network.bind_signals(&roads, &junction_ids);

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
                let (section, link) = if travels_forward(road, lane.key.lane_id) {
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
        network.compile_turn_permissions(map, &indices)?;
        network.conflict_graph = ConflictGraph::build(&network.driving_lanes);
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

    fn bind_signals(&mut self, roads: &BTreeMap<&str, &RoadSpec>, headings: &BTreeMap<&str, f64>) {
        let source_ids: Vec<_> = headings.keys().copied().collect();
        let mut used = BTreeSet::new();
        let mut ids = BTreeMap::new();
        let mut next_id = 0;
        for &id in &source_ids {
            if let Ok(number) = id.parse::<u64>()
                && used.insert(number)
            {
                ids.insert(id, number);
            }
        }
        let mut allocate = || {
            while !used.insert(next_id) {
                next_id += 1;
            }
            next_id
        };
        for id in source_ids {
            ids.entry(id).or_insert_with(&mut allocate);
        }
        let junction_for = |key: &LaneKey| {
            roads[key.road_id.as_str()]
                .junction_id
                .as_deref()
                .and_then(|id| ids.get(id))
                .copied()
        };
        for surface in &mut self.road_surfaces {
            surface.junction_id = junction_for(&surface.key);
        }
        let mut centers = BTreeMap::<u64, (Vec3, usize)>::new();
        for lane in &mut self.driving_lanes {
            if let Some(id) = junction_for(&lane.key) {
                lane.junction_id = Some(id);
                let center = lane.polyline[lane.polyline.len() / 2];
                let (sum, count) = centers.entry(id).or_insert((Vec3::ZERO, 0));
                *sum = Vec3::new(sum.x + center.x, sum.y + center.y, sum.z + center.z);
                *count += 1;
            }
        }
        self.junction_centers = centers
            .into_iter()
            .map(|(id, (sum, count))| {
                let n = count as f64;
                (id, Vec3::new(sum.x / n, sum.y / n, sum.z / n))
            })
            .collect();
        let mut signalized: BTreeSet<_> = roads
            .values()
            .filter(|road| road.signals.iter().any(is_vehicle_traffic_light))
            .filter_map(|road| road.junction_id.as_deref())
            .collect();

        let lanes = &mut self.driving_lanes;
        let mut exits = Vec::with_capacity(lanes.len());
        for lane in lanes.iter() {
            let road = roads[lane.key.road_id.as_str()];
            let forward = travels_forward(road, lane.key.lane_id);
            let terminal_section = if forward {
                road.lane_sections.len() - 1
            } else {
                0
            };
            let at_road_exit = lane.key.section_index == terminal_section && !lane.is_junction_lane;
            let link = if forward {
                &road.successor
            } else {
                &road.predecessor
            };
            let junction = at_road_exit
                .then(|| {
                    lane.successors
                        .iter()
                        .filter_map(|&next| {
                            roads[lanes[next].key.road_id.as_str()]
                                .junction_id
                                .as_deref()
                        })
                        .next()
                        .or_else(|| {
                            link.as_ref()
                                .filter(|link| link.element_type == LinkElementType::Junction)
                                .map(|link| link.element_id.as_str())
                        })
                })
                .flatten();
            let has_signal = at_road_exit
                && road.signals.iter().any(|signal| {
                    is_vehicle_traffic_light(signal)
                        && (signal.orientation == "none"
                            || if forward {
                                signal.orientation == "+"
                            } else {
                                signal.orientation == "-"
                            })
                        && if forward {
                            signal.s >= road.length / 2.0
                        } else {
                            signal.s <= road.length / 2.0
                        }
                });
            if has_signal && let Some(id) = junction {
                signalized.insert(id);
            }
            exits.push((junction, has_signal));
        }

        // Signals without a junction link are grouped by nearby approach ends on the same level.
        let mut standalone: Vec<(u64, Vec3)> = Vec::new();
        let mut groups = BTreeMap::new();
        for (lane, (junction, has_signal)) in lanes.iter_mut().zip(exits) {
            let [.., previous, end] = lane.polyline.as_slice() else {
                unreachable!("a sampled lane has at least two points");
            };
            let id = if let Some(id) = junction.filter(|id| signalized.contains(id)) {
                ids[id]
            } else if has_signal {
                if let Some(&(id, _)) = standalone.iter().find(|(_, center)| {
                    (center.x - end.x).hypot(center.y - end.y) <= 20.0
                        && (center.z - end.z).abs() <= 2.0
                }) {
                    id
                } else {
                    let id = allocate();
                    standalone.push((id, *end));
                    id
                }
            } else {
                continue;
            };
            let signal_heading = junction.map_or(0., |j| headings[j]);
            let (s, c) = signal_heading.sin_cos();
            let (x, y) = (end.x - previous.x, end.y - previous.y);
            let (dx, dy) = (x * c + y * s, y * c - x * s);
            let direction = signal_group_for_direction(dx, dy);
            lane.signal_group = Some(direction);
            lane.signal_junction_id = Some(id);
            lane.approach_direction = Some(approach_for_direction(dx, dy));
            let entry = groups.entry(id).or_insert_with(|| SignalizedJunction {
                junction_id: id,
                signal_heading,
                center: Vec3::default(),
                ns_entrances: Vec::new(),
                ew_entrances: Vec::new(),
                ns_left_entrances: Vec::new(),
                ew_left_entrances: Vec::new(),
                downstream: Default::default(),
                through_downstream: Default::default(),
                left_downstream: Default::default(),
                approach_downstream: Default::default(),
            });
            let entrances = match direction {
                SignalGroup::NorthSouth => &mut entry.ns_entrances,
                SignalGroup::EastWest => &mut entry.ew_entrances,
            };
            entrances.push(lane.index);
            entry.center.x += end.x;
            entry.center.y += end.y;
            entry.center.z += end.z;
        }
        for light in &mut self.signals {
            if light.signal_group.is_some()
                && let Some(lane) = light.lane_indices.first().map(|&i| &lanes[i])
                && let Some(id) = lane.signal_junction_id
                && groups[&id].signal_heading != 0.
            {
                light.signal_group = lane.signal_group;
            }
        }
        let mut turn_flags = vec![(false, false); lanes.len()];
        for (index, flags) in turn_flags.iter_mut().enumerate() {
            if lanes[index].signal_junction_id.is_some() {
                *flags = classify_turn_only_entrance(lanes, index);
            }
        }
        for (lane, &(is_left, is_right)) in lanes.iter_mut().zip(&turn_flags) {
            lane.left_turn_only = is_left;
            lane.right_turn_only = is_right;
        }
        self.signalized_junctions = groups
            .into_values()
            .map(|mut junction| {
                let count = junction.ns_entrances.len() + junction.ew_entrances.len();
                junction.center.x /= count as f64;
                junction.center.y /= count as f64;
                junction.center.z /= count as f64;
                junction.ns_left_entrances = junction
                    .ns_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| lanes[lane].left_turn_only)
                    .collect();
                junction.ew_left_entrances = junction
                    .ew_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| lanes[lane].left_turn_only)
                    .collect();
                let ns_through: Vec<_> = junction
                    .ns_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| !lanes[lane].left_turn_only)
                    .collect();
                let ew_through: Vec<_> = junction
                    .ew_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| !lanes[lane].left_turn_only)
                    .collect();
                junction.downstream = [
                    collect_downstream(lanes, &junction.ns_entrances),
                    collect_downstream(lanes, &junction.ew_entrances),
                ];
                junction.through_downstream = [
                    collect_downstream(lanes, &ns_through),
                    collect_downstream(lanes, &ew_through),
                ];
                junction.left_downstream = [
                    collect_downstream(lanes, &junction.ns_left_entrances),
                    collect_downstream(lanes, &junction.ew_left_entrances),
                ];
                let all_entrances: Vec<_> = junction
                    .ns_entrances
                    .iter()
                    .chain(&junction.ew_entrances)
                    .copied()
                    .collect();
                for (slot, target) in [
                    ApproachDirection::North,
                    ApproachDirection::South,
                    ApproachDirection::East,
                    ApproachDirection::West,
                ]
                .into_iter()
                .enumerate()
                {
                    let approach_lanes: Vec<_> = all_entrances
                        .iter()
                        .copied()
                        .filter(|&lane| lanes[lane].approach_direction == Some(target))
                        .collect();
                    junction.approach_downstream[slot] = collect_downstream(lanes, &approach_lanes);
                }
                junction
            })
            .collect();
    }

    pub(super) fn include_bound(&mut self, point: Vec3) {
        let min = self.bounds_min;
        let max = self.bounds_max;
        self.bounds_min = Vec3::new(min.x.min(point.x), min.y.min(point.y), min.z.min(point.z));
        self.bounds_max = Vec3::new(max.x.max(point.x), max.y.max(point.y), max.z.max(point.z));
    }
}

pub(super) fn sample_segment_pose(points: &[Vec3], index: usize, fraction: f64) -> Option<Pose3> {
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

pub(super) fn blend_point(a: Vec3, b: Vec3, fraction: f64) -> Vec3 {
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

pub(super) fn signal_group_for_direction(x: f64, y: f64) -> SignalGroup {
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

fn approach_for_direction(dx: f64, dy: f64) -> ApproachDirection {
    if signal_group_for_direction(dx, dy) == SignalGroup::EastWest {
        if dx < 0.0 {
            ApproachDirection::East
        } else {
            ApproachDirection::West
        }
    } else if dy < 0.0 {
        ApproachDirection::North
    } else {
        ApproachDirection::South
    }
}

fn classify_turn_only_entrance(lanes: &[DirectedLane], lane_index: usize) -> (bool, bool) {
    let entrance = &lanes[lane_index];
    if entrance.polyline.len() < 2 || entrance.successors.is_empty() {
        return (false, false);
    }
    let Some(entry_pose) =
        sample_segment_pose(&entrance.polyline, entrance.polyline.len() - 2, 1.0)
    else {
        return (false, false);
    };
    let mut stack = entrance.successors.clone();
    let mut visited = BTreeSet::new();
    let mut exit_headings = Vec::new();
    while let Some(next) = stack.pop() {
        if !visited.insert(next) {
            continue;
        }
        let candidate = &lanes[next];
        if candidate.is_junction_lane {
            if candidate.successors.is_empty() {
                if candidate.polyline.len() >= 2
                    && let Some(pose) =
                        sample_segment_pose(&candidate.polyline, candidate.polyline.len() - 2, 1.0)
                {
                    exit_headings.push(pose.yaw);
                }
            } else {
                stack.extend(candidate.successors.iter().copied());
            }
        } else if candidate.polyline.len() >= 2
            && let Some(pose) = sample_segment_pose(&candidate.polyline, 0, 0.0)
        {
            exit_headings.push(pose.yaw);
        }
    }
    if exit_headings.is_empty() {
        return (false, false);
    }
    let left_only = exit_headings
        .iter()
        .all(|&exit_yaw| normalize_angle(exit_yaw - entry_pose.yaw) > TURN_MIN_ANGLE_RAD);
    let right_only = exit_headings
        .iter()
        .all(|&exit_yaw| normalize_angle(exit_yaw - entry_pose.yaw) < -TURN_MIN_ANGLE_RAD);
    (left_only, right_only)
}

fn collect_downstream(lanes: &[DirectedLane], entrances: &[usize]) -> Vec<usize> {
    let mut visited = BTreeSet::new();
    let mut exits = BTreeSet::new();
    let mut pending: Vec<_> = entrances
        .iter()
        .flat_map(|&lane| lanes[lane].successors.iter().copied())
        .collect();
    while let Some(index) = pending.pop() {
        if visited.insert(index) {
            if lanes[index].is_junction_lane {
                pending.extend(lanes[index].successors.iter().copied());
            } else {
                exits.insert(index);
            }
        }
    }
    exits.into_iter().collect()
}

pub(super) fn positive_parameter(field: &str, value: f64) -> Result<(), CoreError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(parameter_error(field, "must be finite and positive"));
    }
    Ok(())
}

pub(super) fn validate_speed_limit(value: f64) -> Result<(), CoreError> {
    if !value.is_finite() || value < 0.0 {
        return Err(parameter_error(
            "speed_limit",
            "must be finite and nonnegative",
        ));
    }
    Ok(())
}

fn is_travel_lane(lane: &LaneSpec) -> bool {
    matches!(
        lane.lane_type.as_str(),
        "driving" | "bidirectional" | "biking" | "bicycle"
    )
}

fn road_marker(
    road: &RoadSpec,
    s: f64,
    t: f64,
    z: f64,
    yaw: f64,
) -> Result<(Vec3, f64), CoreError> {
    let reference = road.eval_reference_line(s)?;
    let normal = reference.lateral_axis();
    let position = Vec3::new(
        reference.position.x + t * normal.x,
        reference.position.y + t * normal.y,
        reference.position.z + t * normal.z + z,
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
            road_id: road.id.clone(),
            section_index,
            lane_id,
        };
        indices.get(&key).map(|&path| super::SidewalkEnd {
            path,
            at_end: at_end == travels_forward(road, lane_id),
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
            (false, lane.predecessor_id, &road.predecessor),
            (true, lane.successor_id, &road.successor),
        ] {
            let Some(id) = id else { continue };
            let Some((other, section, contact)) =
                linked_section(roads, road, key.section_index, end, link.as_ref())?
            else {
                continue;
            };
            if let Some(target) = endpoint(other, section, id, contact == ContactPoint::End) {
                join(
                    super::SidewalkEnd {
                        path,
                        at_end: end == travels_forward(road, key.lane_id),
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

fn lane_edges(
    map: &RoadLayout,
    roads: &BTreeMap<&str, &RoadSpec>,
    lanes: &[DirectedLane],
    indices: &BTreeMap<LaneKey, usize>,
) -> Result<Vec<(usize, usize)>, CoreError> {
    let mut edges = Vec::new();
    let index = |road: &RoadSpec, section_index, lane_id| {
        indices
            .get(&LaneKey {
                road_id: road.id.clone(),
                section_index,
                lane_id,
            })
            .copied()
    };
    for lane in lanes {
        let road = roads[lane.key.road_id.as_str()];
        let section = lane.key.section_index;
        let spec = lane_at(road, section, lane.key.lane_id)?;
        let forward = travels_forward(road, spec.id);
        // Read both ends to honor declarations present on only one side of a connection.
        for (at_end, link_id, road_link) in [
            (false, spec.predecessor_id, &road.predecessor),
            (true, spec.successor_id, &road.successor),
        ] {
            let Some(link_id) = link_id else { continue };
            let is_exit = at_end == forward;
            let Some((target, target_section, target_contact)) =
                linked_section(roads, road, section, at_end, road_link.as_ref())?
            else {
                continue;
            };
            if let Some(other) = index(target, target_section, link_id) {
                let enters_target =
                    travels_forward(target, link_id) == (target_contact == ContactPoint::Start);
                if enters_target != is_exit {
                    return Err(map_error(format!(
                        "road {} lane {} has an incompatible travel direction to road {} lane {link_id}",
                        road.id, spec.id, target.id
                    )));
                }
                edges.push(if is_exit {
                    (lane.index, other)
                } else {
                    (other, lane.index)
                });
            } else {
                lane_at(target, target_section, link_id)?;
            }
        }
    }

    for junction in &map.junctions {
        for connection in &junction.connections {
            let incoming = roads
                .get(connection.incoming_road.as_str())
                .copied()
                .ok_or_else(|| {
                    map_error(format!(
                        "junction {} references unknown incoming road {}",
                        junction.id, connection.incoming_road
                    ))
                })?;
            let connecting = roads
                .get(connection.connecting_road.as_str())
                .copied()
                .ok_or_else(|| {
                    map_error(format!(
                        "junction {} references unknown connecting road {}",
                        junction.id, connection.connecting_road
                    ))
                })?;
            let entry = section_at(connecting, connection.contact_point);
            for link in &connection.lane_links {
                if link.from == 0 || link.to == 0 {
                    continue;
                }
                let exit_contact = if travels_forward(incoming, link.from) {
                    ContactPoint::End
                } else {
                    ContactPoint::Start
                };
                let exit = section_at(incoming, exit_contact);
                let target = lane_at(connecting, entry, link.to)?;
                if !is_travel_lane(target) {
                    continue;
                }
                let source = lane_at(incoming, exit, link.from)?;
                if !is_travel_lane(source) {
                    continue;
                }
                if travels_forward(connecting, link.to)
                    != (connection.contact_point == ContactPoint::Start)
                {
                    return Err(map_error(format!(
                        "junction {} connects to the exit of road {} lane {}",
                        junction.id, connecting.id, link.to
                    )));
                }
                edges.push((
                    index(incoming, exit, link.from).expect("driving lane was sampled"),
                    index(connecting, entry, link.to).expect("driving lane was sampled"),
                ));
            }
        }
    }
    // Both the road links and the junction can declare the same edge.
    // Apply permissions after collecting all declarations, without removing
    // the connector surface or disconnecting other approaches to that lane.
    let mut blocked = BTreeSet::new();
    for j in &map.junctions {
        for [from, via] in &j.blocked_entries {
            let bad = || {
                map_error(format!(
                    "Junction {} has an invalid blocked entry from {from:?} to {via:?}",
                    j.id
                ))
            };
            let a = *indices.get(from).ok_or_else(bad)?;
            let b = *indices.get(via).ok_or_else(bad)?;
            // Exterior pairs are resolved after the entire graph is connected.
            if !lanes[a].is_junction_lane && !lanes[b].is_junction_lane {
                continue;
            }
            let connector = |id: &str| {
                roads[id].junction_id.as_ref() == Some(&j.id)
                    && j.connections.iter().any(|c| c.connecting_road == id)
            };
            let entry = !lanes[a].is_junction_lane
                && connector(&via.road_id)
                && j.connections
                    .iter()
                    .any(|c| c.incoming_road == from.road_id && c.connecting_road == via.road_id);
            let fork =
                connector(&from.road_id) && (!lanes[b].is_junction_lane || connector(&via.road_id));
            if !(entry || fork) || !edges.contains(&(a, b)) {
                return Err(bad());
            }
            blocked.insert((a, b));
        }
    }
    if !blocked.is_empty() {
        edges.retain(|e| !blocked.contains(e));
        for &(from, _) in &blocked {
            if !edges.iter().any(|&(a, _)| a == from) {
                return Err(map_error("Keep at least one exit open per approach"));
            }
        }
    }
    Ok(edges)
}

/// Returns `true` when two vertical intervals `[z_a, z_a + h_a]` and `[z_b, z_b + h_b]`
/// do not overlap (e.g., overpass vs tunnel separated in Z).
pub fn are_vertically_separated(z_a: f64, height_a: f64, z_b: f64, height_b: f64) -> bool {
    (z_a + height_a) < z_b || (z_b + height_b) < z_a
}

/// Share the same continuous curvature evaluations between motor traffic and cyclists.
/// A two-vertex lane proxy can still represent a complete bend.
pub(super) fn curve_speed_limits(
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

pub(super) fn curve_approach_speed(
    lane: &DirectedLane,
    limits: &[f64],
    station: f64,
    offset: f64,
) -> f64 {
    curve_approach_speed_with_decel(lane, limits, station, offset, CURVE_APPROACH_DECEL)
}

pub(super) fn curve_approach_speed_with_decel(
    lane: &DirectedLane,
    limits: &[f64],
    station: f64,
    offset: f64,
    decel: f64,
) -> f64 {
    let spacing = lane.length / (limits.len() - 1) as f64;
    let start = ((station / spacing) as usize).min(limits.len() - 1);
    let mut target = f64::INFINITY;
    for (index, &limit) in limits.iter().enumerate().skip(start) {
        let distance = offset + (index as f64 * spacing - station).max(0.0);
        if distance > CURVE_LOOKAHEAD_M {
            break;
        }
        target = target.min((limit.powi(2) + 2.0 * decel * distance).sqrt());
    }
    target
}

/// Returns true only for dynamic vehicle intersection traffic lights, excluding
/// flashing warning beacons (`1000008`), pedestrian/auxiliary signals (`1000002`,
/// `1000007`, `1000011`, `1000013`), and single-light warning fixtures.
fn is_vehicle_traffic_light(signal: &SignalSpec) -> bool {
    if !signal.dynamic {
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
fn traffic_sign(signal: &SignalSpec) -> Result<Option<TrafficSign>, CoreError> {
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
        "205" => Some(TrafficSign::Yield),
        "206" => Some(TrafficSign::Stop),
        "274" => {
            let Some(value) = signal.value.filter(|v| *v > 0.0) else {
                return Err(map_error(format!(
                    "signal {} needs a positive speed",
                    signal.id
                )));
            };
            let mps = match signal.unit.as_deref() {
                Some("km/h") => value / 3.6,
                Some("mph") => value * 0.44704,
                Some("m/s") => value,
                _ => {
                    return Err(map_error(format!(
                        "signal {} needs a supported speed unit",
                        signal.id
                    )));
                }
            };
            Some(TrafficSign::SpeedLimit { mps })
        }
        _ => None,
    })
}
