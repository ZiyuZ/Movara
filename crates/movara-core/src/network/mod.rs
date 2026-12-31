//! Compiled topology, access rules and spatial geometry.
pub mod conflict_graph;
mod corners;
pub(crate) mod geometry;
pub(crate) mod guidance;
mod joins;
pub(crate) mod lane_permissions;
mod masts;
mod sign_schedule;
mod surfaces;
mod turn_permissions;
pub(crate) mod walk;

pub use corners::JunctionCorner;
pub use geometry::DEFAULT_SPEED_LIMIT_MPS;
pub use geometry::are_vertically_separated;
pub use joins::LaneJoin;
pub use lane_permissions::MergeWindow;
pub use masts::{SignalMast, StreetPosts};
pub use sign_schedule::{ConditionalSign, SignCalendar, SignWindow};
pub use surfaces::{RoadMarking, RoadSurface};

use crate::road_layout::map_error;
use crate::{ApproachDirection, CoreError, SignalGroup, Vec3};
use geometry::validate_speed_limit;
use lane_permissions::LanePermissions;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Unique key tracing a directed lane back to its OpenDRIVE source road, laneSection, and lane ID.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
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
    pub(crate) path: crate::road_layout::LanePath,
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
    /// This dedicated approach leads to a separately signalled waiting line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) left_wait_entry: bool,
    #[serde(default)]
    pub right_turn_only: bool,
    /// Static restrictions include entry into connectors without a legal exit.
    #[serde(default)]
    pub(crate) closed_motor: bool,
    #[serde(default)]
    pub(crate) closed_cycle: bool,
}

fn default_road_s_direction() -> f64 {
    1.0
}

impl DirectedLane {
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

    pub(crate) fn road_at(&self, lane_s: f64) -> f64 {
        self.distances.road_s(lane_s, self.road_s_direction > 0.)
    }

    /// Parallel lanes share road stations, not centerline distances.
    pub(crate) fn parallel_station(&self, target: &Self, station: f64) -> f64 {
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
    pub(crate) fn can_traverse_from(&self, s: f64) -> bool {
        self.can_traverse_as(s, false)
    }

    /// Access over a directed lane interval. Both stations are measured from the lane entrance.
    pub fn permits(&self, participant: &str, from: f64, to: f64) -> Result<bool, CoreError> {
        if (participant == "bicycle" && self.closed_cycle)
            || (participant == "passengerCar" && self.closed_motor)
        {
            return Ok(false);
        }
        let start = self.path.section_start;
        Ok(self.path.properties.permits(
            participant,
            self.road_station(from)? - start,
            self.road_station(to)? - start,
        ))
    }

    pub(crate) fn can_traverse_as(&self, s: f64, cyclist: bool) -> bool {
        self.can_traverse_interval(s, self.length, cyclist)
    }

    pub(crate) fn permits_motor_interval(&self, start: f64, end: f64) -> bool {
        !self.bicycle_only && self.can_traverse_interval(start, end, false)
    }

    pub(crate) fn can_traverse_interval(&self, s: f64, end: f64, cyclist: bool) -> bool {
        !(if cyclist {
            self.closed_cycle
        } else {
            self.closed_motor
        }) && !self.path.zero_width()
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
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
    #[cfg_attr(feature = "ts-export", ts(optional))]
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PavementMark {
    #[serde(default)]
    pub grade: f64,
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalReference {
    pub road_id: String,
    pub road_s: f64,
    pub lane_indices: Vec<usize>,
}

/// Lane centre at the signal station and the phase governing this lane.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalLane {
    pub key: LaneKey,
    pub lane_index: usize,
    pub position: Vec3,
    pub left_turn_only: bool,
    #[serde(default)]
    pub through_only: bool,
    #[serde(default)]
    pub right_turn_only: bool,
}

/// 3D traffic signal marker derived from OpenDRIVE `<signal>`.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalMarker3D {
    #[serde(default)]
    pub signal_type: String,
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
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub conditional: Option<ConditionalSign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub junction_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approach: Option<ApproachDirection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approach_lanes: Vec<SignalLane>,
    /// Resolved support for a ground-level binding spanning several lanes.
    /// The original signal station and validity still define the stop line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub mast: Option<SignalMast>,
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
    pub(crate) fn placements(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.lane_indices.iter().map(|&id| (id, self.road_s)).chain(
            self.references
                .iter()
                .flat_map(|r| r.lane_indices.iter().map(|&id| (id, r.road_s))),
        )
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrafficSign {
    FlashingYellow,
    Stop,
    Yield,
    SpeedLimit { mps: f64 },
    EndSpeedLimit,
    NoEntry,
    StraightOnly,
    CyclePath,
    KeepRight,
    PedestrianCrossing,
    Parking,
    NoParking,
    NoStopping,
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
    pub(crate) downstream: [Vec<usize>; 2],
    #[serde(default)]
    pub(crate) through_downstream: [Vec<usize>; 2],
    #[serde(default)]
    pub(crate) left_downstream: [Vec<usize>; 2],
    #[serde(default)]
    pub(crate) approach_downstream: [Vec<usize>; 4],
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
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuardrailKind {
    Median,
    Bike,
    Concrete,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuardrailRun {
    pub kind: GuardrailKind,
    pub points: Vec<Vec3>,
    /// Base width and height in metres at each centreline sample.
    /// Standard metal rails use their type dimensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub dimensions: Option<Vec<[f64; 2]>>,
}

/// Closed outlines, without a duplicated end point.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CornerPlanting {
    pub junction_id: u64,
    pub perimeter: Vec<Vec3>,
    pub planting: Vec<Vec3>,
}

/// Geometry shared by renderers and surface queries, without routing or conflict tables.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NetworkView {
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    #[serde(default)]
    pub road_surfaces: Vec<RoadSurface>,
    /// Continuous barrier runs, trimmed at openings and pedestrian crossings.
    #[serde(default)]
    pub guardrails: Vec<GuardrailRun>,
    /// Ground-level signal and sign posts shared by drivers and renderers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub street_posts: Option<StreetPosts>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub junction_corners: std::collections::BTreeMap<String, Vec<JunctionCorner>>,
    #[serde(default)]
    pub road_markings: Vec<RoadMarking>,
    /// Sidewalk polylines for 2D visualization and pedestrian grounding.
    pub sidewalks: Vec<Vec<Vec3>>,
    /// Minimum sampled widths along the sidewalk sections, in metres.
    pub sidewalk_widths: Vec<f64>,
    /// Pedestrian promenades on existing plaza paving. No extra kerb or sidewalk mesh.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plaza_walks: Vec<Vec<Vec3>>,
    pub crosswalks: Vec<Crosswalk3D>,
    #[serde(default)]
    pub pavement_marks: Vec<PavementMark>,
    pub signals: Vec<SignalMarker3D>,
    #[serde(default)]
    pub junction_centers: std::collections::BTreeMap<u64, Vec3>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub corner_plantings: Vec<CornerPlanting>,
    /// Raised central islands, keyed by signal controller, in metres.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub junction_islands: std::collections::BTreeMap<u64, f64>,
}

/// Runtime OpenDRIVE road network ready for simulation and 2D/3D visualization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadNetwork {
    pub name: String,
    pub view: NetworkView,
    /// Fixed physical surfaces in project space. Independent of graphical
    /// tiles, actor detail and the lifetime of any connected viewport.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub static_objects: Vec<crate::StaticObject>,
    pub driving_lanes: Vec<DirectedLane>,
    /// Approach, current lane, next lane. Keep a single physical lane after merges.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    restricted_turns: std::collections::BTreeSet<[usize; 3]>,
    axes: Vec<crate::road_layout::RoadAxis>,
    /// Open-boundary entry lanes have no predecessors and do not start at a junction.
    pub entry_lanes: Vec<usize>,
    /// Open-boundary exit lane indices (`successors.is_empty()`).
    pub exit_lanes: Vec<usize>,
    pub sidewalk_keys: Vec<LaneKey>,
    /// Variable widths in walking order, sampled at view.sidewalks[i].
    /// The view's minimum width is still used for spawn eligibility.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(crate) sidewalk_profiles: std::collections::BTreeMap<usize, Vec<f64>>,
    /// Undirected connections declared by the source map, ordered and deduplicated.
    pub sidewalk_links: Vec<[SidewalkEnd; 2]>,
    #[serde(default)]
    pub signalized_junctions: Vec<SignalizedJunction>,
}

impl RoadNetwork {
    /// Centre and leading edge in the direction of travel. Stop lines may be
    /// skew, run across several lanes, or belong to another deck at the same XY.
    pub(crate) fn stripe_station(
        &self,
        lane: &DirectedLane,
        mark: &PavementMark,
    ) -> Result<Option<(f64, f64)>, CoreError> {
        let Ok(s) = lane.lane_station(mark.road_s) else {
            return Ok(None);
        };
        let pose = self.sample_lane_pose(lane.index, s)?;
        let (sin, cos) = mark.heading.sin_cos();
        let dx = pose.position.x - mark.center.x;
        let dy = pose.position.y - mark.center.y;
        let normal = (pose.yaw - mark.heading).sin().abs();
        if normal < 0.5
            || (dx * cos + dy * sin).abs() > mark.length * 0.5
            || (dy * cos - dx * sin).abs() > mark.width * 0.5
            || (pose.position.z - mark.center.z).abs() > 1.0
        {
            return Ok(None);
        }
        let edge = s - mark.width * 0.5 / normal;

        Ok(Some((s, edge)))
    }

    /// Two separated spawn points can still be on a head-on course. Follow a
    /// shared strip through section seams, ending at the first one-way lane.
    pub(crate) fn has_oncoming_traffic(
        &self,
        lane: usize,
        occupied: impl Fn(usize) -> bool,
    ) -> bool {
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

    pub(crate) fn usable_successors<'a>(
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
}
