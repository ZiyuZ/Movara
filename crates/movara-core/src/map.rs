//! Built-in parametric standard 4-way intersection map for Phase 0.
//!
//! `movara-core` holds only structured geometric/semantic road network data.
//! A renderer reads this structure to draw 2D vector lines and build 3D proxy geometry.

use std::f64::consts::{FRAC_PI_2, PI};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, ensure_finite};
use crate::math::{Vec2, normalize_angle};
use crate::signal::SignalGroup;

/// Cardinal arm direction of the standard 4-way intersection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CardinalDirection {
    North, // +Y
    South, // -Y
    East,  // +X
    West,  // -X
}

/// Bitmask-like semantic surface classification for pedestrian & vehicle queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurfaceKind {
    Roadway,
    Sidewalk,
    Crosswalk,
    Outside,
}

/// Axis-aligned rectangle in core XY plane.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect2 {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect2 {
    pub const fn new(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> Self {
        Self {
            min: Vec2::new(min_x, min_y),
            max: Vec2::new(max_x, max_y),
        }
    }

    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    pub fn center(&self) -> Vec2 {
        Vec2::new(
            0.5 * (self.min.x + self.max.x),
            0.5 * (self.min.y + self.max.y),
        )
    }
}

/// Parameters for generating the built-in 4-way intersection.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IntersectionConfig {
    /// Arm length measured from the intersection origin `(0, 0)` outward (m).
    pub arm_length: f64,
    /// Single lane width (m).
    pub lane_width: f64,
    /// Number of lanes per travel direction (Phase 0 default: 1).
    pub lanes_per_direction: u8,
    /// Sidewalk width outside the outer roadway curb (m).
    pub sidewalk_width: f64,
    /// Crosswalk width along the road axis (m).
    pub crosswalk_width: f64,
    /// Setback distance from intersection roadway box edge to crosswalk inner edge (m).
    pub crosswalk_setback: f64,
    /// Nominal speed limit for roadway lanes (m/s).
    pub speed_limit: f64,
}

impl Default for IntersectionConfig {
    fn default() -> Self {
        Self {
            arm_length: 48.0,
            lane_width: 3.5,
            lanes_per_direction: 1,
            sidewalk_width: 2.5,
            crosswalk_width: 4.0,
            crosswalk_setback: 1.0,
            speed_limit: 13.89,
        }
    }
}

/// Directed straight lane segment (approach or departure).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaneSegment {
    pub id: u32,
    pub arm: CardinalDirection,
    pub is_incoming: bool,
    pub start: Vec2,
    pub end: Vec2,
    pub width: f64,
    pub heading: f64,
    pub speed_limit: f64,
    /// Stop-line position along the lane centerline for incoming lanes.
    pub stop_line: Option<Vec2>,
    /// Traffic signal group governing this lane (for incoming lanes).
    pub signal_group: Option<SignalGroup>,
}

/// Crosswalk connecting two adjacent sidewalk corners across one roadway arm.
///
/// Signal binding rule:
/// - North & South crosswalks cross the North-South roadway (pedestrians walk along X),
///   so they are permitted when [`SignalGroup::EastWest`] is green.
/// - East & West crosswalks cross the East-West roadway (pedestrians walk along Y),
///   so they are permitted when [`SignalGroup::NorthSouth`] is green.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrosswalkZone {
    pub id: u32,
    pub arm: CardinalDirection,
    pub bounds: Rect2,
    pub end_a: Vec2,
    pub end_b: Vec2,
    pub signal_group: SignalGroup,
}

/// Sidewalk corner & arm segment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SidewalkZone {
    pub id: u32,
    pub bounds: Rect2,
}

/// Visual placement metadata for traffic signal heads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrafficSignalDef {
    pub id: u32,
    pub group: SignalGroup,
    pub position: Vec2,
    pub facing_yaw: f64,
}

/// Stop line on the clockwise inner lane. Heading is the direction of travel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RingStop {
    pub line: Vec2,
    pub position: Vec2,
    pub heading: f64,
}

/// Structured built-in 4-way intersection map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StandardIntersection {
    pub config: IntersectionConfig,
    /// Half-width of the roadway (`lanes_per_direction * lane_width`).
    pub roadway_half_width: f64,
    /// Centerline radius of the outer circular ring road connecting all 4 arms (m).
    pub ring_radius: f64,
    #[serde(default)]
    pub ring_stop: Option<RingStop>,
    pub lanes: Vec<LaneSegment>,
    pub sidewalks: Vec<SidewalkZone>,
    pub crosswalks: Vec<CrosswalkZone>,
    pub signals: Vec<TrafficSignalDef>,
}

impl StandardIntersection {
    /// Validate `config` and construct the structured 4-way intersection.
    pub fn build(config: IntersectionConfig) -> Result<Self, CoreError> {
        let half = f64::from(config.lanes_per_direction) * config.lane_width;
        let curb = half + config.sidewalk_width;
        let crossing_start = half + config.crosswalk_setback;
        let crossing_end = crossing_start + config.crosswalk_width;
        let arm_length = config.arm_length;
        for (field, value) in [
            ("arm_length", arm_length),
            ("lane_width", config.lane_width),
            ("sidewalk_width", config.sidewalk_width),
            ("crosswalk_width", config.crosswalk_width),
            ("crosswalk_setback", config.crosswalk_setback),
            ("speed_limit", config.speed_limit),
            ("sidewalk_outer_edge", curb),
        ] {
            ensure_finite(field, value)?;
        }
        if config.lanes_per_direction == 0
            || config.lane_width <= 0.0
            || config.sidewalk_width <= 0.0
            || config.crosswalk_width <= 0.0
            || config.crosswalk_setback < 0.0
            || config.speed_limit <= 0.0
            || arm_length <= crossing_end + 10.0
        {
            return Err(CoreError::MapValidation {
                reason: "invalid intersection dimensions or speed limit".to_owned(),
            });
        }
        let mut lanes = Vec::new();
        let mut crosswalks = Vec::new();
        let mut sidewalks = Vec::new();
        let mut signals = Vec::new();
        let arms = [
            (CardinalDirection::North, 0.0, 1.0, FRAC_PI_2),
            (CardinalDirection::South, 0.0, -1.0, -FRAC_PI_2),
            (CardinalDirection::East, 1.0, 0.0, 0.0),
            (CardinalDirection::West, -1.0, 0.0, -PI),
        ];
        for (index, (arm, x, y, heading)) in arms.into_iter().enumerate() {
            let id = index as u32 + 1;
            let point =
                |along: f64, right: f64| Vec2::new(x * along + y * right, y * along - x * right);
            let rect = |start, end, left, right| {
                let a = point(start, left);
                let b = point(end, right);
                Rect2::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
            };
            let (vehicle_group, pedestrian_group) = if x == 0.0 {
                (SignalGroup::NorthSouth, SignalGroup::EastWest)
            } else {
                (SignalGroup::EastWest, SignalGroup::NorthSouth)
            };
            for lane in 0..config.lanes_per_direction {
                let offset = (f64::from(lane) + 0.5) * config.lane_width;
                let stop_line = point(crossing_end + 0.5, -offset);
                lanes.push(LaneSegment {
                    id: lanes.len() as u32 + 1,
                    arm,
                    is_incoming: true,
                    start: point(arm_length, -offset),
                    end: point(half, -offset),
                    width: config.lane_width,
                    heading: normalize_angle(heading + PI),
                    speed_limit: config.speed_limit,
                    stop_line: Some(stop_line),
                    signal_group: Some(vehicle_group),
                });
                lanes.push(LaneSegment {
                    id: lanes.len() as u32 + 1,
                    arm,
                    is_incoming: false,
                    start: point(half, offset),
                    end: point(arm_length, offset),
                    width: config.lane_width,
                    heading,
                    speed_limit: config.speed_limit,
                    stop_line: None,
                    signal_group: None,
                });
            }
            let middle = crossing_start + config.crosswalk_width * 0.5;
            crosswalks.push(CrosswalkZone {
                id,
                arm,
                bounds: rect(crossing_start, crossing_end, -half, half),
                end_a: point(middle, -half),
                end_b: point(middle, half),
                signal_group: pedestrian_group,
            });
            for (left, right) in [(-curb, -half), (half, curb)] {
                sidewalks.push(SidewalkZone {
                    id: sidewalks.len() as u32 + 1,
                    bounds: rect(half, arm_length, left, right),
                });
            }
            signals.push(TrafficSignalDef {
                id,
                group: vehicle_group,
                position: point(crossing_end + 0.5, -curb),
                facing_yaw: heading,
            });
        }
        Ok(Self {
            config,
            roadway_half_width: half,
            ring_radius: arm_length,
            // Keep the sign outside both the centre intersection and the turn into the ring.
            ring_stop: (arm_length > 4.0 * half).then(|| {
                let angle = std::f64::consts::PI / 5.;
                let radial = |radius: f64| Vec2::new(radius * angle.cos(), radius * angle.sin());
                RingStop {
                    line: radial(arm_length - config.lane_width * 0.5),
                    position: radial(arm_length - half - 0.55),
                    heading: angle - std::f64::consts::FRAC_PI_2,
                }
            }),
            lanes,
            sidewalks,
            crosswalks,
            signals,
        })
    }

    /// Classify a 2D point into semantic surface kind.
    /// Priority: Crosswalk > Sidewalk > Roadway > Outside.
    pub fn classify_point(&self, point: Vec2) -> SurfaceKind {
        if self
            .crosswalks
            .iter()
            .any(|zone| zone.bounds.contains(point))
        {
            SurfaceKind::Crosswalk
        } else if self
            .sidewalks
            .iter()
            .any(|zone| zone.bounds.contains(point))
        {
            SurfaceKind::Sidewalk
        } else if point.x.is_finite()
            && point.y.is_finite()
            && ((point.x.abs().max(point.y.abs()) <= self.config.arm_length
                && point.x.abs().min(point.y.abs()) <= self.roadway_half_width)
                || (point.x.hypot(point.y) - self.ring_radius).abs() <= self.roadway_half_width)
        {
            SurfaceKind::Roadway
        } else {
            SurfaceKind::Outside
        }
    }

    /// Lookup a lane by ID.
    pub fn lane(&self, lane_id: u32) -> Option<&LaneSegment> {
        self.lanes.iter().find(|lane| lane.id == lane_id)
    }

    /// Lookup a crosswalk by ID.
    pub fn crosswalk(&self, crosswalk_id: u32) -> Option<&CrosswalkZone> {
        self.crosswalks.iter().find(|cw| cw.id == crosswalk_id)
    }
}
