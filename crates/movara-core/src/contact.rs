//! Continuous interval contact detection (2D full-footprint CCD) and active contact tracking.

use serde::{Deserialize, Serialize};

use crate::entity::{ContactId, EntityId, Footprint};
use crate::math::{Pose3, Vec2, Vec3, normalize_angle};

/// Sample along a single logic step `[0, dt]` for continuous contact detection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PoseSample {
    /// Local elapsed time within the step (`0.0 <= t <= dt`).
    pub t: f64,
    pub pose: Pose3,
}

/// Active contact process. The controlled vehicle is first for ego contacts.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ActiveContact {
    pub id: ContactId,
    pub first: EntityId,
    pub second: EntityId,
    /// Midpoint of the two body centers when contact began, in core coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_point: Option<Vec3>,
}

/// Swept motion trajectory of one entity across `[t_start, t_end]` within a logic step.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SweptEntity {
    pub id: EntityId,
    pub footprint: Footprint,
    pub samples: Vec<PoseSample>,
}

/// Static overlap test between two 2D footprints at given poses (SAT for OBB/OBB, OBB/Circle, Circle/Circle).
pub fn footprints_overlap(
    footprint_a: Footprint,
    pose_a: Pose3,
    footprint_b: Footprint,
    pose_b: Pose3,
) -> bool {
    let delta = Vec2::new(
        pose_b.position.x - pose_a.position.x,
        pose_b.position.y - pose_a.position.y,
    );
    let axes = |yaw: f64| {
        let (sin, cos) = yaw.sin_cos();
        [Vec2::new(cos, sin), Vec2::new(-sin, cos)]
    };
    let rectangle_circle = |length: f64, width: f64, yaw, radius| {
        let [forward, lateral] = axes(yaw);
        let x = (delta.dot(forward).abs() - length * 0.5).max(0.0);
        let y = (delta.dot(lateral).abs() - width * 0.5).max(0.0);
        x.hypot(y) <= radius
    };
    match (footprint_a, footprint_b) {
        (Footprint::Circle { radius: a }, Footprint::Circle { radius: b }) => {
            delta.x.hypot(delta.y) <= a + b
        }
        (Footprint::Rectangle { length, width }, Footprint::Circle { radius }) => {
            rectangle_circle(length, width, pose_a.yaw, radius)
        }
        (Footprint::Circle { radius }, Footprint::Rectangle { length, width }) => {
            rectangle_circle(length, width, pose_b.yaw, radius)
        }
        (
            Footprint::Rectangle {
                length: la,
                width: wa,
            },
            Footprint::Rectangle {
                length: lb,
                width: wb,
            },
        ) => {
            let a = axes(pose_a.yaw);
            let b = axes(pose_b.yaw);
            a.into_iter().chain(b).all(|axis| {
                let ra = (la * 0.5) * axis.dot(a[0]).abs() + (wa * 0.5) * axis.dot(a[1]).abs();
                let rb = (lb * 0.5) * axis.dot(b[0]).abs() + (wb * 0.5) * axis.dot(b[1]).abs();
                delta.dot(axis).abs() <= ra + rb
            })
        }
    }
}

/// Interpolate an entity pose along ordered `samples` at local time `t`.
pub(crate) fn interpolate_pose(samples: &[PoseSample], t: f64) -> Pose3 {
    let next = samples.partition_point(|sample| sample.t <= t);
    if next == 0 {
        return samples[0].pose;
    }
    let start = samples[next - 1];
    let Some(end) = samples.get(next) else {
        return start.pose;
    };
    if t == start.t || start.pose == end.pose {
        return start.pose;
    }
    let fraction = (t - start.t) / (end.t - start.t);
    let lerp = |a: f64, b: f64| a * (1.0 - fraction) + b * fraction;
    Pose3 {
        position: Vec3::new(
            lerp(start.pose.position.x, end.pose.position.x),
            lerp(start.pose.position.y, end.pose.position.y),
            lerp(start.pose.position.z, end.pose.position.z),
        ),
        yaw: normalize_angle(start.pose.yaw + fraction * yaw_delta(start.pose.yaw, end.pose.yaw)),
        pitch: lerp(start.pose.pitch, end.pose.pitch),
        roll: lerp(start.pose.roll, end.pose.roll),
    }
}

fn yaw_delta(start: f64, end: f64) -> f64 {
    normalize_angle(normalize_angle(end) - normalize_angle(start))
}

fn sweep_box(from: Vec2, to: Vec2, half_x: f64, half_y: f64) -> Option<(f64, f64)> {
    let (mut enter, mut exit) = (0.0_f64, 1.0_f64);
    for (start, end, half) in [(from.x, to.x, half_x), (from.y, to.y, half_y)] {
        if start == end {
            if start.abs() > half {
                return None;
            }
        } else {
            let near = (-half - start) / (end - start);
            let far = (half - start) / (end - start);
            enter = enter.max(near.min(far));
            exit = exit.min(near.max(far));
        }
    }
    (enter <= exit).then_some((enter, exit))
}

fn sweep_circle(from: Vec2, to: Vec2, radius: f64) -> Option<f64> {
    let delta = Vec2::new(to.x - from.x, to.y - from.y);
    let length = delta.x.hypot(delta.y);
    if length == 0.0 || !length.is_finite() {
        return None;
    }
    let direction = Vec2::new(delta.x / length, delta.y / length);
    let nearest = -from.dot(direction);
    let offset = (from.x * direction.y - from.y * direction.x).abs();
    if offset > radius {
        return None;
    }
    let chord = ((radius - offset) * (radius + offset)).sqrt();
    let entry = (nearest - chord) / length;
    (0.0..=1.0).contains(&entry).then_some(entry)
}

fn sweep_rectangle_circle(
    from: Vec2,
    to: Vec2,
    yaw: f64,
    length: f64,
    width: f64,
    radius: f64,
) -> Option<f64> {
    let (sin, cos) = yaw.sin_cos();
    let local = |p: Vec2| Vec2::new(p.x * cos + p.y * sin, -p.x * sin + p.y * cos);
    let (from, to) = (local(from), local(to));
    let (x, y) = (0.5 * length, 0.5 * width);
    // The expanded rectangle consists of two strips and four rounded corners.
    let mut earliest = [
        sweep_box(from, to, x + radius, y),
        sweep_box(from, to, x, y + radius),
    ]
    .into_iter()
    .flatten()
    .map(|(entry, _)| entry)
    .min_by(f64::total_cmp);
    for (cx, cy) in [(-x, -y), (-x, y), (x, -y), (x, y)] {
        if let Some(entry) = sweep_circle(
            Vec2::new(from.x - cx, from.y - cy),
            Vec2::new(to.x - cx, to.y - cy),
            radius,
        ) && earliest.is_none_or(|first| entry < first)
        {
            earliest = Some(entry);
        }
    }
    earliest
}

pub(crate) fn pair_contact(a: &SweptEntity, b: &SweptEntity, start: f64, end: f64) -> Option<f64> {
    let overlap = |t| {
        footprints_overlap(
            a.footprint,
            interpolate_pose(&a.samples, t),
            b.footprint,
            interpolate_pose(&b.samples, t),
        )
    };
    let radius = |footprint| match footprint {
        Footprint::Rectangle { length, width } => (0.5 * length).hypot(0.5 * width),
        Footprint::Circle { radius } => radius,
    };
    let min_extent = |footprint| match footprint {
        Footprint::Rectangle { length, width } => 0.5 * length.min(width),
        Footprint::Circle { radius } => radius,
    };
    let ra = radius(a.footprint);
    let rb = radius(b.footprint);
    let spacing = 0.25 * min_extent(a.footprint).min(min_extent(b.footprint));
    let mut a_samples = a
        .samples
        .iter()
        .filter(|sample| sample.t > start && sample.t < end)
        .peekable();
    let mut b_samples = b
        .samples
        .iter()
        .filter(|sample| sample.t > start && sample.t < end)
        .peekable();
    let mut lo = start;
    loop {
        let hi = a_samples
            .peek()
            .map_or(end, |s| s.t)
            .min(b_samples.peek().map_or(end, |s| s.t));
        let a0 = interpolate_pose(&a.samples, lo);
        let a1 = interpolate_pose(&a.samples, hi);
        let b0 = interpolate_pose(&b.samples, lo);
        let b1 = interpolate_pose(&b.samples, hi);
        let from = Vec2::new(a0.position.x - b0.position.x, a0.position.y - b0.position.y);
        let to = Vec2::new(a1.position.x - b1.position.x, a1.position.y - b1.position.y);
        let radius_sum = ra + rb;
        if let Some((enter, exit)) = sweep_box(from, to, radius_sum, radius_sum) {
            if overlap(lo) {
                return Some(lo);
            }
            let entry = match (a.footprint, b.footprint) {
                (Footprint::Circle { radius: a }, Footprint::Circle { radius: b }) => {
                    sweep_circle(from, to, a + b)
                }
                (Footprint::Rectangle { length, width }, Footprint::Circle { radius })
                    if yaw_delta(a0.yaw, a1.yaw) == 0.0 =>
                {
                    sweep_rectangle_circle(from, to, a0.yaw, length, width, radius)
                }
                (Footprint::Circle { radius }, Footprint::Rectangle { length, width })
                    if yaw_delta(b0.yaw, b1.yaw) == 0.0 =>
                {
                    sweep_rectangle_circle(from, to, b0.yaw, length, width, radius)
                }
                _ => None,
            };
            if let Some(entry) = entry {
                return Some(lo + (hi - lo) * entry);
            }
            let relative_travel = (to.x - from.x).hypot(to.y - from.y);
            let turn_a = if matches!(a.footprint, Footprint::Rectangle { .. }) {
                ra * yaw_delta(a0.yaw, a1.yaw).abs()
            } else {
                0.0
            };
            let turn_b = if matches!(b.footprint, Footprint::Rectangle { .. }) {
                rb * yaw_delta(b0.yaw, b1.yaw).abs()
            } else {
                0.0
            };
            if relative_travel > 0.0 || turn_a > 0.0 || turn_b > 0.0 {
                let span = exit - enter;
                let count = ((((relative_travel * span) + (turn_a + turn_b) * span) / spacing)
                    .ceil() as usize)
                    .max(8);
                let sweep_start = lo + (hi - lo) * enter;
                let sweep_end = lo + (hi - lo) * exit;
                if overlap(sweep_start) {
                    return Some(sweep_start);
                }
                let mut previous = sweep_start;
                for index in 1..=count {
                    let current = if index == count {
                        sweep_end
                    } else {
                        sweep_start + (sweep_end - sweep_start) * (index as f64 / count as f64)
                    };
                    if overlap(current) {
                        let (mut left, mut right) = (previous, current);
                        while right - left > 1e-6 {
                            let mid = left.midpoint(right);
                            if mid == left || mid == right {
                                break;
                            }
                            if overlap(mid) {
                                right = mid;
                            } else {
                                left = mid;
                            }
                        }
                        return Some(left);
                    }
                    previous = current;
                }
            }
        }
        if hi == end {
            return None;
        }
        a_samples.next_if(|sample| sample.t == hi);
        b_samples.next_if(|sample| sample.t == hi);
        lo = hi;
    }
}

struct Projection {
    body: SweptEntity,
    kind: Option<crate::EntityKind>,
    height: f64,
    velocity: Vec3,
    min: Vec2,
    max: Vec2,
}

impl Projection {
    fn motor(&self) -> bool {
        matches!(
            self.kind,
            Some(crate::EntityKind::EgoVehicle | crate::EntityKind::BackgroundVehicle)
        )
    }
}

impl crate::WorldSnapshot {
    /// Project motor vehicle conflicts over five seconds at fixed velocities
    /// and headings. A missing second kind denotes a blocking road hazard.
    /// This diagnostic never feeds back into driving.
    pub fn projected_contacts(
        &self,
        mut visit: impl FnMut(EntityId, EntityId, Option<crate::EntityKind>, f64),
    ) {
        const HORIZON: f64 = 5.;
        let mut candidates = Vec::with_capacity(self.entities.len() + self.hazards.len());
        let mut add = |id, kind, footprint, pose: Pose3, height, velocity: Vec3| {
            let r = match footprint {
                Footprint::Rectangle { length, width } => length.hypot(width) * 0.5,
                Footprint::Circle { radius } => radius,
            };
            let p = pose.position;
            let mut end = pose;
            end.position.x += HORIZON * velocity.x;
            end.position.y += HORIZON * velocity.y;
            let q = end.position;
            candidates.push(Projection {
                body: SweptEntity {
                    id,
                    footprint,
                    samples: vec![
                        PoseSample { t: 0., pose },
                        PoseSample {
                            t: HORIZON,
                            pose: end,
                        },
                    ],
                },
                kind,
                height,
                velocity,
                min: Vec2::new(p.x.min(q.x) - r, p.y.min(q.y) - r),
                max: Vec2::new(p.x.max(q.x) + r, p.y.max(q.y) + r),
            });
        };
        for e in &self.entities {
            add(
                e.id,
                Some(e.kind),
                e.footprint,
                e.pose,
                e.height,
                e.linear_velocity,
            );
        }
        for h in self.hazards.iter().filter(|h| h.kind.is_blocking()) {
            add(
                EntityId(h.id),
                None,
                h.footprint(),
                h.pose,
                h.height,
                Vec3::ZERO,
            );
        }
        // Sweep projected bounds once per tick, then use the same continuous
        // footprint test as the simulator for each remaining unordered pair.
        candidates
            .sort_unstable_by(|a, b| a.min.x.total_cmp(&b.min.x).then(a.body.id.cmp(&b.body.id)));
        for (i, first) in candidates.iter().enumerate() {
            for second in &candidates[i + 1..] {
                if second.min.x > first.max.x {
                    break;
                }
                if second.min.y > first.max.y || first.min.y > second.max.y {
                    continue;
                }
                let (a, b) = if first.motor() {
                    (first, second)
                } else if second.motor() {
                    (second, first)
                } else {
                    continue;
                };
                let za = a.body.samples[0].pose.position.z;
                let zb = b.body.samples[0].pose.position.z;
                if !crate::are_vertically_separated(za, a.height, zb, b.height)
                    && let Some(t) = pair_contact(&a.body, &b.body, 0., HORIZON)
                    && t >= 0.
                    && !crate::are_vertically_separated(
                        za + t * a.velocity.z,
                        a.height,
                        zb + t * b.velocity.z,
                        b.height,
                    )
                {
                    visit(a.body.id, b.body.id, b.kind, t);
                }
            }
        }
    }
}
