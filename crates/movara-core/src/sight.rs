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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concave_prism_enters_second_arm_after_descending_through_gap() {
        let u = [
            (0., 0.),
            (4., 0.),
            (4., 4.),
            (3., 4.),
            (3., 1.),
            (1., 1.),
            (1., 4.),
            (0., 4.),
        ]
        .map(|(x, y)| Vec2::new(x, y));
        let sight = |x, z, x2, z2| {
            SightLine {
                from: Vec3::new(x, 2., z),
                to: Vec3::new(x2, 2., z2),
            }
            .prism_entry(&u, 1., 2.)
        };
        assert_eq!(sight(1.5, 2., 2.5, 2.), None);
        assert_eq!(sight(0., 5., 4., 1.), Some(0.75));
        assert_eq!(sight(0.5, 5., 0.5, 1.), Some(0.5));
        assert_eq!(sight(0.5, 0., 0.5, 2.), Some(0.5));
        assert_eq!(sight(-1., 0., 4., 0.), None);
        assert_eq!(sight(-1., 2., 0., 2.), Some(1.));
        assert_eq!(sight(1., 3., 2., 3.), Some(0.));
    }

    #[test]
    fn frustum_caps_taper_and_tangent() {
        let hit = |x, y, z, x2, z2| {
            SightLine {
                from: Vec3::new(x, y, z),
                to: Vec3::new(x2, y, z2),
            }
            .frustum_entry(Vec3::ZERO, 2., 1., 0.5)
        };
        assert_eq!(hit(0., 0., 3., 0., 1.), Some(0.5));
        assert_eq!(hit(-2., 0.75, 1., 2., 1.), Some(0.5));
        assert_eq!(hit(-2., 0.75, 2., 2., 2.), None);
        assert_eq!(hit(-2., 0., 3., 2., 3.), None);
        assert_eq!(hit(0., 0., 1., 2., 1.), Some(0.));
        assert!((hit(0.75, 0., 2., 0.75, 0.).unwrap() - 0.5).abs() < 1e-12);
        assert!((hit(-2., 0., 0., 2., 2.).unwrap() - 2. / 7.).abs() < 1e-12);
    }
}
