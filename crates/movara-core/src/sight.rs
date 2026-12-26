//! Opt-in static visibility queries in Z-up map coordinates.
//! Entry fractions include contact at either endpoint and grazing hits.
use crate::{Vec2, Vec3, math::polygon_contains};

#[derive(Debug, Clone, Copy)]
pub struct SightLine {
    pub from: Vec3,
    pub to: Vec3,
}

impl SightLine {
    pub fn point(self, t: f64) -> Vec3 {
        let lerp = |a: f64, b: f64| a + (b - a) * t;
        Vec3::new(
            lerp(self.from.x, self.to.x),
            lerp(self.from.y, self.to.y),
            lerp(self.from.z, self.to.z),
        )
    }

    fn clip_z(self, base: f64, height: f64) -> Option<(f64, f64)> {
        let dz = self.to.z - self.from.z;
        if dz == 0.0 {
            return (base..=base + height)
                .contains(&self.from.z)
                .then_some((0., 1.));
        }
        let a = (base - self.from.z) / dz;
        let b = (base + height - self.from.z) / dz;
        let lo = a.min(b).max(0.);
        let hi = a.max(b).min(1.);
        (lo <= hi).then_some((lo, hi))
    }

    /// First contact with a simple, possibly concave polygon extruded upward.
    pub fn prism_entry(self, vertices: &[Vec2], base: f64, height: f64) -> Option<f64> {
        let (lo, hi) = self.clip_z(base, height)?;
        // The first point in the height slab may already be inside the footprint.
        if polygon_contains(vertices, self.point(lo).xy()) {
            return Some(lo);
        }
        let dx = self.to.x - self.from.x;
        let dy = self.to.y - self.from.y;
        let mut first = None;
        for (&a, &b) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
            let (ex, ey) = (b.x - a.x, b.y - a.y);
            let det = dx * ey - dy * ex;
            // A collinear approach from outside enters at an adjacent edge.
            if det == 0. {
                continue;
            }
            let (x, y) = (a.x - self.from.x, a.y - self.from.y);
            let t = (x * ey - y * ex) / det;
            let u = (x * dy - y * dx) / det;
            if (lo..=hi).contains(&t) && (0.0..=1.).contains(&u) {
                first = Some(t.min(first.unwrap_or(hi)));
            }
        }
        first
    }

    /// First contact with a vertical circular frustum, including both caps.
    pub fn frustum_entry(
        self,
        base: Vec3,
        height: f64,
        bottom_radius: f64,
        top_radius: f64,
    ) -> Option<f64> {
        let (lo, hi) = self.clip_z(base.z, height)?;
        let start = self.point(lo);
        let end = self.point(hi);
        let radius = |z: f64| {
            bottom_radius + (top_radius - bottom_radius) * ((z - base.z) / height).clamp(0., 1.)
        };
        let r = radius(start.z);
        let dr = radius(end.z) - r;
        let offset = Vec2::new(start.x - base.x, start.y - base.y);
        let delta = Vec2::new(end.x - start.x, end.y - start.y);
        // Squared distance minus squared radius is quadratic on the clipped
        // interval. Evaluate in local coordinates to retain small trunk radii.
        let residual = |s: f64| {
            let p = Vec2::new(offset.x + delta.x * s, offset.y + delta.y * s);
            p.length_squared() - (r + dr * s).powi(2)
        };
        if residual(0.) <= 0. {
            return Some(lo);
        }
        let a = delta.length_squared() - dr * dr;
        let mut right = if a > 0. {
            ((r * dr - offset.dot(delta)) / a).clamp(0., 1.)
        } else {
            1.
        };
        if residual(right) > 0. {
            return None;
        }
        // Bisect only hits. A direct discriminant loses precision on long rays.
        let mut left = 0.;
        for _ in 0..53 {
            let mid = (left + right) * 0.5;
            if residual(mid) < 0. {
                right = mid;
            } else {
                left = mid;
            }
        }
        Some(lo + (hi - lo) * right)
    }
}
