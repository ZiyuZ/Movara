//! Runtime directed road network built from OpenDRIVE, with open-boundary traffic flow management
//! and 3D elevation separation checks.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::conflict_graph::{ConflictGraph, ConflictZone};
use crate::contact::{ActiveContact, footprints_overlap};
use crate::entity::{ContactId, EntityId, Footprint, PedestrianBehaviorState};
use crate::environment::{EnvironmentState, HazardKind, RoadHazard, SurfacePatch};
use crate::error::{CoreError, ensure_finite};
use crate::math::{DeterministicRng, Pose3, Vec2, Vec3, normalize_angle};
use crate::opendrive::{
    ContactPoint, LaneSpec, LinkElementType, OpenDriveMap, RoadSpec, checked_station, map_error,
    parameter_error, travels_forward,
};
use crate::signal::{
    SignalColor, SignalController, SignalGroup, SignalSnapshot, SignalTimingConfig,
};
use crate::traffic_model::{
    DriverProfile, TrafficModelParams, TrafficModelPreset, sample_driver_profile,
};

const DEFAULT_SPEED_LIMIT_MPS: f64 = 13.89;
const SIGNAL_STOP_MARGIN: f64 = 1.5;
const FOLLOW_MARGIN_M: f64 = 3.2;
const CROSS_LANE_RANGE_M: f64 = 12.5;
const CROSS_LANE_MARGIN_M: f64 = 1.8;
const CONFLICT_STOP_MARGIN: f64 = 0.35;
const SAFETY_MARGIN_M: f64 = 0.15;
const COMFORT_LATERAL_ACCEL: f64 = 2.4;
const CURVE_APPROACH_DECEL: f64 = 1.5;
const CURVE_LOOKAHEAD_M: f64 = 60.0;
const MAX_ACCEL_JERK: f64 = 2.4;
const TURN_SIGNAL_ANGLE: f64 = 0.25;
const MIN_EXIT_WIDTH_M: f64 = 2.0;

/// Unique key tracing a directed lane back to its OpenDRIVE source road, laneSection, and lane ID.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LaneKey {
    pub road_id: String,
    pub section_index: usize,
    pub lane_id: i32,
}

/// One directed drivable lane segment sampled along its actual travel direction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectedLane {
    pub index: usize,
    pub key: LaneKey,
    pub is_junction_lane: bool,
    pub length: f64,
    pub speed_limit: f64,
    /// Centerline 3D samples ordered in actual travel direction (start = entry, end = exit).
    pub polyline: Vec<Vec3>,
    /// Lane width at each sample point (m).
    pub widths: Vec<f64>,
    /// Upstream directed lane indices.
    pub predecessors: Vec<usize>,
    /// Downstream directed lane indices.
    pub successors: Vec<usize>,
    /// Traffic signal group governing the exit stop-line of this lane, if any.
    pub signal_group: Option<SignalGroup>,
}

/// 3D crosswalk rectangle derived from OpenDRIVE `<object type="crosswalk">`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Crosswalk3D {
    pub id: String,
    pub center: Vec3,
    pub heading: f64,
    pub length: f64,
    pub width: f64,
}

/// 3D traffic signal marker derived from OpenDRIVE `<signal>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalMarker3D {
    pub id: String,
    pub name: String,
    pub position: Vec3,
    pub heading: f64,
    pub dynamic: bool,
    /// Assigned phase group for dynamic traffic lights (`None` for static signs).
    pub signal_group: Option<SignalGroup>,
}

/// Runtime OpenDRIVE road network ready for simulation and Godot 2D/3D visualization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadNetwork {
    pub name: String,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub driving_lanes: Vec<DirectedLane>,
    /// Open-boundary entry lane indices (`predecessors.is_empty()` and non-junction).
    pub entry_lanes: Vec<usize>,
    /// Open-boundary exit lane indices (`successors.is_empty()`).
    pub exit_lanes: Vec<usize>,
    /// Sidewalk polylines for 2D visualization and pedestrian grounding.
    pub sidewalks: Vec<Vec<Vec3>>,
    pub crosswalks: Vec<Crosswalk3D>,
    pub signals: Vec<SignalMarker3D>,
    #[serde(default)]
    conflict_graph: ConflictGraph,
}

impl RoadNetwork {
    /// Build a runtime [`RoadNetwork`] from a parsed [`OpenDriveMap`].
    ///
    /// - `sample_step_m`: target longitudinal sampling interval (must be finite and `> 0`, e.g. `2.0`).
    /// - Resolves lane-section internal links, road-to-road links (`start`/`end`), and junction
    ///   `<connection><laneLink>` topology.
    pub fn from_opendrive(map: &OpenDriveMap, sample_step_m: f64) -> Result<Self, CoreError> {
        positive_parameter("sample_step_m", sample_step_m)?;
        let mut roads = BTreeMap::new();
        let mut junction_ids = BTreeMap::new();
        for road in &map.roads {
            if roads.insert(road.id.as_str(), road).is_some() {
                return Err(map_error(format!("duplicate road ID {}", road.id)));
            }
        }
        for junction in &map.junctions {
            if junction_ids.insert(junction.id.as_str(), ()).is_some() {
                return Err(map_error(format!("duplicate junction ID {}", junction.id)));
            }
        }
        let mut network = Self {
            name: map.name.clone(),
            bounds_min: Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY),
            bounds_max: Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
            driving_lanes: Vec::new(),
            entry_lanes: Vec::new(),
            exit_lanes: Vec::new(),
            sidewalks: Vec::new(),
            crosswalks: Vec::new(),
            signals: Vec::new(),
            conflict_graph: ConflictGraph::default(),
        };
        let mut indices = BTreeMap::new();
        let mut signalized_roads = BTreeSet::new();
        let mut signalized_junctions = BTreeSet::new();
        for road in &map.roads {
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
                for lane in section.left.iter().chain(&section.right) {
                    let driving = is_driving(lane);
                    if !driving && lane.lane_type != "sidewalk" {
                        continue;
                    }
                    let forward = travels_forward(road, lane.id);
                    let intervals = (length / sample_step_m).ceil().max(1.0);
                    if intervals >= usize::MAX as f64 {
                        return Err(parameter_error(
                            "sample_step_m",
                            "requested too many lane samples",
                        ));
                    }
                    let steps = intervals as usize;
                    let mut polyline = Vec::new();
                    let mut widths = Vec::new();
                    polyline
                        .try_reserve_exact(steps + 1)
                        .map_err(|err| parameter_error("sample_step_m", err.to_string()))?;
                    if driving {
                        widths
                            .try_reserve_exact(steps + 1)
                            .map_err(|err| parameter_error("sample_step_m", err.to_string()))?;
                    }
                    for index in 0..=steps {
                        let step = if forward { index } else { steps - index };
                        let s = if step == steps {
                            end
                        } else {
                            section.s + length * (step as f64 / intervals)
                        };
                        let sample = road.eval_lane_center(section_index, lane.id, s)?;
                        network.include_bound(sample.position);
                        polyline.push(sample.position);
                        if driving {
                            widths.push(sample.width);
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
                        let speed_limit = lane.speed_limit.unwrap_or(DEFAULT_SPEED_LIMIT_MPS);
                        validate_speed_limit(speed_limit)?;
                        network.driving_lanes.push(DirectedLane {
                            index,
                            key,
                            is_junction_lane: road.junction_id.is_some(),
                            length,
                            speed_limit,
                            polyline,
                            widths,
                            predecessors: Vec::new(),
                            successors: Vec::new(),
                            signal_group: None,
                        });
                    } else {
                        network.sidewalks.push(polyline);
                    }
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
            for signal in &road.signals {
                let offset = signal.h_offset + if signal.orientation == "-" { PI } else { 0.0 };
                let (position, heading) =
                    road_marker(road, signal.s, signal.t, signal.z_offset, offset)?;
                network.include_bound(position);
                let signal_group = signal.dynamic.then(|| {
                    signalized_roads.insert(road.id.as_str());
                    if let Some(junction) = &road.junction_id {
                        signalized_junctions.insert(junction.as_str());
                    }
                    let (sin, cos) = heading.sin_cos();
                    signal_group_for_direction(cos, sin)
                });
                network.signals.push(SignalMarker3D {
                    id: signal.id.clone(),
                    name: signal.name.clone(),
                    position,
                    heading,
                    dynamic: signal.dynamic,
                    signal_group,
                });
            }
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
            if !lane.successors.is_empty() {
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
                    lane.length *= last_wide as f64 / (lane.polyline.len() - 1) as f64;
                    lane.polyline.truncate(last_wide + 1);
                    lane.widths.truncate(last_wide + 1);
                    continue;
                }
                let excess = lane.widths[0] - MIN_EXIT_WIDTH_M;
                if excess > 0.0 {
                    let fraction = excess / (lane.widths[0] - lane.widths[1]);
                    lane.length *= fraction / (lane.polyline.len() - 1) as f64;
                    lane.polyline[1] = blend_point(lane.polyline[0], lane.polyline[1], fraction);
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
                    .filter(|cand| is_driving(cand))
                    .filter_map(|cand| {
                        let to_idx = *indices.get(&LaneKey {
                            road_id: lane.key.road_id.clone(),
                            section_index: sec_idx,
                            lane_id: cand.id,
                        })?;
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

        let lanes = &mut network.driving_lanes;
        for index in 0..lanes.len() {
            let lane = &lanes[index];
            if !lane.is_junction_lane
                && (signalized_roads.contains(lane.key.road_id.as_str())
                    || lane.successors.iter().any(|&next| {
                        roads[lanes[next].key.road_id.as_str()]
                            .junction_id
                            .as_deref()
                            .is_some_and(|id| signalized_junctions.contains(id))
                    }))
            {
                let [.., previous, end] = lane.polyline.as_slice() else {
                    unreachable!("a sampled lane has at least two points");
                };
                lanes[index].signal_group = Some(signal_group_for_direction(
                    end.x - previous.x,
                    end.y - previous.y,
                ));
            }
        }

        for lane in &mut network.driving_lanes {
            lane.predecessors.sort_unstable();
            lane.predecessors.dedup();
            lane.successors.sort_unstable();
            lane.successors.dedup();
            if lane.predecessors.is_empty() && !lane.is_junction_lane && lane.length >= 4.0 {
                network.entry_lanes.push(lane.index);
            }
            if lane.successors.is_empty() {
                network.exit_lanes.push(lane.index);
            }
        }
        network.conflict_graph = ConflictGraph::build(&network.driving_lanes);
        Ok(network)
    }

    /// Evaluate `(pose_3d, tangent_speed_dir)` at arc-length `s` along `lane_index` (in travel direction).
    pub fn sample_lane_pose(&self, lane_index: usize, s: f64) -> Result<Pose3, CoreError> {
        let lane = self
            .driving_lanes
            .get(lane_index)
            .ok_or_else(|| parameter_error("lane_index", format!("unknown lane {lane_index}")))?;
        let s = checked_station(s, 0.0, lane.length)?;
        let segments = lane.polyline.len().saturating_sub(1);
        if segments == 0 || lane.length <= 0.0 {
            return Err(map_error(format!(
                "lane {lane_index} has no usable polyline"
            )));
        }
        let station = s / lane.length * segments as f64;
        let index = (station as usize).min(segments - 1);
        let fraction = station - index as f64;
        sample_segment_pose(&lane.polyline, index, fraction).ok_or_else(|| {
            map_error(format!(
                "lane {lane_index} has an invalid polyline segment at s={s}"
            ))
        })
    }

    pub fn conflict_graph(&self) -> &ConflictGraph {
        &self.conflict_graph
    }

    pub fn lane_conflicts(&self, lane_index: usize) -> &[ConflictZone] {
        self.conflict_graph.lane_conflicts(lane_index)
    }

    fn include_bound(&mut self, point: Vec3) {
        let min = self.bounds_min;
        let max = self.bounds_max;
        self.bounds_min = Vec3::new(min.x.min(point.x), min.y.min(point.y), min.z.min(point.z));
        self.bounds_max = Vec3::new(max.x.max(point.x), max.y.max(point.y), max.z.max(point.z));
    }
}

fn sample_segment_pose(points: &[Vec3], index: usize, fraction: f64) -> Option<Pose3> {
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

fn blend_point(a: Vec3, b: Vec3, fraction: f64) -> Vec3 {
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

fn signal_group_for_direction(x: f64, y: f64) -> SignalGroup {
    if x.abs() >= y.abs() {
        SignalGroup::EastWest
    } else {
        SignalGroup::NorthSouth
    }
}

fn red_or_yellow_stop(lane: &DirectedLane, signals: &SignalController) -> Option<f64> {
    lane.signal_group
        .filter(|&group| signals.color(group) != SignalColor::Green)
        .map(|_| (lane.length - SIGNAL_STOP_MARGIN).max(0.0))
}

fn positive_parameter(field: &str, value: f64) -> Result<(), CoreError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(parameter_error(field, "must be finite and positive"));
    }
    Ok(())
}

fn validate_speed_limit(value: f64) -> Result<(), CoreError> {
    if !value.is_finite() || value < 0.0 {
        return Err(parameter_error(
            "speed_limit",
            "must be finite and nonnegative",
        ));
    }
    Ok(())
}

fn is_driving(lane: &LaneSpec) -> bool {
    matches!(lane.lane_type.as_str(), "driving" | "bidirectional")
}

fn road_marker(
    road: &RoadSpec,
    s: f64,
    t: f64,
    z: f64,
    yaw: f64,
) -> Result<(Vec3, f64), CoreError> {
    let reference = road.eval_reference_line(s)?;
    let (sin, cos) = reference.heading.sin_cos();
    let position = Vec3::new(
        reference.position.x - t * sin,
        reference.position.y + t * cos,
        reference.position.z + z,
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

fn lane_edges(
    map: &OpenDriveMap,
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
            let adjacent = if at_end {
                (section + 1 < road.lane_sections.len()).then_some(section + 1)
            } else {
                section.checked_sub(1)
            };
            let (target, target_section, target_contact) = if let Some(adjacent) = adjacent {
                (
                    road,
                    adjacent,
                    if at_end {
                        ContactPoint::Start
                    } else {
                        ContactPoint::End
                    },
                )
            } else if let Some(link) = road_link
                && link.element_type == LinkElementType::Road
            {
                let target = roads[link.element_id.as_str()];
                let contact = link.contact_point.ok_or_else(|| {
                    map_error(format!(
                        "road link from {} to {} lacks contactPoint",
                        road.id, target.id
                    ))
                })?;
                (target, section_at(target, contact), contact)
            } else {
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
                if !is_driving(target) {
                    continue;
                }
                let source = lane_at(incoming, exit, link.from)?;
                if !is_driving(source) {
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
    Ok(edges)
}

/// Returns `true` when two vertical intervals `[z_a, z_a + h_a]` and `[z_b, z_b + h_b]`
/// do not overlap (e.g., overpass vs tunnel separated in Z).
pub fn are_vertically_separated(z_a: f64, height_a: f64, z_b: f64, height_b: f64) -> bool {
    (z_a + height_a) < z_b || (z_b + height_b) < z_a
}

/// Configuration for open-boundary traffic density control.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrafficFlowConfig {
    /// Desired total number of background vehicles kept active in the network.
    pub target_vehicle_count: usize,
    /// Minimum longitudinal clearance required before spawning a new vehicle at an entry lane (m).
    pub min_spawn_clearance_m: f64,
    /// Nominal cruise speed for spawned vehicles (m/s).
    pub cruise_speed_mps: f64,
    /// Vehicle bounding length (m) and width (m).
    pub vehicle_length: f64,
    pub vehicle_width: f64,
    pub vehicle_height: f64,
    #[serde(default)]
    pub traffic_model: TrafficModelPreset,
    /// Strength of per-driver variation in `[0, 1]`.
    #[serde(default = "default_heterogeneity")]
    pub heterogeneity: f64,
}

const fn default_heterogeneity() -> f64 {
    0.35
}

impl Default for TrafficFlowConfig {
    fn default() -> Self {
        Self {
            target_vehicle_count: 24,
            min_spawn_clearance_m: 14.0,
            cruise_speed_mps: 11.0,
            vehicle_length: 4.4,
            vehicle_width: 1.9,
            vehicle_height: 1.5,
            traffic_model: TrafficModelPreset::default(),
            heterogeneity: default_heterogeneity(),
        }
    }
}

/// Lightweight deterministic road-following vehicle managed by [`OpenWorldTraffic`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkVehicle {
    pub id: u64,
    pub lane_index: usize,
    pub s_along_lane: f64,
    pub speed: f64,
    pub pose: Pose3,
    #[serde(default)]
    pub driver_profile: DriverProfile,
    #[serde(default)]
    perceived_accel_timer: f64,
    #[serde(default)]
    held_accel: f64,
    #[serde(default)]
    positive_accel: f64,
    #[serde(default)]
    pub brake_light: bool,
    #[serde(default)]
    pub left_blinker: bool,
    #[serde(default)]
    pub right_blinker: bool,
}

/// A pedestrian walking a sidewalk or traversing a marked crosswalk.
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkPedestrian {
    pub id: u64,
    pub pose: Pose3,
    pub speed: f64,
    pub behavior: PedestrianBehaviorState,
    pub sidewalk_index: usize,
    pub s_along_path: f64,
    pub direction: f64,
}

impl NetworkPedestrian {
    pub const RADIUS: f64 = 0.35;
    pub const HEIGHT: f64 = 1.7;
    const WALK_SPEED: f64 = 1.45;
}

#[derive(Debug, Clone)]
struct WalkingPath {
    points: Vec<Vec3>,
    stations: Vec<f64>,
}

impl WalkingPath {
    fn new(points: &[Vec3]) -> Result<Self, CoreError> {
        let mut points = points.to_vec();
        points.dedup();
        let mut stations = Vec::with_capacity(points.len());
        let mut length = 0.0;
        for (index, point) in points.iter().enumerate() {
            point.validate_finite("walking_path.point")?;
            if index > 0 {
                let previous = points[index - 1];
                length += (point.x - previous.x)
                    .hypot(point.y - previous.y)
                    .hypot(point.z - previous.z);
                if !length.is_finite() || length <= stations[index - 1] {
                    return Err(map_error("walking path contains an invalid segment"));
                }
            }
            stations.push(length);
        }
        Ok(Self { points, stations })
    }

    fn length(&self) -> f64 {
        self.stations.last().copied().unwrap_or(0.0)
    }

    fn pose(&self, s: f64, direction: f64) -> Result<Pose3, CoreError> {
        let index = self
            .stations
            .partition_point(|&station| station <= s)
            .saturating_sub(1)
            .min(self.stations.len() - 2);
        let fraction =
            (s - self.stations[index]) / (self.stations[index + 1] - self.stations[index]);
        let mut pose = sample_segment_pose(&self.points, index, fraction)
            .ok_or_else(|| map_error("invalid walking path pose"))?;
        if direction < 0.0 {
            pose.yaw = normalize_angle(pose.yaw + PI);
            pose.pitch = -pose.pitch;
        }
        Ok(pose)
    }
}

#[derive(Debug, Clone)]
struct PedestrianCrossing {
    sidewalks: [(usize, f64); 2],
    path: WalkingPath,
    group: SignalGroup,
}

fn connect_crosswalk(
    crosswalk: &Crosswalk3D,
    sidewalks: &[WalkingPath],
) -> Result<Option<PedestrianCrossing>, CoreError> {
    let (sin, cos) = crosswalk.heading.sin_cos();
    let edge = |sign: f64| {
        Vec3::new(
            crosswalk.center.x + sign * 0.5 * crosswalk.length * cos,
            crosswalk.center.y + sign * 0.5 * crosswalk.length * sin,
            crosswalk.center.z,
        )
    };
    let connect = |sign: f64| {
        let edge = edge(sign);
        let mut best = None;
        let mut best_distance = 4.0;
        for (sidewalk_index, sidewalk) in sidewalks
            .iter()
            .enumerate()
            .filter(|(_, path)| path.length() >= 6.0)
        {
            for (index, points) in sidewalk.points.windows(2).enumerate() {
                let [a, b] = [points[0], points[1]];
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let length = dx.hypot(dy);
                if length == 0.0 {
                    continue;
                }
                let fraction = (((edge.x - a.x) * (dx / length) + (edge.y - a.y) * (dy / length))
                    / length)
                    .clamp(0.0, 1.0);
                let point = blend_point(a, b, fraction);
                let side =
                    (point.x - crosswalk.center.x) * cos + (point.y - crosswalk.center.y) * sin;
                let distance = (point.x - edge.x).hypot(point.y - edge.y);
                if side * sign >= 0.25 * crosswalk.length
                    && (point.z - edge.z).abs() <= 1.0
                    && distance < best_distance
                {
                    best_distance = distance;
                    let s = sidewalk.stations[index]
                        + fraction * (sidewalk.stations[index + 1] - sidewalk.stations[index]);
                    best = Some((sidewalk_index, s, point));
                }
            }
        }
        best
    };
    let (Some((a, s_a, point_a)), Some((b, s_b, point_b))) = (connect(-1.0), connect(1.0)) else {
        return Ok(None);
    };
    if a == b {
        return Ok(None);
    }
    Ok(Some(PedestrianCrossing {
        sidewalks: [(a, s_a), (b, s_b)],
        path: WalkingPath::new(&[point_a, edge(-1.0), edge(1.0), point_b])?,
        group: signal_group_for_direction(cos, sin),
    }))
}

/// Step statistics reported by [`OpenWorldTraffic::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrafficStepStats {
    pub active_count: usize,
    pub spawned_count: usize,
    pub despawned_count: usize,
}

struct SweptObbSafetyFilter<'a> {
    footprint: Footprint,
    clearance: Footprint,
    height: f64,
    vehicles: &'a BTreeMap<u64, Pose3>,
    pedestrians: &'a [NetworkPedestrian],
    hazards: &'a [RoadHazard],
}

impl SweptObbSafetyFilter<'_> {
    fn blocks(&self, vehicle: &NetworkVehicle, pose: Pose3) -> bool {
        let hits = |other: Pose3, footprint, height| {
            if are_vertically_separated(pose.position.z, self.height, other.position.z, height) {
                return false;
            }
            let radius = match footprint {
                Footprint::Rectangle { length, width } => length.hypot(width) * 0.5,
                Footprint::Circle { radius } => radius,
            };
            let Footprint::Rectangle { length, width } = self.clearance else {
                unreachable!()
            };
            let reach = length.hypot(width) * 0.5 + radius;
            if (pose.position.x - other.position.x).abs() > reach
                || (pose.position.y - other.position.y).abs() > reach
            {
                return false;
            }
            // Existing proximity within the skin may occur when an external body
            // moves into it. Continue to enforce the actual footprint.
            let shape = if !are_vertically_separated(
                vehicle.pose.position.z,
                self.height,
                other.position.z,
                height,
            ) && footprints_overlap(self.clearance, vehicle.pose, footprint, other)
            {
                self.footprint
            } else {
                self.clearance
            };
            footprints_overlap(shape, pose, footprint, other)
        };
        self.vehicles
            .iter()
            .any(|(&id, &other)| id != vehicle.id && hits(other, self.footprint, self.height))
            || self.pedestrians.iter().any(|other| {
                matches!(other.behavior, PedestrianBehaviorState::Crossing { .. })
                    && hits(
                        other.pose,
                        Footprint::Circle {
                            radius: NetworkPedestrian::RADIUS,
                        },
                        NetworkPedestrian::HEIGHT,
                    )
            })
            || self.hazards.iter().any(|hazard| {
                hazard.kind.is_blocking() && hits(hazard.pose, hazard.footprint(), hazard.height)
            })
    }

    /// Sweep each traversed lane in order and refine the first blocked station.
    fn clip(
        &self,
        network: &RoadNetwork,
        vehicle: &NetworkVehicle,
        path: &[(usize, f64, f64)],
    ) -> Result<Option<(usize, f64, f64)>, CoreError> {
        let mut traveled = 0.0;
        let mut previous = (vehicle.lane_index, vehicle.s_along_lane);
        for &(lane, start, end) in path {
            let length = end - start;
            if lane != previous.0 {
                let before = network.sample_lane_pose(previous.0, previous.1)?;
                let after = network.sample_lane_pose(lane, start)?;
                let midpoint = Pose3 {
                    position: blend_point(before.position, after.position, 0.5),
                    yaw: normalize_angle(
                        before.yaw + 0.5 * normalize_angle(after.yaw - before.yaw),
                    ),
                    ..before
                };
                if self.blocks(vehicle, midpoint) || self.blocks(vehicle, after) {
                    return Ok(Some((previous.0, previous.1, traveled)));
                }
            }
            if length <= 0.0 {
                continue;
            }
            let samples = (length / 0.5).ceil().max(2.0) as usize;
            let mut safe = start;
            for step in 1..=samples {
                let s = start + length * (step as f64 / samples as f64);
                if self.blocks(vehicle, network.sample_lane_pose(lane, s)?) {
                    let mut blocked = s;
                    for _ in 0..6 {
                        let mid = safe.midpoint(blocked);
                        if self.blocks(vehicle, network.sample_lane_pose(lane, mid)?) {
                            blocked = mid;
                        } else {
                            safe = mid;
                        }
                    }
                    return Ok(Some((lane, safe, traveled + safe - start)));
                }
                safe = s;
            }
            previous = (lane, end);
            traveled += length;
        }
        Ok(None)
    }
}

/// Deterministic open-boundary traffic flow simulator on a [`RoadNetwork`]:
/// - Vehicles follow directed lanes and choose downstream junction branches deterministically.
/// - Vehicles reaching the end of an open exit lane (`successors.is_empty()`) are automatically despawned.
/// - New vehicles are deterministically spawned on clear `entry_lanes` to maintain `target_vehicle_count`.
#[derive(Debug, Clone)]
pub struct OpenWorldTraffic {
    network: RoadNetwork,
    curve_limits: Vec<Vec<f64>>,
    config: TrafficFlowConfig,
    traffic_model_params: TrafficModelParams,
    signals: SignalController,
    environment: EnvironmentState,
    surface_patches: Vec<SurfacePatch>,
    hazards: Vec<RoadHazard>,
    rng: DeterministicRng,
    next_entity_id: u64,
    vehicles: Vec<NetworkVehicle>,
    sidewalks: Vec<WalkingPath>,
    pedestrian_crossings: Vec<Option<PedestrianCrossing>>,
    pedestrians: Vec<NetworkPedestrian>,
    ego_external_physics: bool,
    ego_contact: Option<ActiveContact>,
    cleared_contact_ids: HashSet<u64>,
    total_spawned: u64,
    total_despawned: u64,
}

impl OpenWorldTraffic {
    pub fn new(
        mut network: RoadNetwork,
        config: TrafficFlowConfig,
        seed: u64,
    ) -> Result<Self, CoreError> {
        for (field, value) in [
            ("min_spawn_clearance_m", config.min_spawn_clearance_m),
            ("cruise_speed_mps", config.cruise_speed_mps),
            ("vehicle_length", config.vehicle_length),
            ("vehicle_width", config.vehicle_width),
            ("vehicle_height", config.vehicle_height),
        ] {
            positive_parameter(field, value)?;
        }
        validate_heterogeneity(config.heterogeneity)?;
        let lane_count = network.driving_lanes.len();
        let mut preferred = vec![false; lane_count];
        for &entry in &network.entry_lanes {
            let lane = preferred
                .get_mut(entry)
                .ok_or_else(|| map_error(format!("unknown entry lane {entry}")))?;
            *lane = true;
        }
        let mut candidates = Vec::new();
        for (index, lane) in network.driving_lanes.iter().enumerate() {
            positive_parameter("lane.length", lane.length)?;
            validate_speed_limit(lane.speed_limit)?;
            if lane.index != index
                || lane.polyline.len() < 2
                || lane.successors.iter().any(|&next| next >= lane_count)
            {
                return Err(map_error(format!(
                    "lane {index} has invalid indexing, geometry, or successors"
                )));
            }
            if lane.length >= config.vehicle_length {
                let priority = if preferred[index] {
                    0
                } else if !lane.is_junction_lane && lane.length >= 12.0 {
                    1
                } else {
                    2
                };
                candidates.push((priority, index));
            }
        }
        let curve_limits: Vec<_> = network
            .driving_lanes
            .iter()
            .map(curve_speed_limits)
            .collect();
        let mut rng = DeterministicRng::from_seed_and_entity(seed, 0);
        candidates.sort_unstable();
        let mut positions = Vec::new();
        let clearance = config
            .min_spawn_clearance_m
            .max(config.vehicle_length + FOLLOW_MARGIN_M);
        let half_length = config.vehicle_length * 0.5;
        // Seed different lanes before adding a second vehicle to any one lane.
        for priority in 0..=2 {
            let start = candidates.partition_point(|&(rank, _)| rank < priority);
            let end = candidates.partition_point(|&(rank, _)| rank <= priority);
            if start != end {
                let offset = (rng.next_u64() % (end - start) as u64) as usize;
                candidates[start..end].rotate_left(offset);
            }
        }
        for &(_, lane_index) in &candidates {
            let length = network.driving_lanes[lane_index].length;
            let s = (0.5 * clearance).min(0.5 * length);
            positions.push((lane_index, s));
        }
        let mut vehicles = Vec::new();
        while vehicles.len() < config.target_vehicle_count && !positions.is_empty() {
            let mut next_positions = Vec::new();
            for (lane_index, s) in positions {
                if vehicles.len() == config.target_vehicle_count {
                    break;
                }
                let id = vehicles.len() as u64 + 1;
                let candidate = spawn_vehicle(&network, &curve_limits, config, id, lane_index, s)?;
                if spawn_is_clear(config, candidate.pose, &vehicles) {
                    vehicles.push(candidate);
                }
                let next = s + clearance;
                if next > s && next <= network.driving_lanes[lane_index].length - half_length {
                    next_positions.push((lane_index, next));
                }
            }
            positions = next_positions;
        }
        let total_spawned = vehicles.len() as u64;
        let sidewalks = network
            .sidewalks
            .iter()
            .map(|points| WalkingPath::new(points))
            .collect::<Result<Vec<_>, _>>()?;
        let pedestrian_crossings = network
            .crosswalks
            .iter()
            .map(|crosswalk| connect_crosswalk(crosswalk, &sidewalks))
            .collect::<Result<Vec<_>, _>>()?;
        let mut next_entity_id = total_spawned + 1;
        let pedestrians =
            spawn_pedestrians(&sidewalks, &pedestrian_crossings, seed, &mut next_entity_id)?;
        if network.conflict_graph.lane_count() != lane_count {
            network.conflict_graph = ConflictGraph::build(&network.driving_lanes);
        }
        Ok(Self {
            network,
            curve_limits,
            config,
            traffic_model_params: config.traffic_model.default_params(),
            signals: SignalController::new(SignalTimingConfig::default())?,
            environment: EnvironmentState::default(),
            surface_patches: Vec::new(),
            hazards: Vec::new(),
            rng,
            next_entity_id,
            vehicles,
            sidewalks,
            pedestrian_crossings,
            pedestrians,
            ego_external_physics: false,
            ego_contact: None,
            cleared_contact_ids: HashSet::new(),
            total_spawned,
            total_despawned: 0,
        })
    }

    /// Advance all traffic vehicles by `dt` seconds:
    /// 1. Validate `dt > 0` (finite).
    /// 2. Compute deterministic car-following speeds (same-lane spacing).
    /// 3. Advance `s_along_lane`, transition across `successors`, and despawn vehicles exiting open boundaries.
    /// 4. Spawn replacements on clear `entry_lanes` up to `config.target_vehicle_count`.
    pub fn step(&mut self, dt: f64) -> Result<TrafficStepStats, CoreError> {
        let mut signals = self.signals.clone();
        signals.advance(dt)?;
        let pedestrians = self.advance_pedestrians(&signals, dt)?;
        let mut rng = self.rng;
        let mut next_entity_id = self.next_entity_id;
        let hard_gap = self.config.vehicle_length + 0.35;
        let clearance = self
            .config
            .min_spawn_clearance_m
            .max(self.config.vehicle_length + FOLLOW_MARGIN_M);
        let model = self.traffic_model();
        let enforce_limit_at_transition = matches!(
            model,
            TrafficModelPreset::Krauss | TrafficModelPreset::Gipps
        );
        let parameters = self.traffic_model_params();
        let mut occupants = vec![Vec::new(); self.network.driving_lanes.len()];
        let mut occupied_poses: BTreeMap<_, _> = self
            .vehicles
            .iter()
            .map(|vehicle| (vehicle.id, vehicle.pose))
            .collect();
        let rect = Footprint::Rectangle {
            length: self.config.vehicle_length,
            width: self.config.vehicle_width,
        };
        let safety_clearance = Footprint::Rectangle {
            length: self.config.vehicle_length + 2.0 * SAFETY_MARGIN_M,
            width: self.config.vehicle_width + 2.0 * SAFETY_MARGIN_M,
        };
        let height = self.config.vehicle_height;
        // An externally controlled pose has no current lane station.
        let external_count = usize::from(self.ego_external_physics);
        let mut by_lane: Vec<_> = self.vehicles.iter().skip(external_count).collect();
        by_lane.sort_by(|a, b| {
            a.lane_index
                .cmp(&b.lane_index)
                .then_with(|| b.s_along_lane.total_cmp(&a.s_along_lane))
                .then(a.id.cmp(&b.id))
        });
        for vehicle in &by_lane {
            occupants[vehicle.lane_index].push((vehicle.id, vehicle.s_along_lane, vehicle.speed));
        }

        let mut vehicles = Vec::with_capacity(self.vehicles.len());
        vehicles.extend(self.vehicles.iter().take(external_count).cloned());
        let mut despawned_count = 0;
        let mut preceding: Option<&NetworkVehicle> = None;
        for original in by_lane {
            let mut vehicle = original.clone();
            let lane = &self.network.driving_lanes[vehicle.lane_index];
            let profile = vehicle.driver_profile;
            let mut cruise = lane
                .speed_limit
                .min(self.config.cruise_speed_mps * profile.speed_scale);
            let parameters = TrafficModelParams {
                time_headway_s: parameters.time_headway_s * profile.headway_scale,
                max_accel: parameters.max_accel * profile.accel_scale,
                comfort_decel: parameters.comfort_decel * profile.accel_scale,
                ..parameters
            };
            let friction = self.effective_friction_at(original.pose.position);
            let remaining = lane.length - vehicle.s_along_lane;
            let mut curve_speed = curve_approach_speed(
                lane,
                &self.curve_limits[lane.index],
                vehicle.s_along_lane,
                0.0,
            );
            if remaining < CURVE_LOOKAHEAD_M {
                // Allow for every possible branch while the route is still unselected.
                for &next in &lane.successors {
                    curve_speed = curve_speed.min(curve_approach_speed(
                        &self.network.driving_lanes[next],
                        &self.curve_limits[next],
                        0.0,
                        remaining,
                    ));
                }
            }
            cruise = cruise.min(curve_speed);
            let current = &mut occupants[vehicle.lane_index];
            let occupied = current
                .iter()
                .position(|&(id, _, _)| id == vehicle.id)
                .expect("vehicle occupies its current lane");
            current.swap_remove(occupied);
            let (mut gap, mut leader_speed) = preceding
                .filter(|ahead| ahead.lane_index == vehicle.lane_index)
                .map_or((f64::INFINITY, cruise), |ahead| {
                    (ahead.s_along_lane - vehicle.s_along_lane, ahead.speed)
                });
            for &(_, s, speed) in current.iter() {
                let distance = s - vehicle.s_along_lane;
                if distance >= 0.0 && distance < gap {
                    (gap, leader_speed) = (distance, speed);
                }
            }
            preceding = Some(original);
            // A leader just beyond a section boundary is still ahead of us.
            if let [next] = lane.successors.as_slice()
                && let Some(&(_, first, speed)) =
                    occupants[*next].iter().min_by(|a, b| a.1.total_cmp(&b.1))
            {
                let distance = lane.length - original.s_along_lane + first;
                if distance < gap {
                    (gap, leader_speed) = (distance, speed);
                }
            }
            let free_distance = (gap - hard_gap).max(0.0);
            let mut stop_line = red_or_yellow_stop(lane, &signals);
            if parameters.keep_clear
                && !lane.is_junction_lane
                && !lane.successors.is_empty()
                && lane
                    .successors
                    .iter()
                    .all(|&next| !self.junction_route_open(next, &occupants))
            {
                let junction_stop = (lane.length - SIGNAL_STOP_MARGIN).max(0.0);
                stop_line = Some(stop_line.map_or(junction_stop, |stop| stop.min(junction_stop)));
            }
            let signal_distance =
                stop_line.map_or(f64::INFINITY, |stop| (stop - vehicle.s_along_lane).max(0.0));
            let hazard_distance = self
                .hazards
                .iter()
                .filter_map(|hazard| {
                    hazard.stop_distance(
                        original.pose,
                        self.config.vehicle_length,
                        self.config.vehicle_width,
                        height,
                    )
                })
                .min_by(f64::total_cmp)
                .unwrap_or(f64::INFINITY);
            let yield_distance = self
                .pedestrian_yield_distance(original, &pedestrians)
                .min(self.conflict_stop_distance(original, &occupants))
                .min(hazard_distance);
            let mut stop_distance = signal_distance.min(yield_distance);
            if self.ego_external_physics {
                let ego = &self.vehicles[0];
                let preview = SweptObbSafetyFilter {
                    footprint: rect,
                    clearance: safety_clearance,
                    height,
                    vehicles: &BTreeMap::from([(ego.id, ego.pose)]),
                    pedestrians: &[],
                    hazards: &[],
                };
                let braking = parameters.comfort_decel * friction;
                let end = (vehicle.s_along_lane
                    + 0.4 * original.speed
                    + original.speed.powi(2) / (2.0 * braking))
                    .min(lane.length);
                if let Some((_, _, distance)) = preview.clip(
                    &self.network,
                    original,
                    &[(lane.index, vehicle.s_along_lane, end)],
                )? {
                    stop_distance = stop_distance.min(distance);
                }
            }
            // Virtual leaders sit one standstill gap beyond the intended stop line.
            let nominal_speed = model
                .next_speed_with_params(
                    parameters,
                    original.speed,
                    cruise,
                    (gap - self.config.vehicle_length, leader_speed),
                    friction,
                    dt,
                )
                .min(model.next_speed_with_params(
                    parameters,
                    original.speed,
                    cruise,
                    (stop_distance + parameters.min_gap_m, 0.0),
                    friction,
                    dt,
                ));
            vehicle.speed = nominal_speed;
            if profile.reaction_delay_s > 0.0 {
                if vehicle.perceived_accel_timer == 0.0 {
                    vehicle.held_accel = ((nominal_speed - original.speed) / dt).clamp(
                        -2.5 * parameters.comfort_decel * friction,
                        parameters.max_accel,
                    );
                    vehicle.perceived_accel_timer = profile.reaction_delay_s;
                }
                vehicle.perceived_accel_timer = (vehicle.perceived_accel_timer - dt).max(0.0);
                vehicle.speed = (original.speed + vehicle.held_accel * dt)
                    .clamp(0.0, cruise.max(original.speed));
                let held_travel = (0.5 * original.speed + 0.5 * vehicle.speed) * dt;
                // Unfiltered braking can override slow perception near a vehicle or stop line.
                if gap - self.config.vehicle_length < 4.0
                    || stop_distance <= 4.0
                    || held_travel >= stop_distance.min(free_distance)
                {
                    vehicle.speed = vehicle.speed.min(nominal_speed);
                }
            }
            // Follow the curve envelope with bounded service braking. Physical
            // conflicts can still demand stronger braking later in the step.
            let curve_braking = parameters.comfort_decel * friction;
            vehicle.speed = vehicle
                .speed
                .min(curve_speed.max(original.speed - curve_braking * dt));
            let accel_limit = original.positive_accel + MAX_ACCEL_JERK * dt;
            vehicle.speed = vehicle.speed.min(original.speed + accel_limit * dt);
            let requested_travel = (0.5 * original.speed + 0.5 * vehicle.speed) * dt;
            let travel = requested_travel.min(free_distance).min(stop_distance);
            let mut limited_by_traffic = gap.is_finite() || stop_distance.is_finite();
            if travel < requested_travel {
                vehicle.speed = 0.0;
            }
            let mut s = vehicle.s_along_lane + travel;
            if !s.is_finite() {
                return Err(parameter_error("dt", "traffic movement is not finite"));
            }
            let mut exited = false;
            let mut lane_start_s = vehicle.s_along_lane;
            let mut path = Vec::new();
            loop {
                let lane = &self.network.driving_lanes[vehicle.lane_index];
                if let Some(stop) = red_or_yellow_stop(lane, &signals) {
                    // If the light changed after the vehicle passed the line, hold its position.
                    limited_by_traffic |= s > stop.max(lane_start_s);
                    s = s.min(stop.max(lane_start_s));
                    if s >= stop {
                        limited_by_traffic = true;
                        vehicle.speed = 0.0;
                    }
                    break;
                }
                if s < lane.length {
                    break;
                }
                if lane.successors.is_empty() {
                    exited = true;
                    s = lane.length;
                    break;
                }
                let mut available = lane.successors.iter().copied().filter(|&next| {
                    !parameters.keep_clear || self.junction_route_open(next, &occupants)
                });
                let open_count = available.clone().count();
                if open_count == 0 && !lane.is_junction_lane {
                    s = (lane.length - SIGNAL_STOP_MARGIN).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let next = if open_count == 0 {
                    lane.successors[(rng.next_u64() % lane.successors.len() as u64) as usize]
                } else {
                    available
                        .nth((rng.next_u64() % open_count as u64) as usize)
                        .expect("available successor")
                };
                if self.lane_conflict_distance(original, next, 0.0, &occupants) <= 0.0 {
                    s = (lane.length - CONFLICT_STOP_MARGIN).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let first = occupants[next]
                    .iter()
                    .map(|&(_, s, _)| s)
                    .min_by(f64::total_cmp);
                if let Some(first) = first
                    && first < hard_gap
                {
                    s = (lane.length - (hard_gap - first)).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let remaining = s - lane.length;
                if remaining == s {
                    return Err(parameter_error(
                        "dt",
                        "traffic movement exceeds lane station precision",
                    ));
                }
                path.push((vehicle.lane_index, lane_start_s, lane.length));
                vehicle.lane_index = next;
                lane_start_s = 0.0;
                let next_limit = self.network.driving_lanes[next].speed_limit;
                if enforce_limit_at_transition || next_limit == 0.0 {
                    vehicle.speed = vehicle.speed.min(next_limit);
                }
                s = if vehicle.speed == 0.0 { 0.0 } else { remaining };
                if let Some(first) = first
                    && s > first - hard_gap
                {
                    s = first - hard_gap;
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                }
            }
            path.push((vehicle.lane_index, lane_start_s, s));
            let safety = SweptObbSafetyFilter {
                footprint: rect,
                clearance: safety_clearance,
                height,
                vehicles: &occupied_poses,
                pedestrians: &pedestrians,
                hazards: &self.hazards,
            };
            let clipped = safety.clip(&self.network, original, &path)?;
            if let Some((lane, station, distance)) = clipped {
                exited = false;
                vehicle.lane_index = lane;
                s = station;
                vehicle.speed = vehicle
                    .speed
                    .min((2.0 * distance / dt - original.speed).max(0.0));
            }
            if exited {
                occupied_poses.remove(&vehicle.id);
                despawned_count += 1;
            } else {
                vehicle.s_along_lane = s;
                vehicle.pose = self.network.sample_lane_pose(vehicle.lane_index, s)?;
                vehicle.positive_accel = ((vehicle.speed - original.speed) / dt).max(0.0);
                vehicle.brake_light = clipped.is_some()
                    || (vehicle.speed - original.speed) / dt < -0.5
                    || (limited_by_traffic
                        && vehicle.speed < 0.35
                        && vehicle.speed <= original.speed);
                let turn = lookahead_turn(&self.network, &vehicle)?;
                vehicle.left_blinker = turn > TURN_SIGNAL_ANGLE;
                vehicle.right_blinker = turn < -TURN_SIGNAL_ANGLE;
                occupants[vehicle.lane_index].push((
                    vehicle.id,
                    vehicle.s_along_lane,
                    vehicle.speed,
                ));
                occupied_poses.insert(vehicle.id, vehicle.pose);
                vehicles.push(vehicle);
            }
        }
        vehicles.sort_unstable_by_key(|vehicle| vehicle.id);

        let mut spawned_count = 0;
        let entries = &self.network.entry_lanes;
        if !entries.is_empty() && vehicles.len() < self.config.target_vehicle_count {
            let start = (rng.next_u64() % entries.len() as u64) as usize;
            for &lane_index in entries[start..].iter().chain(&entries[..start]) {
                if vehicles.len() == self.config.target_vehicle_count {
                    break;
                }
                if occupants[lane_index]
                    .iter()
                    .all(|&(_, s, _)| s >= clearance)
                {
                    let candidate = spawn_vehicle(
                        &self.network,
                        &self.curve_limits,
                        self.config,
                        next_entity_id,
                        lane_index,
                        0.0,
                    )?;
                    if !spawn_is_clear(self.config, candidate.pose, &vehicles)
                        || self
                            .hazards
                            .iter()
                            .any(|hazard| hazard.overlaps(candidate.pose, rect, height))
                    {
                        continue;
                    }
                    occupants[lane_index].push((next_entity_id, 0.0, candidate.speed));
                    vehicles.push(candidate);
                    next_entity_id += 1;
                    spawned_count += 1;
                }
            }
        }
        let mut still_overlapping = HashSet::new();
        if let Some((ego, others)) = vehicles.split_first() {
            let same_ego = self
                .vehicles
                .first()
                .is_some_and(|previous| previous.id == ego.id);
            let overlapping = |pose: Pose3, footprint, other_height| {
                !are_vertically_separated(
                    ego.pose.position.z,
                    height,
                    pose.position.z,
                    other_height,
                ) && footprints_overlap(rect, ego.pose, footprint, pose)
            };
            let cars = others
                .iter()
                .filter(|other| overlapping(other.pose, rect, height))
                .map(|other| (other.id, other.pose.position, true));
            let pedestrians = pedestrians
                .iter()
                .filter(|other| {
                    overlapping(
                        other.pose,
                        Footprint::Circle {
                            radius: NetworkPedestrian::RADIUS,
                        },
                        NetworkPedestrian::HEIGHT,
                    )
                })
                .map(|other| (other.id, other.pose.position, true));
            let hazards = self
                .hazards
                .iter()
                .filter(|hazard| {
                    hazard.kind.locks_external_ego() && hazard.overlaps(ego.pose, rect, height)
                })
                .map(|hazard| (hazard.id, hazard.pose.position, self.ego_external_physics));
            for (other_id, point, can_trigger) in cars.chain(pedestrians).chain(hazards) {
                if same_ego && self.cleared_contact_ids.contains(&other_id) {
                    still_overlapping.insert(other_id);
                } else if can_trigger && self.ego_contact.is_none() {
                    let a = ego.pose.position;
                    self.ego_contact = Some(ActiveContact {
                        id: ContactId(1),
                        first: EntityId(ego.id),
                        second: EntityId(other_id),
                        contact_point: Some(Vec3::new(
                            a.x.midpoint(point.x),
                            a.y.midpoint(point.y),
                            a.z.midpoint(point.z),
                        )),
                    });
                }
            }
        }
        self.cleared_contact_ids = still_overlapping;
        self.signals = signals;
        self.rng = rng;
        self.next_entity_id = next_entity_id;
        self.total_spawned += spawned_count as u64;
        self.total_despawned += despawned_count as u64;
        self.vehicles = vehicles;
        self.pedestrians = pedestrians;
        Ok(TrafficStepStats {
            active_count: self.vehicles.len(),
            spawned_count,
            despawned_count,
        })
    }

    fn advance_pedestrians(
        &self,
        signals: &SignalController,
        dt: f64,
    ) -> Result<Vec<NetworkPedestrian>, CoreError> {
        let travel = NetworkPedestrian::WALK_SPEED * dt;
        let mut pedestrians = self.pedestrians.clone();
        for pedestrian in &mut pedestrians {
            let sidewalk = &self.sidewalks[pedestrian.sidewalk_index];
            match pedestrian.behavior {
                PedestrianBehaviorState::SidewalkWalk { .. } => {
                    let s = pedestrian.s_along_path;
                    let direction = pedestrian.direction;
                    let next = self
                        .pedestrian_crossings
                        .iter()
                        .enumerate()
                        .filter_map(|(id, crossing)| {
                            let station = crossing
                                .as_ref()?
                                .sidewalks
                                .iter()
                                .find(|&&(index, _)| index == pedestrian.sidewalk_index)?
                                .1;
                            let distance = (station - s) * direction;
                            (distance > 1e-8 && distance <= travel)
                                .then_some((id, station, distance))
                        })
                        .min_by(|a, b| a.2.total_cmp(&b.2));
                    if let Some((id, station, _)) = next {
                        pedestrian.s_along_path = station;
                        pedestrian.pose = sidewalk.pose(station, direction)?;
                        pedestrian.speed = 0.0;
                        pedestrian.behavior = PedestrianBehaviorState::WaitingAtCrosswalk {
                            crosswalk_id: id as u32,
                        };
                    } else {
                        let next = (s + direction * travel).clamp(0.0, sidewalk.length());
                        if next == 0.0 || next == sidewalk.length() {
                            pedestrian.direction = -direction;
                        }
                        pedestrian.s_along_path = next;
                        pedestrian.pose = sidewalk.pose(next, pedestrian.direction)?;
                        pedestrian.speed =
                            ((next - s).abs() / dt).min(NetworkPedestrian::WALK_SPEED);
                    }
                }
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                    let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    if signals.color(crossing.group) != SignalColor::Green
                        || !self.crosswalk_clear(crosswalk_id)
                    {
                        continue;
                    }
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    let target = if from_start {
                        crossing.path.points.last()
                    } else {
                        crossing.path.points.first()
                    }
                    .expect("crossing has endpoints")
                    .xy();
                    pedestrian.s_along_path = 0.0;
                    pedestrian.behavior = PedestrianBehaviorState::Crossing {
                        crosswalk_id,
                        target,
                    };
                }
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => {
                    let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    let end = crossing.path.length();
                    let progress = (pedestrian.s_along_path + travel).min(end);
                    pedestrian.speed = ((progress - pedestrian.s_along_path) / dt)
                        .min(NetworkPedestrian::WALK_SPEED);
                    if progress == end {
                        let (index, station) = crossing.sidewalks[usize::from(from_start)];
                        let sidewalk = &self.sidewalks[index];
                        pedestrian.sidewalk_index = index;
                        pedestrian.s_along_path = station;
                        pedestrian.direction = if station <= 0.5 * sidewalk.length() {
                            1.0
                        } else {
                            -1.0
                        };
                        pedestrian.pose = sidewalk.pose(station, pedestrian.direction)?;
                        pedestrian.behavior = PedestrianBehaviorState::SidewalkWalk {
                            waypoint_index: index,
                        };
                    } else {
                        let (s, direction) = if from_start {
                            (progress, 1.0)
                        } else {
                            (end - progress, -1.0)
                        };
                        pedestrian.s_along_path = progress;
                        pedestrian.pose = crossing.path.pose(s, direction)?;
                    }
                }
                PedestrianBehaviorState::Jaywalking { .. } => {
                    unreachable!("OpenDRIVE pedestrians follow marked routes")
                }
            }
        }
        Ok(pedestrians)
    }

    fn crosswalk_clear(&self, crosswalk_id: u32) -> bool {
        let crossing = self.pedestrian_crossings[crosswalk_id as usize]
            .as_ref()
            .expect("pedestrian crosses only connected routes");
        let car = Footprint::Rectangle {
            length: self.config.vehicle_length,
            width: self.config.vehicle_width,
        };
        // Check the sidewalk connectors as well as the painted part of the crossing.
        crossing.path.points.windows(2).all(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let strip = Footprint::Rectangle {
                length: dx.hypot(dy) + 2.0 * NetworkPedestrian::RADIUS,
                width: 2.0 * NetworkPedestrian::RADIUS,
            };
            let pose = Pose3 {
                position: blend_point(a, b, 0.5),
                yaw: dy.atan2(dx),
                ..Pose3::default()
            };
            !self.vehicles.iter().any(|vehicle| {
                !are_vertically_separated(
                    a.z.min(b.z),
                    NetworkPedestrian::HEIGHT + (a.z - b.z).abs(),
                    vehicle.pose.position.z,
                    self.config.vehicle_height,
                ) && footprints_overlap(strip, pose, car, vehicle.pose)
            })
        })
    }

    fn junction_route_open(&self, entrance: usize, occupants: &[Vec<(u64, f64, f64)>]) -> bool {
        if !self.network.driving_lanes[entrance].is_junction_lane {
            return true;
        }
        let mut pending = vec![entrance];
        let mut visited = BTreeSet::new();
        while let Some(index) = pending.pop() {
            if !visited.insert(index) {
                continue;
            }
            let lane = &self.network.driving_lanes[index];
            if lane.is_junction_lane {
                if lane.successors.is_empty() {
                    return true;
                }
                pending.extend(lane.successors.iter().copied());
            } else if !occupants[index].iter().any(|&(_, station, speed)| {
                station < self.config.vehicle_length + 2.5 && speed < 0.35
            }) {
                return true;
            }
        }
        false
    }

    fn conflict_stop_distance(
        &self,
        vehicle: &NetworkVehicle,
        occupants: &[Vec<(u64, f64, f64)>],
    ) -> f64 {
        let lane = &self.network.driving_lanes[vehicle.lane_index];
        let mut distance =
            self.lane_conflict_distance(vehicle, lane.index, vehicle.s_along_lane, occupants);
        let remaining = lane.length - vehicle.s_along_lane;
        if let [next] = lane.successors.as_slice()
            && remaining < CROSS_LANE_RANGE_M
        {
            distance = distance
                .min(remaining + self.lane_conflict_distance(vehicle, *next, 0.0, occupants));
        }
        distance.max(0.0)
    }

    fn lane_conflict_distance(
        &self,
        vehicle: &NetworkVehicle,
        lane_index: usize,
        station: f64,
        occupants: &[Vec<(u64, f64, f64)>],
    ) -> f64 {
        let mut distance = f64::INFINITY;
        for zone in self.network.lane_conflicts(lane_index) {
            if zone.my_s_enter - station > CROSS_LANE_RANGE_M {
                break;
            }
            if station > zone.my_s_exit {
                continue;
            }
            let stop = zone.my_s_enter - CONFLICT_STOP_MARGIN;
            let inside = vehicle.lane_index == lane_index && station > stop;
            let priority = (
                !inside,
                !self.network.driving_lanes[vehicle.lane_index].is_junction_lane,
                vehicle.id,
            );
            let other_lane = &self.network.driving_lanes[zone.other_lane];
            if occupants[zone.other_lane].iter().any(|&(id, s, _)| {
                let other_stop = zone.other_s_enter - CONFLICT_STOP_MARGIN;
                s >= zone.other_s_enter - CROSS_LANE_RANGE_M
                    && s <= zone.other_s_exit
                    && (s <= other_stop, !other_lane.is_junction_lane, id) < priority
            }) {
                distance = distance.min(stop - station);
            }
        }
        distance
    }

    fn pedestrian_yield_distance(
        &self,
        vehicle: &NetworkVehicle,
        pedestrians: &[NetworkPedestrian],
    ) -> f64 {
        let position = vehicle.pose.position;
        let (sin, cos) = vehicle.pose.yaw.sin_cos();
        let half_length = self.config.vehicle_length * 0.5;
        let half_width = self.config.vehicle_width * 0.5;
        let mut distance = f64::INFINITY;
        for pedestrian in pedestrians {
            if are_vertically_separated(
                position.z,
                self.config.vehicle_height,
                pedestrian.pose.position.z,
                NetworkPedestrian::HEIGHT,
            ) {
                continue;
            }
            let dx = pedestrian.pose.position.x - position.x;
            let dy = pedestrian.pose.position.y - position.y;
            let forward = dx * cos + dy * sin;
            let lateral = dy * cos - dx * sin;
            let buffer = half_length + NetworkPedestrian::RADIUS + CROSS_LANE_MARGIN_M;
            if (0.0..CROSS_LANE_RANGE_M).contains(&forward) && lateral.abs() <= half_width + 0.6 {
                distance = distance.min((forward - buffer).max(0.0));
            }
            let PedestrianBehaviorState::Crossing { crosswalk_id, .. } = pedestrian.behavior else {
                continue;
            };
            let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                .as_ref()
                .expect("pedestrian crosses only connected routes");
            let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
            let progress = pedestrian.s_along_path;
            let end = crossing.path.length();
            for (index, pair) in crossing.path.points.windows(2).enumerate() {
                let (a, b, start, finish) = if from_start {
                    (
                        pair[0],
                        pair[1],
                        crossing.path.stations[index],
                        crossing.path.stations[index + 1],
                    )
                } else {
                    (
                        pair[1],
                        pair[0],
                        end - crossing.path.stations[index + 1],
                        end - crossing.path.stations[index],
                    )
                };
                if finish <= progress {
                    continue;
                }
                let a = if start <= progress {
                    pedestrian.pose.position
                } else {
                    a
                };
                let walk_length = (b.x - a.x).hypot(b.y - a.y);
                if walk_length == 0.0 {
                    continue;
                }
                let (walk_cos, walk_sin) = ((b.x - a.x) / walk_length, (b.y - a.y) / walk_length);
                let across = cos * walk_sin - sin * walk_cos;
                if across.abs() <= 0.35 {
                    continue;
                }
                let (dx, dy) = (a.x - position.x, a.y - position.y);
                let lateral = dy * cos - dx * sin;
                let walk_station = -lateral / across;
                let station =
                    dx * cos + dy * sin + walk_station * (cos * walk_cos + sin * walk_sin);
                if (0.0..CROSS_LANE_RANGE_M).contains(&station)
                    && (0.0..=walk_length).contains(&walk_station)
                {
                    distance = distance.min((station - buffer).max(0.0));
                }
            }
        }
        distance
    }

    pub fn network(&self) -> &RoadNetwork {
        &self.network
    }

    pub fn vehicles(&self) -> &[NetworkVehicle] {
        &self.vehicles
    }

    pub fn pedestrians(&self) -> &[NetworkPedestrian] {
        &self.pedestrians
    }

    pub fn total_spawned(&self) -> u64 {
        self.total_spawned
    }

    pub fn total_despawned(&self) -> u64 {
        self.total_despawned
    }

    pub fn signal_snapshot(&self) -> SignalSnapshot {
        self.signals.snapshot()
    }

    pub fn set_signal_override(
        &mut self,
        group: SignalGroup,
        color: Option<crate::signal::SignalColor>,
    ) {
        self.signals.set_override(group, color);
    }

    pub fn ego_external_physics(&self) -> bool {
        self.ego_external_physics
    }

    pub fn ego_contact_active(&self) -> bool {
        self.ego_contact()
    }

    pub fn ego_contact(&self) -> bool {
        self.ego_contact.is_some()
    }

    pub fn ego_contact_other_id(&self) -> Option<u64> {
        self.ego_contact.map(|contact| contact.second.0)
    }

    pub fn ego_contact_record(&self) -> Option<ActiveContact> {
        self.ego_contact
    }

    pub fn environment(&self) -> &EnvironmentState {
        &self.environment
    }

    pub fn set_environment(&mut self, environment: EnvironmentState) -> Result<(), CoreError> {
        environment.validate()?;
        self.environment = environment;
        Ok(())
    }

    pub fn set_surface_patches(&mut self, patches: Vec<SurfacePatch>) -> Result<(), CoreError> {
        for patch in &patches {
            patch.validate()?;
        }
        self.surface_patches = patches;
        Ok(())
    }

    pub fn effective_friction_at(&self, pos: Vec3) -> f64 {
        self.environment
            .effective_friction_at(pos, &self.surface_patches)
    }

    pub fn hazards(&self) -> &[RoadHazard] {
        &self.hazards
    }

    pub fn spawn_road_hazard(
        &mut self,
        kind: HazardKind,
        position: Vec3,
        yaw: f64,
    ) -> Result<u64, CoreError> {
        let id = self.next_entity_id;
        let hazard = RoadHazard::new(id, kind, position, yaw)?;
        self.hazards.push(hazard);
        self.next_entity_id += 1;
        Ok(id)
    }

    pub fn spawn_hazard_ahead_of_ego(
        &mut self,
        kind: HazardKind,
        distance_m: f64,
    ) -> Result<u64, CoreError> {
        let ego = self
            .vehicles
            .first()
            .ok_or_else(|| ego_transition_error("no ego vehicle"))?
            .pose;
        let position = RoadHazard::position_ahead(ego, distance_m)?;
        self.spawn_road_hazard(kind, position, ego.yaw)
    }

    pub fn clear_road_hazards(&mut self) {
        for hazard in &self.hazards {
            self.cleared_contact_ids.remove(&hazard.id);
        }
        if self.ego_contact.is_some_and(|contact| {
            self.hazards
                .iter()
                .any(|hazard| hazard.id == contact.second.0)
        }) {
            self.ego_contact = None;
        }
        self.hazards.clear();
    }

    /// Toggle external Jolt physics control for the ego vehicle (`vehicles[0]`).
    pub fn set_ego_external_physics(&mut self, enabled: bool) -> Result<(), CoreError> {
        let ego = self
            .vehicles
            .first_mut()
            .ok_or_else(|| ego_transition_error("no ego vehicle"))?;
        if self.ego_external_physics && !enabled {
            let lane = &self.network.driving_lanes[ego.lane_index];
            let s = ego.s_along_lane.clamp(0.0, lane.length);
            ego.pose = self.network.sample_lane_pose(ego.lane_index, s)?;
            ego.s_along_lane = s;
            ego.speed = ego.speed.min(lane.speed_limit);
            ego.held_accel = 0.0;
            ego.perceived_accel_timer = 0.0;
            ego.positive_accel = 0.0;
        }
        if enabled {
            ego.brake_light = false;
            ego.left_blinker = false;
            ego.right_blinker = false;
        }
        self.ego_external_physics = enabled;
        Ok(())
    }

    /// Sync ego vehicle 3D pose and linear velocity from external Jolt physics.
    /// Rejects non-finite values and requires `ego_external_physics == true`.
    pub fn sync_ego_pose(&mut self, pose: Pose3, linear_velocity: Vec3) -> Result<(), CoreError> {
        if !self.ego_external_physics {
            return Err(ego_transition_error("ego external physics is disabled"));
        }
        let ego = self
            .vehicles
            .first_mut()
            .ok_or_else(|| ego_transition_error("no ego vehicle"))?;
        pose.validate_finite("pose")?;
        linear_velocity.validate_finite("linear_velocity")?;
        let speed = ensure_finite("speed", linear_velocity.x.hypot(linear_velocity.y))?;
        ego.pose = pose;
        ego.speed = speed;
        Ok(())
    }

    /// Explicitly clear an active ego contact lock.
    pub fn clear_ego_contact(&mut self) -> Result<(), CoreError> {
        let Some(contact) = self.ego_contact.take() else {
            return Err(ego_transition_error("no active ego contact"));
        };
        self.cleared_contact_ids.insert(contact.second.0);
        Ok(())
    }

    pub fn set_traffic_model(&mut self, preset: TrafficModelPreset) {
        self.config.traffic_model = preset;
        self.traffic_model_params = preset.default_params();
    }

    pub fn set_traffic_model_with_params(
        &mut self,
        preset: TrafficModelPreset,
        params: TrafficModelParams,
    ) -> Result<(), CoreError> {
        params.validate()?;
        self.config.traffic_model = preset;
        self.traffic_model_params = params;
        Ok(())
    }

    pub fn traffic_model_params(&self) -> TrafficModelParams {
        self.traffic_model_params
    }

    pub fn traffic_model(&self) -> TrafficModelPreset {
        self.config.traffic_model
    }

    pub fn traffic_heterogeneity(&self) -> f64 {
        self.config.heterogeneity
    }

    pub fn set_traffic_heterogeneity(&mut self, heterogeneity: f64) -> Result<(), CoreError> {
        validate_heterogeneity(heterogeneity)?;
        if heterogeneity != self.config.heterogeneity {
            self.config.heterogeneity = heterogeneity;
            for vehicle in &mut self.vehicles {
                vehicle.driver_profile = sample_driver_profile(vehicle.id, heterogeneity);
                vehicle.perceived_accel_timer = vehicle.driver_profile.reaction_delay_s;
                vehicle.held_accel = 0.0;
            }
        }
        Ok(())
    }
}

fn ego_transition_error(reason: &str) -> CoreError {
    CoreError::InvalidStateTransition {
        entity_id: None,
        reason: reason.to_owned(),
    }
}

fn curve_speed_limits(lane: &DirectedLane) -> Vec<f64> {
    let mut limits = vec![f64::INFINITY; lane.polyline.len()];
    for (index, points) in lane.polyline.windows(3).enumerate() {
        let (a, b, c) = (points[0], points[1], points[2]);
        let u = Vec2::new(b.x - a.x, b.y - a.y);
        let v = Vec2::new(c.x - b.x, c.y - b.y);
        let chord = (c.x - a.x).hypot(c.y - a.y);
        let product = u.length() * v.length() * chord;
        if product > 0.0 {
            // Inverse radius of the circle through three consecutive XY samples.
            let curvature = 2.0 * (u.x * v.y - u.y * v.x).abs() / product;
            if curvature > 1e-6 {
                limits[index + 1] = (COMFORT_LATERAL_ACCEL / curvature).sqrt();
            }
        }
    }
    if limits.len() > 2 {
        limits[0] = limits[1];
        let last = limits.len() - 1;
        limits[last] = limits[last - 1];
    }
    limits
}

fn curve_approach_speed(lane: &DirectedLane, limits: &[f64], station: f64, offset: f64) -> f64 {
    let spacing = lane.length / (limits.len() - 1) as f64;
    let start = ((station / spacing) as usize).min(limits.len() - 1);
    let mut target = f64::INFINITY;
    for (index, &limit) in limits.iter().enumerate().skip(start) {
        let distance = offset + (index as f64 * spacing - station).max(0.0);
        if distance > CURVE_LOOKAHEAD_M {
            break;
        }
        target = target.min((limit.powi(2) + 2.0 * CURVE_APPROACH_DECEL * distance).sqrt());
    }
    target
}

fn lookahead_turn(network: &RoadNetwork, vehicle: &NetworkVehicle) -> Result<f64, CoreError> {
    const LOOKAHEAD: f64 = 12.0;
    let lane = &network.driving_lanes[vehicle.lane_index];
    let remaining = lane.length - vehicle.s_along_lane;
    if remaining < LOOKAHEAD && !lane.successors.is_empty() {
        let (mut leftmost, mut rightmost) = (f64::NEG_INFINITY, f64::INFINITY);
        for &next in &lane.successors {
            let station = (LOOKAHEAD - remaining).min(network.driving_lanes[next].length);
            let ahead = network.sample_lane_pose(next, station)?;
            let turn = normalize_angle(ahead.yaw - vehicle.pose.yaw);
            leftmost = leftmost.max(turn);
            rightmost = rightmost.min(turn);
        }
        if rightmost > TURN_SIGNAL_ANGLE {
            return Ok(rightmost);
        }
        if leftmost < -TURN_SIGNAL_ANGLE {
            return Ok(leftmost);
        }
    }
    let ahead =
        network.sample_lane_pose(lane.index, vehicle.s_along_lane + LOOKAHEAD.min(remaining))?;
    Ok(normalize_angle(ahead.yaw - vehicle.pose.yaw))
}

fn spawn_pedestrians(
    sidewalks: &[WalkingPath],
    crossings: &[Option<PedestrianCrossing>],
    seed: u64,
    next_id: &mut u64,
) -> Result<Vec<NetworkPedestrian>, CoreError> {
    if u32::try_from(crossings.len()).is_err() {
        return Err(map_error("too many crosswalks"));
    }
    let mut rng = DeterministicRng::from_seed_and_entity(seed, u64::MAX);
    let mut candidates = Vec::new();
    for (index, sidewalk) in sidewalks.iter().enumerate() {
        if sidewalk.length() >= 6.0 {
            let entrance = crossings
                .iter()
                .flatten()
                .flat_map(|crossing| crossing.sidewalks)
                .find(|&(sidewalk_index, _)| sidewalk_index == index)
                .map(|(_, station)| station);
            candidates.push((entrance.is_none(), rng.next_u64(), index, entrance));
        }
    }
    candidates.sort_unstable_by_key(|&(unconnected, rank, index, _)| (unconnected, rank, index));
    candidates
        .into_iter()
        .take(10)
        .map(|(_, _, index, entrance)| {
            let sidewalk = &sidewalks[index];
            let length = sidewalk.length();
            let prefer_forward = rng.next_f64() < 0.5;
            let (s, direction) = if let Some(entrance) = entrance {
                let direction = if length - entrance < 1.0 || (entrance >= 1.0 && prefer_forward) {
                    1.0
                } else {
                    -1.0
                };
                let space = if direction > 0.0 {
                    entrance
                } else {
                    length - entrance
                };
                let distance = rng.next_range_f64(1.0, 4.0).min(space);
                (entrance - direction * distance, direction)
            } else {
                (
                    rng.next_range_f64(0.0, length),
                    if prefer_forward { 1.0 } else { -1.0 },
                )
            };
            let pose = sidewalk.pose(s, direction)?;
            let id = *next_id;
            *next_id += 1;
            Ok(NetworkPedestrian {
                id,
                pose,
                speed: NetworkPedestrian::WALK_SPEED,
                behavior: PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: index,
                },
                sidewalk_index: index,
                s_along_path: s,
                direction,
            })
        })
        .collect()
}

fn spawn_is_clear(config: TrafficFlowConfig, pose: Pose3, vehicles: &[NetworkVehicle]) -> bool {
    let footprint = Footprint::Rectangle {
        length: config.vehicle_length + 0.6,
        width: config.vehicle_width + 0.2,
    };
    vehicles.iter().all(|other| {
        are_vertically_separated(
            pose.position.z,
            config.vehicle_height,
            other.pose.position.z,
            config.vehicle_height,
        ) || !footprints_overlap(footprint, pose, footprint, other.pose)
    })
}

fn validate_heterogeneity(heterogeneity: f64) -> Result<(), CoreError> {
    ensure_finite("heterogeneity", heterogeneity)?;
    if !(0.0..=1.0).contains(&heterogeneity) {
        return Err(parameter_error("heterogeneity", "must be in [0, 1]"));
    }
    Ok(())
}

fn spawn_vehicle(
    network: &RoadNetwork,
    curve_limits: &[Vec<f64>],
    config: TrafficFlowConfig,
    id: u64,
    lane_index: usize,
    s: f64,
) -> Result<NetworkVehicle, CoreError> {
    let pose = network.sample_lane_pose(lane_index, s)?;
    let driver_profile = sample_driver_profile(id, config.heterogeneity);
    let lane = &network.driving_lanes[lane_index];
    let speed = lane
        .speed_limit
        .min(config.cruise_speed_mps * driver_profile.speed_scale)
        .min(curve_approach_speed(
            lane,
            &curve_limits[lane_index],
            s,
            0.0,
        ));
    Ok(NetworkVehicle {
        id,
        lane_index,
        s_along_lane: s,
        speed,
        pose,
        driver_profile,
        perceived_accel_timer: driver_profile.reaction_delay_s,
        held_accel: 0.0,
        positive_accel: 0.0,
        brake_light: false,
        left_blinker: false,
        right_blinker: false,
    })
}
