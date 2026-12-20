use super::*;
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
            for surface in network
                .view
                .road_surfaces
                .iter()
                .filter(|s| explicit.contains(&s.key.road_id))
            {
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
