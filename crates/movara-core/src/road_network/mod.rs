//! Runtime directed road network built from OpenDRIVE, with open-boundary traffic flow management
//! and 3D elevation separation checks.

mod braking;
pub use braking::BrakeConfig;
pub mod carla;
mod cyclists;
mod geometry;
pub use geometry::DEFAULT_SPEED_LIMIT_MPS;
mod joins;
pub use joins::LaneJoin;
mod corners;
pub use corners::JunctionCorner;
mod surfaces;
pub use surfaces::{RoadMarking, RoadSurface};
mod lane_change;
mod lane_permissions;
mod lateral;
pub use lane_permissions::MergeWindow;
pub mod demand;
pub mod population;
use population::Population;
mod navigation;
mod routing;
pub use routing::{MotorRoute, MotorTrip, RoutePolicy, TripEvent};
mod pedestrians;
mod turn_permissions;
mod walk_area;
mod walking;
pub use navigation::{SidewalkPosition, WalkExit, WalkLeg, WalkRoute};
pub use walking::{PedestrianModel, PedestrianPace};
mod scenario;
mod sign_conditions;
mod signs;
pub(crate) use pedestrians::sudden_cross_priority;
pub use sign_conditions::{ConditionalSign, SignCalendar, SignWindow, SignalIndications};
mod impacts;
mod native;
mod spatial;
mod traffic;
mod waiting;
pub use waiting::{WaitCause, WaitStep, WaitTrace};
mod visibility;
pub use impacts::NativeImpact;
pub use native::{NativeConfig, NativeObservation, NativeStep};
pub use visibility::PerceptionConfig;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::conflict_graph::{ConflictGraph, ConflictZone};
use crate::contact::ActiveContact;
use crate::entity::{
    ControlMode, EntityId, EntityKind, EntitySnapshot, Footprint, MotionStatus,
    PedestrianBehaviorState,
};
use crate::environment::{EnvironmentState, HazardKind, RoadHazard, SurfacePatch};
use crate::error::{CoreError, ensure_finite};
use crate::math::{DeterministicRng, Pose3, Vec3};
use crate::road_layout::map_error;
use crate::signal::{SignalGroup, SignalSnapshot};
use crate::signal_control::{
    ApproachDirection, JunctionSignalController, JunctionSignalOverride, JunctionSignalSnapshot,
    JunctionTiming, SignalControllerConfig,
};
use crate::traffic_model::{DriverProfile, TrafficModelParams, TrafficModelPreset};

pub use geometry::are_vertically_separated;
use geometry::{curve_speed_limits, positive_parameter, validate_speed_limit};
use pedestrians::{PedestrianCrossing, WalkingPath, connect_crosswalk, spawn_pedestrians};
use traffic::{FOLLOW_MARGIN_M, spawn_is_clear, spawn_vehicle, validate_heterogeneity};

const CROSS_LANE_RANGE_M: f64 = 12.5;

/// Unique key tracing a directed lane back to its OpenDRIVE source road, laneSection, and lane ID.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LaneKey {
    /// The secondary traversal of a bidirectional lane. Both traversals share one surface.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opposite: bool,
    pub road_id: String,
    pub section_index: usize,
    pub lane_id: i32,
}

/// One directed drivable lane segment sampled along its actual travel direction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectedLane {
    pub index: usize,
    pub key: LaneKey,
    /// Reverse traversal on the same physical strip, never a passing lane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opposing_lane: Option<usize>,
    path: crate::road_layout::LanePath,
    distances: crate::road_layout::LaneDistances,
    /// Plan-view centerline arc length at each polyline vertex.
    pub stations: Vec<f64>,
    pub is_junction_lane: bool,
    /// Both paths in a shared taper refer to the same outer lane.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper_lane: Option<i32>,
    /// Junction containing this connector, independent of any signal controller.
    #[serde(default)]
    pub junction_id: Option<u64>,
    #[serde(default)]
    pub bicycle_only: bool,
    /// Plan-view arc length in metres from entry to drivable exit.
    pub length: f64,
    /// Reference-line station at directed lane entry.
    #[serde(default)]
    pub road_s_start: f64,
    #[serde(default = "default_road_s_direction")]
    pub road_s_direction: f64,
    /// Base limit at the lane entrance (m/s), before posted signs.
    pub speed_limit: f64,
    /// Changes in travel order, as (distance from lane entrance, m/s).
    pub speed_changes: Vec<(f64, f64)>,
    /// Centerline 3D samples ordered in actual travel direction (start = entry, end = exit).
    pub polyline: Vec<Vec3>,
    /// Lane width at each sample point (m).
    pub widths: Vec<f64>,
    /// Upstream directed lane indices.
    pub predecessors: Vec<usize>,
    /// Downstream directed lane indices.
    pub successors: Vec<usize>,
    #[serde(default)]
    pub left_adjacent_lane: Option<usize>,
    /// An ending lane must join this neighbour before the physical taper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_into: Option<usize>,
    #[serde(default)]
    pub right_adjacent_lane: Option<usize>,
    /// Traffic signal group governing the exit stop-line of this lane, if any.
    pub signal_group: Option<SignalGroup>,
    #[serde(default)]
    pub signal_junction_id: Option<u64>,
    #[serde(default)]
    pub approach_direction: Option<ApproachDirection>,
    #[serde(default)]
    pub left_turn_only: bool,
    #[serde(default)]
    pub right_turn_only: bool,
}

fn default_road_s_direction() -> f64 {
    1.0
}

impl DirectedLane {
    pub fn validate_geometry(&self) -> Result<(), CoreError> {
        self.distances.validate(&self.path)?;
        if !matches!(self.road_s_direction, -1.0 | 1.0)
            || self.road_s_start != self.road_at(0.)
            || self.length > self.distances.length()
            || self.stations.len() != self.polyline.len()
            || self.stations.len() < 2
            || self.stations.first() != Some(&0.)
            || self.stations.last() != Some(&self.length)
            || !self.stations.windows(2).all(|p| p[0] < p[1])
        {
            return Err(map_error(format!(
                "Invalid distance table for lane {}",
                self.index
            )));
        }
        Ok(())
    }

    /// Absolute reference-line station at a directed centerline distance.
    pub fn road_station(&self, lane_s: f64) -> Result<f64, CoreError> {
        let s = crate::road_layout::checked_station(lane_s, 0., self.length)?;
        Ok(self.road_at(s))
    }

    /// Directed centerline distance for a station on this part of the road.
    pub fn lane_station(&self, road_s: f64) -> Result<f64, CoreError> {
        let end = self.road_at(self.length);
        let s = crate::road_layout::checked_station(
            road_s,
            self.road_s_start.min(end),
            self.road_s_start.max(end),
        )?;
        Ok(self
            .distances
            .lane_s(s, self.road_s_direction > 0.)
            .clamp(0., self.length))
    }

    fn road_at(&self, lane_s: f64) -> f64 {
        self.distances.road_s(lane_s, self.road_s_direction > 0.)
    }

    /// Parallel lanes share road stations, not centerline distances.
    fn parallel_station(&self, target: &Self, station: f64) -> f64 {
        if self.index == target.index {
            return station;
        }
        target
            .distances
            .lane_s(self.road_at(station), target.road_s_direction > 0.)
            .clamp(0., target.length)
    }

    /// Lane rules override road types, and begin at the exact reference-line station.
    pub fn speed_limit_at(&self, s: f64) -> f64 {
        let count = self
            .speed_changes
            .partition_point(|&(at, _)| at < s || (at == s && self.road_s_direction > 0.));
        if count == 0 {
            self.speed_limit
        } else {
            self.speed_changes[count - 1].1
        }
    }

    // A zero-speed section can hold a stationary actor, but is not a through route.
    fn can_traverse_from(&self, s: f64) -> bool {
        self.can_traverse_as(s, false)
    }

    /// Access over a directed lane interval. Both stations are measured from the lane entrance.
    pub fn permits(&self, participant: &str, from: f64, to: f64) -> Result<bool, CoreError> {
        let start = self.path.section_start;
        Ok(self.path.properties.permits(
            participant,
            self.road_station(from)? - start,
            self.road_station(to)? - start,
        ))
    }

    fn can_traverse_as(&self, s: f64, cyclist: bool) -> bool {
        self.can_traverse_interval(s, self.length, cyclist)
    }

    fn permits_motor_interval(&self, start: f64, end: f64) -> bool {
        !self.bicycle_only && self.can_traverse_interval(start, end, false)
    }

    fn can_traverse_interval(&self, s: f64, end: f64, cyclist: bool) -> bool {
        !self.path.zero_width()
            && (self.path.properties.access.is_empty()
                || self.path.properties.permits(
                    if cyclist { "bicycle" } else { "passengerCar" },
                    self.road_at(s) - self.path.section_start,
                    self.road_at(end) - self.path.section_start,
                ))
            && self.speed_limit_at(s) > 0.
            && !self
                .speed_changes
                .iter()
                .any(|&(at, v)| at >= s && at <= end && v == 0.)
    }

    pub fn validate_speeds(&self) -> Result<(), CoreError> {
        validate_speed_limit(self.speed_limit)?;
        let mut last = 0.;
        for &(at, speed) in &self.speed_changes {
            if !(at > last && at < self.length) {
                return Err(map_error("invalid speed change station"));
            }
            validate_speed_limit(speed)?;
            last = at;
        }
        Ok(())
    }
}

/// A traversable strip across the carriageway or a simple painted rectangle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Crosswalk3D {
    /// Explicit road-object rings in world coordinates, with implicit closing edges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contours: Vec<Vec<Vec3>>,
    /// Ordered three-dimensional samples of the crossing strip, before lateral passing offsets.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub centerline: Vec<Vec3>,
    /// Explicit landing stations on the linked sidewalks, distinct from the strip endpoints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landing_points: Option<[Vec3; 2]>,
    /// Sidewalk indices, ordered from the start to the end of the crossing.
    pub landings: Option<[usize; 2]>,
    pub owner: Option<crate::road_layout::CrossingOwner>,
    pub signal_junction_id: Option<u64>,
    pub signal_group: SignalGroup,
    pub id: String,
    pub center: Vec3,
    pub heading: f64,
    pub length: f64,
    pub width: f64,
}

/// Painted symbols exported as road objects, independent of right-of-way rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PavementMark {
    /// Closed paint polygons, expressed in world coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contours: Vec<Vec<Vec3>>,
    pub kind: crate::road_layout::PavementKind,
    #[serde(default)]
    pub lane_index: Option<usize>,
    #[serde(default)]
    pub road_s: f64,
    pub id: String,
    pub name: String,
    pub center: Vec3,
    pub heading: f64,
    pub length: f64,
    pub width: f64,
}

/// Lane applicability of a signal placed on another road or section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalReference {
    pub road_id: String,
    pub road_s: f64,
    pub lane_indices: Vec<usize>,
}

/// 3D traffic signal marker derived from OpenDRIVE `<signal>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalMarker3D {
    pub stop_line: bool,
    pub id: String,
    pub name: String,
    pub position: Vec3,
    pub heading: f64,
    pub dynamic: bool,
    /// Height of the signal's reference point above the road surface.
    #[serde(default)]
    pub z_offset: f64,
    #[serde(default)]
    pub sign: Option<TrafficSign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditional: Option<ConditionalSign>,
    /// Indices into RoadNetwork::driving_lanes at the signal station.
    #[serde(default)]
    pub lane_indices: Vec<usize>,
    #[serde(default)]
    pub road_s: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<SignalReference>,
    /// Assigned phase group for dynamic traffic lights (`None` for static signs).
    pub signal_group: Option<SignalGroup>,
}

impl SignalMarker3D {
    pub(super) fn placements(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.lane_indices.iter().map(|&id| (id, self.road_s)).chain(
            self.references
                .iter()
                .flat_map(|r| r.lane_indices.iter().map(|&id| (id, r.road_s))),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrafficSign {
    FlashingYellow,
    Stop,
    Yield,
    SpeedLimit { mps: f64 },
    EndSpeedLimit,
}

/// A signalized junction and its incoming/outgoing lane indices, ordered by signal group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalizedJunction {
    pub junction_id: u64,
    #[serde(default)]
    pub signal_heading: f64,
    pub center: Vec3,
    pub ns_entrances: Vec<usize>,
    pub ew_entrances: Vec<usize>,
    #[serde(default)]
    pub ns_left_entrances: Vec<usize>,
    #[serde(default)]
    pub ew_left_entrances: Vec<usize>,
    pub(super) downstream: [Vec<usize>; 2],
    #[serde(default)]
    pub(super) through_downstream: [Vec<usize>; 2],
    #[serde(default)]
    pub(super) left_downstream: [Vec<usize>; 2],
    #[serde(default)]
    pub(super) approach_downstream: [Vec<usize>; 4],
}

impl SignalizedJunction {
    pub fn has_dedicated_left_turn_lanes(&self) -> bool {
        !self.ns_left_entrances.is_empty() || !self.ew_left_entrances.is_empty()
    }
}

/// Endpoint of a sampled sidewalk, in polyline order (not road reference order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SidewalkEnd {
    pub path: usize,
    pub at_end: bool,
}

/// Runtime OpenDRIVE road network ready for simulation and 2D/3D visualization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadNetwork {
    pub name: String,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    pub driving_lanes: Vec<DirectedLane>,
    /// Approach, current lane, next lane. Keep a single physical lane after merges.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    restricted_turns: std::collections::BTreeSet<[usize; 3]>,
    axes: Vec<crate::road_layout::RoadAxis>,
    #[serde(default)]
    pub road_surfaces: Vec<RoadSurface>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub junction_corners: std::collections::BTreeMap<String, Vec<JunctionCorner>>,
    #[serde(default)]
    pub road_markings: Vec<RoadMarking>,
    /// Open-boundary entry lanes have no predecessors and do not start at a junction.
    pub entry_lanes: Vec<usize>,
    /// Open-boundary exit lane indices (`successors.is_empty()`).
    pub exit_lanes: Vec<usize>,
    /// Sidewalk polylines for 2D visualization and pedestrian grounding.
    pub sidewalks: Vec<Vec<Vec3>>,
    pub sidewalk_keys: Vec<LaneKey>,
    /// Undirected connections declared by the source map, ordered and deduplicated.
    pub sidewalk_links: Vec<[SidewalkEnd; 2]>,
    /// Minimum sampled widths along the sidewalk sections, in metres.
    pub sidewalk_widths: Vec<f64>,
    pub crosswalks: Vec<Crosswalk3D>,
    #[serde(default)]
    pub pavement_marks: Vec<PavementMark>,
    pub signals: Vec<SignalMarker3D>,
    #[serde(default)]
    pub signalized_junctions: Vec<SignalizedJunction>,
    #[serde(default)]
    pub junction_centers: std::collections::BTreeMap<u64, Vec3>,
    #[serde(default)]
    conflict_graph: ConflictGraph,
}

impl RoadNetwork {
    /// Two separated spawn points can still be on a head-on course. Follow a
    /// shared strip through section seams, ending at the first one-way lane.
    fn has_oncoming_traffic(&self, lane: usize, occupied: impl Fn(usize) -> bool) -> bool {
        if self.driving_lanes[lane].opposing_lane.is_none() {
            return false;
        }
        let mut pending = vec![lane];
        let mut visited = HashSet::new();
        while let Some(index) = pending.pop() {
            let lane = &self.driving_lanes[index];
            let Some(other) = lane.opposing_lane else {
                continue;
            };
            if !visited.insert(index) {
                continue;
            }
            if occupied(other) {
                return true;
            }
            pending.extend(&lane.successors);
            // A directed link might be declared only for the other traversal.
            pending.extend(
                self.driving_lanes[other]
                    .predecessors
                    .iter()
                    .filter_map(|&i| self.driving_lanes[i].opposing_lane),
            );
        }
        false
    }

    fn usable_successors<'a>(
        &'a self,
        lane: &'a DirectedLane,
        cyclist: bool,
        approach: Option<usize>,
    ) -> impl Iterator<Item = usize> + Clone + 'a {
        // A zero-speed lane can host a parked actor but cannot carry through
        // traffic. An approach without a drivable successor ends the trip.
        let permitted = move |next: usize| {
            let target = &self.driving_lanes[next];
            (!cyclist || target.merge_into.is_none())
                && target.can_traverse_as(0., cyclist)
                && !self.restricted_turns.contains(&[
                    approach.unwrap_or(lane.index),
                    lane.index,
                    next,
                ])
        };
        let dedicated = cyclist
            && lane
                .successors
                .iter()
                .copied()
                .any(|next| permitted(next) && self.driving_lanes[next].bicycle_only);
        let edge_lane = move |next: usize| {
            let lane = &self.driving_lanes[next];
            lane.right_adjacent_lane.is_none()
                && (lane.successors.is_empty()
                    || lane
                        .successors
                        .iter()
                        .any(|&exit| self.driving_lanes[exit].right_adjacent_lane.is_none()))
        };
        let prefer_edge = cyclist
            && !dedicated
            && lane
                .successors
                .iter()
                .copied()
                .any(|next| permitted(next) && edge_lane(next));
        lane.successors.iter().copied().filter(move |&next| {
            permitted(next)
                && self.driving_lanes[next].bicycle_only == dedicated
                && (!prefer_edge || edge_lane(next))
        })
    }

    /// Whether a scheduled motor vehicle may use this entry.
    pub fn is_motor_entry(&self, index: usize) -> bool {
        self.driving_lanes.get(index).is_some_and(|lane| {
            !lane.bicycle_only && lane.can_traverse_from(0.) && self.entry_lanes.contains(&index)
        })
    }

    /// Future lane indices accepted by manual motor routes, in network order.
    pub fn motor_successors<'a>(
        &'a self,
        lane: &'a DirectedLane,
    ) -> impl Iterator<Item = usize> + 'a {
        self.usable_successors(lane, false, None)
    }

    pub fn conflict_graph(&self) -> &ConflictGraph {
        &self.conflict_graph
    }

    pub fn lane_conflicts(&self, lane_index: usize) -> &[ConflictZone] {
        self.conflict_graph.lane_conflicts(lane_index)
    }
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
    /// Explicit cyclist population; the default derives it from suitable roads.
    #[serde(default)]
    pub target_cyclist_count: Option<usize>,
    #[serde(default)]
    pub pedestrian_model: PedestrianModel,
    #[serde(default)]
    pub target_pedestrian_count: Option<usize>,
    /// Spread walkers across sidewalks and let them choose whether to cross.
    /// By default scenarios start near crossings and take the first one.
    #[serde(default)]
    pub ambient_pedestrians: bool,
    #[serde(default)]
    pub native: NativeConfig,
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
            target_cyclist_count: None,
            pedestrian_model: PedestrianModel::default(),
            target_pedestrian_count: None,
            ambient_pedestrians: false,
            native: NativeConfig::default(),
        }
    }
}

/// A signalled lateral maneuver. Progress is zero during the indication lead time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LaneChange {
    pub source_lane: usize,
    pub target_lane: usize,
    pub progress: f64,
    pub duration_s: f64,
    pub(super) signal_lead_s: f64,
}

/// Nearest virtual stopping point considered at the start of a tick.
/// Its presence alone does not imply that the vehicle had to slow down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Signal,
    JunctionQueue,
    SharedLane,
    BlockedExit,
    MergeCourtesy,
    DepartureDelay,
    Pedestrian,
    Conflict,
    Hazard,
    Sign,
    LaneChange,
    ExternalEgo,
}

/// One local policy proposal. Acceleration expires after one tick. A supplied
/// outgoing lane stays selected until the vehicle enters it or the model changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAction {
    pub vehicle_id: u64,
    pub acceleration_mps2: f64,
    pub next_lane_index: Option<usize>,
}

/// Longitudinal decisions for the last automatic step. Speeds are in m/s.
/// Compare with [`NetworkVehicle::speed`] for the executed result.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LongitudinalStep {
    pub native: Option<NativeStep>,
    /// Unconstrained proposal, before road, driver and safety limits.
    pub agent_action: Option<AgentAction>,
    pub start_speed: f64,
    pub leader_id: Option<u64>,
    pub leader_gap_m: Option<f64>,
    pub stop_reason: Option<StopReason>,
    /// Observed entity imposing the nearest stop constraint, when identifiable.
    pub stop_id: Option<u64>,
    pub stop_distance_m: Option<f64>,
    /// Model proposal for real leaders, before virtual stop constraints.
    pub following_speed: f64,
    /// Proposal including virtual stop constraints, before reaction delays.
    pub nominal_speed: f64,
    /// Speed used to request travel after driver and road constraints.
    pub requested_speed: f64,
    pub emergency_braking: bool,
    /// Travel shortened by a leader or stop line before path traversal.
    pub travel_limited: bool,
    pub swept_clipped: bool,
    /// Longitudinal travel before geometric constraints, in metres.
    pub requested_travel_m: f64,
    /// Reductions at the stop or leader bound, lane transitions and final sweep.
    pub travel_limited_m: f64,
    pub path_limited_m: f64,
    pub swept_clipped_m: f64,
}

/// Lightweight deterministic road-following vehicle managed by [`OpenWorldTraffic`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkVehicle {
    #[serde(default)]
    pub planned: Option<usize>,
    pub id: u64,
    #[serde(default = "background_vehicle_kind")]
    pub kind: EntityKind,
    pub lane_index: usize,
    pub s_along_lane: f64,
    pub speed: f64,
    pub pose: Pose3,
    #[serde(default)]
    pub driver_profile: DriverProfile,
    #[serde(default)]
    pub lane_change: Option<LaneChange>,
    #[serde(default)]
    pub lane_change_cooldown_s: f64,
    #[serde(default, skip_serializing)]
    /// Consecutive simulation seconds below 0.15 m/s.
    pub stopped_s: f64,
    /// Equivalent queue time including slow progress between stops.
    #[serde(skip)]
    queue_time_s: f64,
    #[serde(default, skip_serializing)]
    stop_hold: Option<(usize, f64)>,
    #[serde(default, skip_serializing)]
    departure_delay_s: Option<f64>,
    #[serde(default, skip_serializing)]
    planned_successor: Option<usize>,
    #[serde(default, skip_serializing)]
    junction_grant: Option<usize>,
    #[serde(skip)]
    lateral: Option<lateral::Excursion>,
    #[serde(default, skip_serializing)]
    request_since: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approach: Option<usize>,
    #[serde(default)]
    perceived_accel_timer: f64,
    #[serde(default)]
    held_accel: f64,
    #[serde(default)]
    positive_accel: f64,
    #[serde(skip)]
    lc2013: lane_change::LaneChangeMemory,
    #[serde(skip)]
    brake_fraction: f64,
    #[serde(skip)]
    accident: Option<(crate::entity::ContactId, u64)>,
    /// World-frame velocity change after all movement limits, averaged over the last tick.
    #[serde(skip)]
    realized_acceleration: Vec3,
    #[serde(skip)]
    pub longitudinal_step: Option<LongitudinalStep>,
    #[serde(skip)]
    tm: Option<Box<carla::Driver>>,
    #[serde(skip)]
    trip: Option<Box<MotorTrip>>,
    #[serde(default, skip_serializing)]
    yielding_time: f64,
    #[serde(default)]
    pub brake_light: bool,
    #[serde(default)]
    pub left_blinker: bool,
    #[serde(default)]
    pub right_blinker: bool,
}

fn lane_velocity(pose: Pose3, speed: f64) -> Vec3 {
    let (sin, cos) = pose.yaw.sin_cos();
    // Motor traffic advances in horizontal arc length, pedestrians in 3D.
    Vec3::new(speed * cos, speed * sin, -speed * pose.pitch.tan())
}

fn walking_velocity(pose: Pose3, speed: f64) -> Vec3 {
    let (sin, cos) = pose.yaw.sin_cos();
    let (slope, horizontal) = pose.pitch.sin_cos();
    Vec3::new(
        speed * horizontal * cos,
        speed * horizontal * sin,
        -speed * slope,
    )
}

fn background_vehicle_kind() -> EntityKind {
    EntityKind::BackgroundVehicle
}

/// A pedestrian walking a sidewalk or traversing a marked crosswalk.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NetworkPedestrian {
    #[serde(default)]
    pub planned: Option<usize>,
    #[serde(skip)]
    accident: Option<crate::entity::ContactId>,
    pub id: u64,
    pub pose: Pose3,
    pub speed: f64,
    pub behavior: PedestrianBehaviorState,
    pub running: bool,
    pub sidewalk_index: usize,
    pub s_along_path: f64,
    pub direction: f64,
    #[serde(skip)]
    sudden_cross: Option<pedestrians::SuddenCrossing>,
    #[serde(skip)]
    cyclist: bool,
    #[serde(skip)]
    walk: walking::Walker,
}

/// Step statistics reported by [`OpenWorldTraffic::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrafficStepStats {
    pub active_count: usize,
    pub spawned_count: usize,
    pub despawned_count: usize,
}

/// Deterministic open-boundary traffic flow simulator on a [`RoadNetwork`]:
/// - Vehicles follow directed lanes and choose downstream junction branches deterministically.
/// - Vehicles reaching the end of an open exit lane (`successors.is_empty()`) are automatically despawned.
/// - New vehicles are deterministically spawned on clear `entry_lanes` to maintain `target_vehicle_count`.
#[derive(Debug, Clone)]
pub struct OpenWorldTraffic {
    event_engine: crate::EventEngine,
    event_time: f64,
    scenario_events: Vec<crate::DomainEvent>,
    network: RoadNetwork,
    lane_permissions: lane_permissions::LanePermissions,
    tm_crossings: Vec<bool>,
    curve_limits: Vec<Vec<f64>>,
    lane_signs: Vec<signs::LaneSigns>,
    sign_variants: sign_conditions::SignVariants,
    sign_calendar: SignCalendar,
    config: TrafficFlowConfig,
    traffic_model_params: TrafficModelParams,
    signals: JunctionSignalController,
    downstream_signals: Vec<Vec<(u64, usize)>>,
    through_downstream_signals: Vec<Vec<(u64, usize)>>,
    left_downstream_signals: Vec<Vec<(u64, usize)>>,
    approach_downstream_signals: Vec<Vec<(u64, usize)>>,
    environment: EnvironmentState,
    surface_patches: Vec<SurfacePatch>,
    hazards: Vec<RoadHazard>,
    rng: DeterministicRng,
    cyclist_rng: DeterministicRng,
    driver_mix: crate::traffic_model::DriverMix,
    dawdle_seed: u64,
    next_entity_id: u64,
    vehicles: Vec<NetworkVehicle>,
    cyclists: Vec<NetworkVehicle>,
    cyclist_spawn_slots: Vec<(usize, f64)>,
    cyclist_target: usize,
    cyclist_curve_limits: Vec<Vec<f64>>,
    sidewalks: Vec<WalkingPath>,
    walk_graph: navigation::WalkGraph,
    pedestrian_crossings: Vec<Option<PedestrianCrossing>>,
    pedestrians: Vec<NetworkPedestrian>,
    sidewalk_cyclists: Vec<NetworkPedestrian>,
    ego_external_physics: bool,
    ego_sweep: Option<(Pose3, Vec3)>,
    ego_synced: bool,
    next_impact_id: u64,
    last_impacts: Vec<NativeImpact>,
    trip_events: Vec<TripEvent>,
    streams: Vec<demand::Stream>,
    regulate: bool,
    walk_streams: Vec<population::WalkStream>,
    demand_hz: u32,
    native_drivers: std::collections::BTreeMap<u64, native::Driver>,
    signal_samples: Vec<Vec<Vec3>>,
    entry_rng: DeterministicRng,
    ego_contact: Option<ActiveContact>,
    cleared_contact_ids: HashSet<u64>,
    total_spawned: u64,
    total_despawned: u64,
}

impl OpenWorldTraffic {
    pub fn new(
        network: RoadNetwork,
        config: TrafficFlowConfig,
        seed: u64,
    ) -> Result<Self, CoreError> {
        let mut traffic = Self::new_at_cruise(network, config, seed)?;
        traffic.refresh_initial_traffic_speeds()?;
        Ok(traffic)
    }

    /// Start at road-limited cruise even in dense traffic. Useful for
    /// comparing responses to identical, potentially infeasible initial states.
    pub fn new_at_cruise(
        network: RoadNetwork,
        config: TrafficFlowConfig,
        seed: u64,
    ) -> Result<Self, CoreError> {
        Self::seed_traffic(
            network,
            config,
            seed,
            false,
            vec![],
            &Population::default(),
            &[],
        )
    }

    /// Keep conflict zones clear at trial start. Vehicles enter connectors
    /// through the ordinary lane and signal rules after the first tick.
    pub fn new_with_clear_junctions(
        network: RoadNetwork,
        config: TrafficFlowConfig,
        seed: u64,
    ) -> Result<Self, CoreError> {
        Self::new_with_population(
            network,
            config,
            seed,
            vec![],
            &Population::default(),
            (vec![], 50),
        )
    }

    pub fn new_with_population(
        network: RoadNetwork,
        config: TrafficFlowConfig,
        seed: u64,
        classes: Vec<crate::traffic_model::DriverClass>,
        population: &Population,
        (flows, hz): (Vec<demand::Flow>, u32),
    ) -> Result<Self, CoreError> {
        let mut traffic =
            Self::seed_traffic(network, config, seed, true, classes, population, &flows)?;
        traffic.configure_demand(flows, hz)?;
        traffic.refresh_initial_traffic_speeds()?;
        Ok(traffic)
    }

    fn seed_traffic(
        mut network: RoadNetwork,
        config: TrafficFlowConfig,
        seed: u64,
        clear_junctions: bool,
        classes: Vec<crate::traffic_model::DriverClass>,
        population: &Population,
        flows: &[demand::Flow],
    ) -> Result<Self, CoreError> {
        crate::traffic_model::validate_driver_classes(&classes)?;
        let driver_mix = crate::traffic_model::DriverMix { classes, seed };
        for (field, value) in [
            ("min_spawn_clearance_m", config.min_spawn_clearance_m),
            ("cruise_speed_mps", config.cruise_speed_mps),
            ("vehicle_length", config.vehicle_length),
            ("vehicle_width", config.vehicle_width),
            ("vehicle_height", config.vehicle_height),
        ] {
            positive_parameter(field, value)?;
        }
        config.native.validate()?;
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
            lane.validate_geometry()?;
            lane.validate_speeds()?;
            if lane.index != index
                || lane.polyline.len() < 2
                || lane
                    .predecessors
                    .iter()
                    .chain(&lane.successors)
                    .any(|&next| next >= lane_count)
                || lane.opposing_lane.is_some_and(|opposite| {
                    network.driving_lanes.get(opposite).is_none_or(|other| {
                        other.opposing_lane != Some(index)
                            || other.road_s_direction == lane.road_s_direction
                            || other.key.opposite == lane.key.opposite
                            || other.key.road_id != lane.key.road_id
                            || other.key.section_index != lane.key.section_index
                            || other.key.lane_id != lane.key.lane_id
                    })
                })
                || [
                    lane.left_adjacent_lane,
                    lane.right_adjacent_lane,
                    lane.merge_into,
                ]
                .into_iter()
                .flatten()
                .any(|next| next >= lane_count || next == index)
            {
                return Err(map_error(format!(
                    "lane {index} has invalid indexing, geometry, or successors"
                )));
            }
            if !lane.bicycle_only
                && lane.taper_lane.is_none()
                && !lane.path.zero_width()
                && lane.length >= config.vehicle_length
            {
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
        let lane_permissions = lane_permissions::LanePermissions::build(&network)?;
        let mut lane_signs = signs::LaneSigns::build(&network)?;
        let sign_variants = sign_conditions::SignVariants::new(&network, &mut lane_signs);
        let mut curve_limits = Vec::with_capacity(network.driving_lanes.len());
        let mut cyclist_curve_limits = Vec::with_capacity(network.driving_lanes.len());
        for lane in &network.driving_lanes {
            let (cars, bikes) = curve_speed_limits(&network, lane)?;
            curve_limits.push(cars);
            cyclist_curve_limits.push(bikes);
        }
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
        // Keep the first insertion slot clear for authored entry streams.
        let entries: std::collections::BTreeSet<_> = flows.iter().map(|f| f.entry).collect();
        let due: std::collections::BTreeSet<_> = flows
            .iter()
            .filter(|f| f.start_s == 0)
            .map(|f| f.entry)
            .collect();
        for &(_, lane_index) in &candidates {
            if clear_junctions && network.driving_lanes[lane_index].is_junction_lane {
                continue;
            }
            let length = network.driving_lanes[lane_index].length;
            let s = (0.5 * clearance).min(0.5 * length);
            let s = if entries.contains(&lane_index) {
                s + clearance
            } else {
                s
            };
            if s < length {
                positions.push((lane_index, s));
            }
        }
        population.validate()?;
        let sidewalks = walking::connect_sidewalks(&network)?;
        let mut reserved = Vec::new();
        for (i, w) in population
            .walkers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.schedule.is_none())
        {
            let person = w.start.place(&network, &sidewalks, 0, i)?;
            if reserved
                .iter()
                .any(|other| person.overlaps_user(person.pose, other))
            {
                return Err(map_error("Pedestrian starting points overlap"));
            }
            reserved.push(person);
        }
        let mut vehicles = Vec::new();
        for (i, item) in population.vehicles.iter().enumerate() {
            let (lane, s) = item.start.motor_position(&network)?;
            let mut car = spawn_vehicle(
                &network,
                &curve_limits,
                &lane_signs,
                config,
                driver_mix.assign(i as u64 + 1, config.heterogeneity),
                lane,
                s,
            )?;
            if !lane_permissions.can_spawn(lane, s)
                || !spawn_is_clear(config, &car, vehicles.iter())
                || network.has_oncoming_traffic(lane, |opposite| {
                    vehicles.iter().any(|v| v.lane_index == opposite)
                })
                || reserved
                    .iter()
                    .any(|p| p.overlaps_vehicle(p.pose, &car, config))
            {
                return Err(map_error("Vehicle starting point is blocked"));
            }
            car.planned = Some(i);
            car.speed = item.speed_mps;
            vehicles.push(car);
        }
        let initial_target = if population.regulate {
            config
                .target_vehicle_count
                .saturating_sub(due.len())
                .max(vehicles.len())
        } else {
            config.target_vehicle_count.saturating_add(vehicles.len())
        };
        while vehicles.len() < initial_target && !positions.is_empty() {
            let mut next_positions = Vec::new();
            for (lane_index, s) in positions {
                if vehicles.len() == initial_target {
                    break;
                }
                let id = vehicles.len() as u64 + 1;
                let candidate = spawn_vehicle(
                    &network,
                    &curve_limits,
                    &lane_signs,
                    config,
                    driver_mix.assign(id, config.heterogeneity),
                    lane_index,
                    s,
                )?;
                let lane = &network.driving_lanes[lane_index];
                if lane_permissions.can_spawn(lane.index, s)
                    && (lane.speed_limit_at(s) == 0. || lane.can_traverse_from(s))
                    && !network.has_oncoming_traffic(lane.index, |opposite| {
                        vehicles
                            .iter()
                            .any(|v: &NetworkVehicle| v.lane_index == opposite)
                    })
                    && spawn_is_clear(config, &candidate, vehicles.iter())
                    && !reserved
                        .iter()
                        .any(|p| p.overlaps_vehicle(p.pose, &candidate, config))
                {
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
        let pedestrian_crossings = network
            .crosswalks
            .iter()
            .map(|crosswalk| connect_crosswalk(crosswalk, &sidewalks))
            .collect::<Result<Vec<_>, _>>()?;
        let mut next_entity_id = total_spawned + 1;
        for person in &mut reserved {
            person.id = next_entity_id;
            next_entity_id += 1;
        }
        let pedestrians = spawn_pedestrians(
            &sidewalks,
            &pedestrian_crossings,
            seed,
            &mut next_entity_id,
            config.target_pedestrian_count,
            config.ambient_pedestrians,
            reserved,
        )?;
        if network.conflict_graph.lane_count() != lane_count {
            network.conflict_graph = ConflictGraph::build(&network.driving_lanes);
        }
        let signals = JunctionSignalController::new_with_elevation(
            network.signalized_junctions.iter().map(|junction| {
                (
                    junction.junction_id,
                    junction.center.x,
                    junction.center.y,
                    junction.center.z,
                )
            }),
        );
        let mut downstream_signals = vec![Vec::new(); lane_count];
        let mut through_downstream_signals = vec![Vec::new(); lane_count];
        let mut left_downstream_signals = vec![Vec::new(); lane_count];
        let mut approach_downstream_signals = vec![Vec::new(); lane_count];
        for junction in &network.signalized_junctions {
            for (direction, lanes) in junction.downstream.iter().enumerate() {
                for &lane in lanes {
                    downstream_signals[lane].push((junction.junction_id, direction));
                }
            }
            for (direction, lanes) in junction.through_downstream.iter().enumerate() {
                for &lane in lanes {
                    through_downstream_signals[lane].push((junction.junction_id, direction));
                }
            }
            for (direction, lanes) in junction.left_downstream.iter().enumerate() {
                for &lane in lanes {
                    left_downstream_signals[lane].push((junction.junction_id, direction));
                }
            }
            for (approach, lanes) in junction.approach_downstream.iter().enumerate() {
                for &lane in lanes {
                    approach_downstream_signals[lane].push((junction.junction_id, approach));
                }
            }
        }
        let cyclist_spawn_slots =
            cyclists::spawn_slots(&network, seed, config.target_cyclist_count.is_some());
        let cyclist_target = config
            .target_cyclist_count
            .unwrap_or_else(|| cyclists::automatic_count(&network, &cyclist_spawn_slots));
        let mut traffic = Self {
            event_engine: crate::EventEngine::new(seed),
            event_time: 0.0,
            scenario_events: Vec::new(),
            lane_permissions,
            tm_crossings: carla::crossing_lanes(&network),
            signal_samples: visibility::signal_samples(&network)?,
            network,
            curve_limits,
            lane_signs,
            sign_variants,
            sign_calendar: SignCalendar::default(),
            config,
            traffic_model_params: config.traffic_model.default_params(),
            signals,
            downstream_signals,
            through_downstream_signals,
            left_downstream_signals,
            approach_downstream_signals,
            environment: EnvironmentState::default(),
            surface_patches: Vec::new(),
            hazards: Vec::new(),
            rng,
            cyclist_rng: DeterministicRng::from_seed_and_entity(seed, u64::MAX - 2),
            driver_mix,
            dawdle_seed: DeterministicRng::from_seed_and_entity(seed, u64::MAX - 3).next_u64(),
            next_entity_id,
            vehicles,
            cyclists: Vec::new(),
            cyclist_spawn_slots,
            cyclist_target,
            cyclist_curve_limits,
            walk_graph: navigation::WalkGraph::new(&sidewalks, &pedestrian_crossings)?,
            sidewalks,
            pedestrian_crossings,
            pedestrians,
            sidewalk_cyclists: Vec::new(),
            ego_external_physics: false,
            ego_sweep: None,
            ego_synced: false,
            next_impact_id: 1,
            last_impacts: Vec::new(),
            trip_events: Vec::new(),
            streams: Vec::new(),
            regulate: population.regulate,
            walk_streams: vec![],
            demand_hz: 50,
            native_drivers: Default::default(),
            entry_rng: DeterministicRng::from_seed_and_entity(seed, u64::MAX - 4),
            ego_contact: None,
            cleared_contact_ids: HashSet::new(),
            total_spawned,
            total_despawned: 0,
        };
        let mut next_id = traffic.next_entity_id;
        traffic.sidewalk_cyclists = traffic.spawn_sidewalk_cyclists(&mut next_id)?;
        let road_cyclist_floor = if config.target_cyclist_count.is_none() {
            traffic.cyclist_target.min(3)
        } else {
            0
        };
        traffic.cyclist_target =
            (traffic.cyclist_target - traffic.sidewalk_cyclists.len()).max(road_cyclist_floor);
        traffic.cyclists = traffic.replenish_cyclists(
            &mut next_id,
            &traffic.vehicles,
            Vec::new(),
            &traffic.pedestrians,
        )?;
        traffic.next_entity_id = next_id;
        traffic.bind_population(population)?;
        Ok(traffic)
    }

    pub fn network(&self) -> &RoadNetwork {
        &self.network
    }

    pub fn vehicles(&self) -> &[NetworkVehicle] {
        &self.vehicles
    }

    pub fn cyclists(&self) -> &[NetworkVehicle] {
        &self.cyclists
    }

    pub(super) fn road_users(&self) -> impl Iterator<Item = &NetworkVehicle> {
        self.vehicles.iter().chain(&self.cyclists)
    }

    pub fn pedestrians(&self) -> &[NetworkPedestrian] {
        &self.pedestrians
    }

    pub fn sidewalk_cyclists(&self) -> &[NetworkPedestrian] {
        &self.sidewalk_cyclists
    }

    /// Entity state shared by the OpenDRIVE Python and remote sessions.
    pub fn entity_snapshots(&self) -> Vec<EntitySnapshot> {
        let ego = self.vehicles.first().map(|first| first.id);
        let mut entities: Vec<_> = self
            .road_users()
            .map(|vehicle| {
                let is_ego = ego == Some(vehicle.id);
                let (length, width, height) = vehicle.dimensions(self.config);
                EntitySnapshot {
                    id: EntityId(vehicle.id),
                    kind: if is_ego {
                        EntityKind::EgoVehicle
                    } else {
                        vehicle.kind
                    },
                    control_mode: if is_ego && self.ego_external_physics {
                        ControlMode::ExternalPhysics
                    } else {
                        ControlMode::CoreRuleCruise
                    },
                    motion_status: if let Some((contact_id, _)) = vehicle.accident {
                        MotionStatus::AccidentStopped { contact_id }
                    } else if let Some(contact) = &self.ego_contact
                        && contact.first == EntityId(vehicle.id)
                    {
                        MotionStatus::AccidentStopped {
                            contact_id: contact.id,
                        }
                    } else {
                        MotionStatus::Active
                    },
                    footprint: Footprint::Rectangle { length, width },
                    height,
                    pose: vehicle.pose,
                    linear_velocity: if is_ego && self.ego_external_physics {
                        // sync_ego_pose stores horizontal speed only.
                        let (sin, cos) = vehicle.pose.yaw.sin_cos();
                        Vec3::new(vehicle.speed * cos, vehicle.speed * sin, 0.0)
                    } else {
                        lane_velocity(vehicle.pose, vehicle.speed)
                    },
                    angular_velocity: Vec3::ZERO,
                    acceleration: vehicle.realized_acceleration,
                    speed: vehicle.speed,
                    steering_angle: 0.0,
                    brake_light: vehicle.brake_light,
                    left_blinker: vehicle.left_blinker,
                    right_blinker: vehicle.right_blinker,
                    pedestrian_behavior: None,
                }
            })
            .collect();
        entities.extend(
            self.pedestrians
                .iter()
                .chain(&self.sidewalk_cyclists)
                .map(|pedestrian| EntitySnapshot {
                    id: EntityId(pedestrian.id),
                    kind: if pedestrian.is_sidewalk_cyclist() {
                        EntityKind::Cyclist
                    } else {
                        EntityKind::Pedestrian
                    },
                    control_mode: ControlMode::CoreRuleCruise,
                    motion_status: pedestrian
                        .accident
                        .map_or(MotionStatus::Active, |contact_id| {
                            MotionStatus::AccidentStopped { contact_id }
                        }),
                    footprint: pedestrian.footprint(),
                    height: pedestrian.height(),
                    pose: pedestrian.pose,
                    linear_velocity: walking_velocity(pedestrian.pose, pedestrian.speed),
                    angular_velocity: Vec3::ZERO,
                    acceleration: Vec3::ZERO,
                    speed: pedestrian.speed,
                    steering_angle: 0.0,
                    brake_light: false,
                    left_blinker: false,
                    right_blinker: false,
                    pedestrian_behavior: Some(pedestrian.behavior),
                }),
        );
        entities.sort_unstable_by_key(|entity| entity.id);
        entities
    }

    pub fn total_spawned(&self) -> u64 {
        self.total_spawned
    }

    pub fn total_despawned(&self) -> u64 {
        self.total_despawned
    }

    pub fn junction_signals(&self) -> Vec<JunctionSignalSnapshot> {
        self.signals.snapshots()
    }

    pub fn signal_controller_config(&self) -> SignalControllerConfig {
        self.signals.config()
    }

    pub fn set_signal_controller(
        &mut self,
        config: SignalControllerConfig,
    ) -> Result<(), CoreError> {
        self.signals.set_signal_controller(config)
    }

    pub fn set_junction_signal(
        &mut self,
        junction_id: u64,
        timing: JunctionTiming,
        override_mode: JunctionSignalOverride,
    ) -> Result<(), CoreError> {
        self.signals
            .set_junction_signal(junction_id, timing, override_mode)
    }

    pub fn advance_junction_signal_phase(&mut self, junction_id: u64) -> Result<(), CoreError> {
        self.signals.advance_junction_signal_phase(junction_id)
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
        self.refresh_signs();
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
        for car in &mut self.vehicles {
            if car
                .accident
                .is_some_and(|(_, other)| self.hazards.iter().any(|h| h.id == other))
            {
                car.accident = None;
            }
        }
        self.hazards.clear();
    }

    /// Toggle external physics control for the ego vehicle (`vehicles[0]`).
    pub fn set_ego_external_physics(&mut self, enabled: bool) -> Result<(), CoreError> {
        let takeover = (self.ego_external_physics && !enabled)
            .then(|| self.automatic_takeover_pose())
            .transpose()?;
        let ego = self
            .vehicles
            .first_mut()
            .ok_or_else(|| ego_transition_error("no ego vehicle"))?;
        if let Some((lane, s, pose)) = takeover {
            ego.approach = None;
            ego.lane_index = lane;
            ego.pose = pose;
            ego.s_along_lane = s;
            ego.speed = ego
                .speed
                .min(self.lane_signs[lane].limit_at(&self.network.driving_lanes[lane], s));
            ego.held_accel = 0.0;
            ego.perceived_accel_timer = 0.0;
            ego.positive_accel = 0.0;
            ego.yielding_time = 0.0;
            ego.stopped_s = 0.0;
            ego.queue_time_s = 0.0;
            ego.stop_hold = None;
            ego.departure_delay_s = None;
            ego.planned_successor = None;
        }
        if enabled {
            ego.trip = None;
            ego.lane_change = None;
            ego.brake_light = false;
            ego.left_blinker = false;
            ego.right_blinker = false;
        }
        if self.ego_external_physics != enabled {
            self.ego_synced = false;
            self.ego_sweep = None;
            ego.brake_fraction = 0.0;
            if let Some(driver) = self.native_drivers.get_mut(&ego.id) {
                driver.reset();
            }
            ego.tm = None;
            ego.lc2013 = Default::default();
            ego.realized_acceleration = Vec3::ZERO;
            ego.longitudinal_step = None;
        }
        self.ego_external_physics = enabled;
        Ok(())
    }

    /// Sync ego vehicle 3D pose and linear velocity from external physics.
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
        let previous = self
            .ego_sweep
            .map_or(if self.ego_synced { ego.pose } else { pose }, |v| v.0);
        self.ego_sweep = Some((previous, linear_velocity));
        self.ego_synced = true;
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
        for car in self.vehicles.iter_mut().chain(&mut self.cyclists) {
            if car.accident.is_some_and(|(id, _)| id == contact.id) {
                car.accident = None;
            }
        }
        for p in self
            .pedestrians
            .iter_mut()
            .chain(&mut self.sidewalk_cyclists)
        {
            if p.accident == Some(contact.id) {
                p.accident = None;
            }
        }
        Ok(())
    }

    fn switch_preset(&mut self, preset: TrafficModelPreset) {
        if self.config.traffic_model != preset {
            for driver in self.native_drivers.values_mut() {
                driver.reset();
            }
            for vehicle in &mut self.vehicles {
                vehicle.brake_fraction = 0.0;
                vehicle.tm = None;
                vehicle.lc2013 = Default::default();
                if preset == TrafficModelPreset::CarlaTm {
                    vehicle.trip = None;
                }
                vehicle.planned_successor = vehicle.trip.as_ref().and_then(|t| t.next());
                vehicle.perceived_accel_timer = 0.0;
            }
            self.config.traffic_model = preset;
        }
    }

    pub fn set_traffic_model(&mut self, preset: TrafficModelPreset) {
        self.switch_preset(preset);
        self.traffic_model_params = TrafficModelParams {
            target_vehicle_count: self.traffic_model_params.target_vehicle_count,
            ..preset.default_params()
        };
    }

    pub fn set_traffic_model_with_params(
        &mut self,
        preset: TrafficModelPreset,
        mut params: TrafficModelParams,
    ) -> Result<(), CoreError> {
        params.validate()?;
        if let Some(target) = params.target_vehicle_count {
            if target > self.config.target_vehicle_count {
                self.fill_traffic_density(target)?;
            }
            self.config.target_vehicle_count = target;
        } else {
            params.target_vehicle_count = self.traffic_model_params.target_vehicle_count;
        }
        self.switch_preset(preset);
        self.traffic_model_params = params;
        Ok(())
    }

    pub fn target_vehicle_count(&self) -> usize {
        self.config.target_vehicle_count
    }

    pub fn set_traffic_params(&mut self, params: TrafficModelParams) -> Result<(), CoreError> {
        self.set_traffic_model_with_params(self.traffic_model(), params)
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
                vehicle.driver_profile = self.driver_mix.assign(vehicle.id, heterogeneity).1;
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

#[cfg(test)]
mod import_tests;
