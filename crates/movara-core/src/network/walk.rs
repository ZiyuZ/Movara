use super::{RoadSurface, geometry::sample_segment_pose};
use crate::{CoreError, Pose3, Vec2, Vec3, math::normalize_angle, road_layout::map_error};
use std::f64::consts::PI;
pub(crate) const RADIUS: f64 = 0.35;
#[derive(Debug, Clone)]
pub(crate) struct WalkingPath {
    pub(crate) points: Vec<Vec3>,
    pub(crate) stations: Vec<f64>,
    pub(crate) half_width: f64,
    pub(crate) widths: Vec<f64>,
    pub(crate) offset: f64,
    pub(crate) surface: Option<usize>,
    pub(crate) exits: [Vec<(usize, f64)>; 2],
}

impl WalkingPath {
    pub(crate) fn new(points: &[Vec3]) -> Result<Self, CoreError> {
        let mut points = points.to_vec();
        points.dedup();
        if points.len() < 2 {
            return Err(map_error(
                "walking path requires at least two distinct points",
            ));
        }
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
        Ok(Self {
            points,
            stations,
            half_width: 0.,
            widths: Vec::new(),
            offset: 0.0,
            surface: None,
            exits: Default::default(),
        })
    }

    pub(crate) fn length(&self) -> f64 {
        self.stations.last().copied().unwrap_or(0.0)
    }

    pub(crate) fn pose(&self, s: f64, direction: f64) -> Result<Pose3, CoreError> {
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

pub(crate) fn delta(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}
pub(crate) fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}
pub(crate) fn projection(p: Vec2, a: Vec2, b: Vec2) -> (f64, f64) {
    let d = delta(b, a);
    let v = delta(p, a);
    let t = (v.dot(d) / d.length_squared().max(1e-20)).clamp(0., 1.);
    (t, Vec2::new(v.x - t * d.x, v.y - t * d.y).length_squared())
}

pub(crate) fn segment_clearance2(a: Vec2, b: Vec2, u: Vec2, v: Vec2) -> f64 {
    let travel = delta(b, a);
    let curb = delta(v, u);
    if cross(travel, delta(u, a)) * cross(travel, delta(v, a)) < 0.
        && cross(curb, delta(a, u)) * cross(curb, delta(b, u)) < 0.
    {
        return 0.;
    }
    projection(a, u, v)
        .1
        .min(projection(b, u, v).1)
        .min(projection(u, a, b).1)
        .min(projection(v, a, b).1)
}

impl WalkingPath {
    // Stations remain useful for topological routing and subsequent commands.
    // They do not determine the physical pose of a point-targeted walker.
    pub(crate) fn station_at(&self, p: Vec2) -> f64 {
        let mut best = f64::INFINITY;
        let mut station = 0.;
        for (i, w) in self.points.windows(2).enumerate() {
            let (t, d) = projection(p, w[0].xy(), w[1].xy());
            if d < best {
                best = d;
                station = self.stations[i] + (self.stations[i + 1] - self.stations[i]) * t;
            }
        }
        station
    }
}

fn triangle(p: Vec2, a: Vec3, b: Vec3, c: Vec3) -> Option<Vec3> {
    let u = delta(b.xy(), a.xy());
    let v = delta(c.xy(), a.xy());
    let w = delta(p, a.xy());
    let det = cross(u, v);
    if det.abs() < 1e-12 {
        return None;
    }
    let (s, t) = (cross(w, v) / det, cross(u, w) / det);
    (s >= -1e-8 && t >= -1e-8 && s + t <= 1. + 1e-8)
        .then(|| Vec3::new(p.x, p.y, a.z + (b.z - a.z) * s + (c.z - a.z) * t))
}

impl RoadSurface {
    pub(crate) fn ground(&self, p: Vec2) -> Option<Vec3> {
        self.inner_boundary
            .windows(2)
            .zip(self.outer_boundary.windows(2))
            .find_map(|(a, b)| {
                triangle(p, a[0], a[1], b[0]).or_else(|| triangle(p, b[0], a[1], b[1]))
            })
    }

    // Distance between the whole swept segment and each curb, including
    // the inside of a bend or a short narrowing between the two endpoints.
    pub(crate) fn clear_step(&self, a: Vec2, b: Vec2) -> bool {
        [&self.inner_boundary, &self.outer_boundary]
            .into_iter()
            .all(|edge| {
                edge.windows(2).all(|w| {
                    segment_clearance2(a, b, w[0].xy(), w[1].xy()) >= RADIUS.powi(2) - 1e-9
                })
            })
    }

    pub(crate) fn route_across(
        &self,
        path: &WalkingPath,
        from: Vec3,
        goal: Vec3,
    ) -> Result<Vec<Vec3>, CoreError> {
        let mut result = vec![from];
        if !self.clear_step(from.xy(), goal.xy()) {
            // Subdivide a blocked chord at the sampled path stations. Keep
            // long unobstructed diagonals instead of following every sample.
            let (a, b) = (path.station_at(from.xy()), path.station_at(goal.xy()));
            let mut via: Vec<_> = path
                .points
                .iter()
                .zip(&path.stations)
                .filter(|&(_, s)| *s > a.min(b) && *s < a.max(b))
                .map(|(&p, _)| p)
                .collect();
            if a > b {
                via.reverse();
            }
            fn connect(
                surface: &RoadSurface,
                result: &mut Vec<Vec3>,
                via: &[Vec3],
                goal: Vec3,
            ) -> Result<(), CoreError> {
                let a = result.last().unwrap().xy();
                if !surface.clear_step(a, goal.xy()) {
                    let mid = via.len() / 2;
                    let Some(&p) = via.get(mid) else {
                        return Err(map_error("No walkable path with enough curb clearance"));
                    };
                    connect(surface, result, &via[..mid], p)?;
                    connect(surface, result, &via[mid + 1..], goal)?;
                } else {
                    result.push(goal);
                }
                Ok(())
            }
            connect(self, &mut result, &via, goal)?;
        } else {
            result.push(goal);
        }
        Ok(result)
    }
}
