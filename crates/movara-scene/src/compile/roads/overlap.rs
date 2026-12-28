use super::*;

#[derive(Clone, Copy)]
struct Extent {
    x: (f64, f64),
    y: (f64, f64),
}

impl Extent {
    fn pavement<'a>(points: impl Iterator<Item = &'a movara_core::Vec3>) -> Self {
        let empty = (f64::INFINITY, f64::NEG_INFINITY);
        let mut bounds = Self { x: empty, y: empty };
        for p in points {
            bounds.x.0 = bounds.x.0.min(p.x);
            bounds.x.1 = bounds.x.1.max(p.x);
            bounds.y.0 = bounds.y.0.min(p.y);
            bounds.y.1 = bounds.y.1.max(p.y);
        }
        bounds
    }

    fn strip(g: &PlanGeometry, width: f64, sin: f64, cos: f64) -> Self {
        // 'strips' has already included the outside of each arc. Enclose
        // each rotated rectangle, retaining the full end caps and a small
        // round-off guard even where joined road seams meet tangentially.
        let interval = |x: f64, tangent: f64, normal: f64| {
            let end = x + g.length * tangent;
            let margin = width * normal.abs() + 1e-6;
            (x.min(end) - margin, x.max(end) + margin)
        };
        Self {
            x: interval(g.x, cos, sin),
            y: interval(g.y, sin, cos),
        }
    }

    fn intersects(self, other: Self) -> bool {
        self.x.1 >= other.x.0
            && other.x.1 >= self.x.0
            && self.y.1 >= other.y.0
            && other.y.1 >= self.y.0
    }
}

/// Explicit topology (e.g. an imported interchange) must never be silently
/// overwritten or crossed by a disconnected road on the same level.
pub(crate) fn check_explicit(
    layout: &ProjectLayout,
    resolved: &movara_core::RoadLayout,
    network: &movara_core::RoadNetwork,
) -> Result<(), CoreError> {
    let original = layout
        .roads
        .iter()
        .filter(|r| !r.auto_junctions)
        .map(|r| r.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    if original.is_empty() {
        return Ok(());
    }
    // Test full authored axes, including the spaces reserved for junctions.
    // Only the actual cut in an imported road may let a branch pass through.
    let explicit = resolved
        .roads
        .iter()
        .filter(|r| {
            original.contains(r.id.as_str())
                || (r.junction_id.is_none()
                    && r.id
                        .split_once('@')
                        .is_some_and(|(id, _)| original.contains(id)))
        })
        .map(|r| &r.id)
        .collect::<std::collections::BTreeSet<_>>();
    // Preserve the order in which actual conflicts are reported. Most
    // explicit lanes on a large map are far away from any given strip.
    let surfaces: Vec<_> = network
        .view
        .road_surfaces
        .iter()
        .filter(|s| explicit.contains(&s.key.road_id))
        .map(|s| {
            let extent = Extent::pavement(s.inner_boundary.iter().chain(&s.outer_boundary));
            (extent, s)
        })
        .collect();
    for road in layout.roads.iter().filter(|r| r.auto_junctions) {
        let joined: std::collections::BTreeSet<_> = resolved
            .roads
            .iter()
            .filter(|r| {
                r.id == road.id
                    || (r.id.split_once('@').is_some_and(|(id, _)| id == road.id)
                        && !explicit.contains(&r.id))
            })
            .flat_map(|r| [&r.predecessor, &r.successor])
            .flatten()
            .filter(|link| link.element_type == LinkElementType::Road)
            .map(|link| &link.element_id)
            .collect();
        for (g, half_width) in strips(road)? {
            let (s, c) = g.hdg.sin_cos();
            let bounds = Extent::strip(&g, half_width, s, c);
            let local = |p: movara_core::Vec3| {
                let (x, y) = (p.x - g.x, p.y - g.y);
                let u = x * c + y * s;
                [u, y * c - x * s, p.z]
            };
            let edge_hits = |a: movara_core::Vec3, b: movara_core::Vec3, seam: f64| {
                let (a, b) = (local(a), local(b));
                let (mut lo, mut hi) = (0_f64, 1_f64);
                // Contact along the boundary of a tangent continuation has zero area.
                for (i, (min, max)) in [(seam, g.length - seam), (-half_width, half_width)]
                    .into_iter()
                    .enumerate()
                {
                    let d = b[i] - a[i];
                    if d.abs() < 1e-10 {
                        if a[i] < min || a[i] > max {
                            return false;
                        }
                    } else {
                        let (u, v) = ((min - a[i]) / d, (max - a[i]) / d);
                        lo = lo.max(u.min(v));
                        hi = hi.min(u.max(v));
                    }
                }
                if lo > hi {
                    return false;
                }
                let station = |t: f64| (g.s + a[0] + t * (b[0] - a[0])).clamp(0., road.length);
                let height = |t: f64| a[2] + t * (b[2] - a[2]);
                let (x, y) = (station(lo), station(hi));
                let [low, high] = profile::range(road, x.min(y), x.max(y));
                let (u, v) = (height(lo), height(hi));
                (low - u.max(v)).max(u.min(v) - high) < profile::CLEARANCE - 1e-6
            };
            for &(extent, surface) in &surfaces {
                if !extent.intersects(bounds) {
                    continue;
                }
                let seam = if joined.contains(&surface.key.road_id) {
                    1e-7
                } else {
                    0.
                };
                let inner = &surface.inner_boundary;
                let outer = &surface.outer_boundary;
                if inner
                    .iter()
                    .zip(outer)
                    .any(|(&a, &b)| edge_hits(a, b, seam))
                    || [inner, outer].iter().any(|line| {
                        line.windows(2)
                            .any(|pair| edge_hits(pair[0], pair[1], seam))
                    })
                {
                    return Err(invalid(format!(
                        "Road {} overlaps existing road {}. Choose a clear, level stretch with a supported cross-section",
                        road.id, surface.key.road_id
                    )));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use movara_core::Vec3;

    #[test]
    fn strip_bounds_keep_all_corners_and_long_edges_crossing_between_samples() {
        for i in 0..36 {
            let g = PlanGeometry {
                x: -348.3,
                y: 72.4,
                s: 39.,
                length: 73.,
                hdg: (i as f64 * 10.).to_radians(),
                kind: PlanGeometryKind::Line,
            };
            let (s, c) = g.hdg.sin_cos();
            let strip = Extent::strip(&g, 10., s, c);
            let at = |u: f64, v: f64| Vec3::new(g.x + u * c - v * s, g.y + u * s + v * c, 0.);
            for u in [0., g.length] {
                for v in [-10., 10.] {
                    let corner = Extent::pavement([at(u, v)].iter());
                    assert!(strip.intersects(corner));
                }
            }
            let crossing = Extent::pavement([at(12., -120.), at(12., 120.)].iter());
            assert!(strip.intersects(crossing));
            let remote = Extent::pavement([at(300., 0.), at(300., 10.)].iter());
            assert!(!strip.intersects(remote));
        }
    }
}
