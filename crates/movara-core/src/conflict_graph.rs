//! Static geometric conflicts between directed lane centerline corridors.

use serde::{Deserialize, Serialize};

use crate::math::{Vec2, Vec3};
use crate::road_network::DirectedLane;

const CORRIDOR_WIDTH: f64 = 2.25;
const LEVEL_CLEARANCE: f64 = 2.5;
const HALF_VEHICLE_LENGTH: f64 = 2.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictKind {
    Crossing,
    Merging,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConflictZone {
    pub other_lane: usize,
    pub my_s_enter: f64,
    pub my_s_exit: f64,
    pub other_s_enter: f64,
    pub other_s_exit: f64,
    pub kind: ConflictKind,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConflictGraph {
    lanes: Vec<Vec<ConflictZone>>,
}

impl ConflictGraph {
    pub fn lane_conflicts(&self, lane_index: usize) -> &[ConflictZone] {
        self.lanes.get(lane_index).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn lane_count(&self) -> usize {
        self.lanes.len()
    }

    pub(crate) fn build(lanes: &[DirectedLane]) -> Self {
        let mut result = Self {
            lanes: vec![Vec::new(); lanes.len()],
        };
        let segments: Vec<_> = lanes
            .iter()
            .map(|lane| {
                let step = lane.length / (lane.polyline.len() - 1) as f64;
                lane.polyline
                    .windows(2)
                    .enumerate()
                    .map(|(index, pair)| Segment {
                        a: pair[0],
                        b: pair[1],
                        bounds: Bounds::of(pair),
                        station: index as f64 * step,
                        step,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let bounds: Vec<_> = lanes
            .iter()
            .map(|lane| Bounds::of(&lane.polyline))
            .collect();
        let mut order: Vec<_> = (0..lanes.len()).collect();
        order.sort_unstable_by(|&a, &b| bounds[a].lo.x.total_cmp(&bounds[b].lo.x).then(a.cmp(&b)));
        for (index, &a) in order.iter().enumerate() {
            for &b in &order[index + 1..] {
                if bounds[b].lo.x - bounds[a].hi.x >= CORRIDOR_WIDTH {
                    break;
                }
                if !bounds[a].near(bounds[b])
                    || lanes[a].successors.contains(&b)
                    || lanes[b].successors.contains(&a)
                {
                    continue;
                }
                let mut zones = Vec::new();
                for sa in &segments[a] {
                    for sb in &segments[b] {
                        if sa.bounds.near(sb.bounds)
                            && let Some(mut hit) = sa.conflict(sb, b)
                        {
                            // Join connected pieces in both station coordinates. Two separate
                            // crossings of the same lanes remain distinct.
                            let mut i = 0;
                            while i < zones.len() {
                                if hit.touches(zones[i]) {
                                    hit.extend(zones.swap_remove(i));
                                    i = 0;
                                } else {
                                    i += 1;
                                }
                            }
                            zones.push(hit);
                        }
                    }
                }
                for mut zone in zones {
                    zone.my_s_enter = (zone.my_s_enter - HALF_VEHICLE_LENGTH).max(0.0);
                    zone.my_s_exit = (zone.my_s_exit + HALF_VEHICLE_LENGTH).min(lanes[a].length);
                    zone.other_s_enter = (zone.other_s_enter - HALF_VEHICLE_LENGTH).max(0.0);
                    zone.other_s_exit =
                        (zone.other_s_exit + HALF_VEHICLE_LENGTH).min(lanes[b].length);
                    result.lanes[a].push(zone);
                    result.lanes[b].push(ConflictZone {
                        other_lane: a,
                        my_s_enter: zone.other_s_enter,
                        my_s_exit: zone.other_s_exit,
                        other_s_enter: zone.my_s_enter,
                        other_s_exit: zone.my_s_exit,
                        kind: zone.kind,
                    });
                }
            }
        }
        for zones in &mut result.lanes {
            zones.sort_unstable_by(|a, b| {
                a.my_s_enter
                    .total_cmp(&b.my_s_enter)
                    .then(a.other_lane.cmp(&b.other_lane))
                    .then(a.other_s_enter.total_cmp(&b.other_s_enter))
            });
        }
        result
    }
}

impl ConflictZone {
    fn touches(self, other: Self) -> bool {
        const EPS: f64 = 1e-8;
        self.my_s_enter <= other.my_s_exit + EPS
            && other.my_s_enter <= self.my_s_exit + EPS
            && self.other_s_enter <= other.other_s_exit + EPS
            && other.other_s_enter <= self.other_s_exit + EPS
    }

    fn extend(&mut self, other: Self) {
        self.my_s_enter = self.my_s_enter.min(other.my_s_enter);
        self.my_s_exit = self.my_s_exit.max(other.my_s_exit);
        self.other_s_enter = self.other_s_enter.min(other.other_s_enter);
        self.other_s_exit = self.other_s_exit.max(other.other_s_exit);
        if other.kind == ConflictKind::Crossing {
            self.kind = other.kind;
        }
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    fn of(points: &[Vec3]) -> Self {
        let mut bounds = Self {
            lo: points[0],
            hi: points[0],
        };
        for p in &points[1..] {
            bounds.lo = Vec3::new(
                bounds.lo.x.min(p.x),
                bounds.lo.y.min(p.y),
                bounds.lo.z.min(p.z),
            );
            bounds.hi = Vec3::new(
                bounds.hi.x.max(p.x),
                bounds.hi.y.max(p.y),
                bounds.hi.z.max(p.z),
            );
        }
        bounds
    }

    fn near(self, other: Self) -> bool {
        self.lo.x - other.hi.x < CORRIDOR_WIDTH
            && other.lo.x - self.hi.x < CORRIDOR_WIDTH
            && self.lo.y - other.hi.y < CORRIDOR_WIDTH
            && other.lo.y - self.hi.y < CORRIDOR_WIDTH
            && self.lo.z - other.hi.z < LEVEL_CLEARANCE
            && other.lo.z - self.hi.z < LEVEL_CLEARANCE
    }
}

struct Segment {
    a: Vec3,
    b: Vec3,
    bounds: Bounds,
    station: f64,
    step: f64,
}

impl Segment {
    fn conflict(&self, other: &Self, other_lane: usize) -> Option<ConflictZone> {
        let a = Vec2::new(self.a.x, self.a.y);
        let b = Vec2::new(other.a.x, other.a.y);
        let u = difference(Vec2::new(self.b.x, self.b.y), a);
        let v = difference(Vec2::new(other.b.x, other.b.y), b);
        let angle = cross(u, v).abs();
        let norms = u.length() * v.length();
        let radius = if angle <= 0.05 * norms {
            2.20
        } else {
            CORRIDOR_WIDTH
        };
        let (a0, a1) = capsule_interval(difference(a, b), u, v, radius)?;
        let (b0, b1) = capsule_interval(difference(b, a), v, u, radius)?;
        let z_at = |s: &Self, t| s.a.z + t * (s.b.z - s.a.z);
        let (za0, za1) = (z_at(self, a0), z_at(self, a1));
        let (zb0, zb1) = (z_at(other, b0), z_at(other, b1));
        if za0.min(za1) - zb0.max(zb1) >= LEVEL_CLEARANCE
            || zb0.min(zb1) - za0.max(za1) >= LEVEL_CLEARANCE
        {
            return None;
        }
        let crossing = angle > 0.35 * norms;
        Some(ConflictZone {
            other_lane,
            my_s_enter: self.station + a0 * self.step,
            my_s_exit: self.station + a1 * self.step,
            other_s_enter: other.station + b0 * other.step,
            other_s_exit: other.station + b1 * other.step,
            kind: if crossing {
                ConflictKind::Crossing
            } else {
                ConflictKind::Merging
            },
        })
    }
}

fn cross(u: Vec2, v: Vec2) -> f64 {
    u.x * v.y - u.y * v.x
}

fn difference(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}

/// Clip a moving point to the union of an oriented strip and its round end caps.
fn capsule_interval(origin: Vec2, travel: Vec2, axis: Vec2, radius: f64) -> Option<(f64, f64)> {
    let mut result: Option<(f64, f64)> = None;
    let mut include = |lo: f64, hi: f64| {
        let (lo, hi) = (lo.max(0.0), hi.min(1.0));
        if lo < hi {
            result = Some(result.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
        }
    };
    let axis_sq = axis.dot(axis);
    if axis_sq > 0.0 {
        let strip = |p: f64, d: f64, lower: f64, upper: f64| {
            if d == 0.0 {
                return (p >= lower && p <= upper).then_some((0.0, 1.0));
            }
            let (a, b) = ((lower - p) / d, (upper - p) / d);
            Some((a.min(b), a.max(b)))
        };
        let width = radius * axis_sq.sqrt();
        if let Some((a, b)) = strip(origin.dot(axis), travel.dot(axis), 0.0, axis_sq)
            && let Some((c, d)) = strip(cross(axis, origin), cross(axis, travel), -width, width)
        {
            include(a.max(c), b.min(d));
        }
    }
    let travel_sq = travel.dot(travel);
    for offset in [origin, difference(origin, axis)] {
        let c = offset.dot(offset) - radius * radius;
        if travel_sq == 0.0 {
            if c < 0.0 {
                include(0.0, 1.0);
            }
            continue;
        }
        let b = offset.dot(travel);
        let discriminant = b * b - travel_sq * c;
        if discriminant > 0.0 {
            let root = discriminant.sqrt();
            include((-b - root) / travel_sq, (-b + root) / travel_sq);
        }
    }
    result
}
