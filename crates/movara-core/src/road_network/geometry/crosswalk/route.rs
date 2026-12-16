//! The two transverse ends are portals. Every other edge, including the
//! boundary of an island, constrains the entire swept disk of a pedestrian.
use super::*;
use crate::road_network::{NetworkPedestrian, walk_area::segment_clearance2};

pub(super) struct Route {
    pub points: Vec<Vec3>,
    pub center: Vec3,
    pub heading: f64,
    pub length: f64,
    pub width: f64,
}

fn edges(ring: &[Vec3]) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

pub(super) fn area(ring: &[Vec3]) -> f64 {
    let p = ring[0];
    edges(ring)
        .map(|(a, b)| (a.x - p.x) * (b.y - p.y) - (a.y - p.y) * (b.x - p.x))
        .sum::<f64>()
        * 0.5
}

fn distance(a: Vec3, b: Vec3) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}
fn mix(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    super::super::blend_point(a, b, t)
}

// Integrate along the perimeter rather than averaging its vertices. A dense
// curve on just one side must not rotate the inferred crossing direction.
fn direction(ring: &[Vec3], hint: f64) -> Vec2 {
    let (mut x, mut y, mut w) = (0., 0., 0.);
    for (a, b) in edges(ring) {
        let d = distance(a, b);
        x += (a.x + b.x) * 0.5 * d;
        y += (a.y + b.y) * 0.5 * d;
        w += d;
    }
    let (x, y) = (x / w, y / w);
    let (mut xx, mut xy, mut yy) = (0., 0., 0.);
    for (a, b) in edges(ring) {
        let d = distance(a, b) / 6.;
        let (u, v, r, s) = (a.x - x, a.y - y, b.x - x, b.y - y);
        xx += d * 2. * (u * u + u * r + r * r);
        yy += d * 2. * (v * v + v * s + s * s);
        xy += d * (2. * u * v + u * s + r * v + 2. * r * s);
    }
    let mut angle = if (xx - yy).hypot(2. * xy) < 1e-7 * (xx + yy) {
        hint
    } else {
        0.5 * (2. * xy).atan2(xx - yy)
    };
    if (angle - hint).cos() < -1e-6 {
        angle += PI;
    }
    Vec2::new(angle.cos(), angle.sin())
}

struct Area {
    edges: Vec<(Vec3, Vec3)>,
    portals: [Option<usize>; 2],
}
impl Area {
    fn clearance(&self, a: Vec3, b: Vec3) -> f64 {
        let mut d = f64::INFINITY;
        for (i, &(u, v)) in self.edges.iter().enumerate() {
            if !self.portals.contains(&Some(i)) {
                d = d.min(segment_clearance2(a.xy(), b.xy(), u.xy(), v.xy()));
                if d < NetworkPedestrian::RADIUS.powi(2) - 1e-10 {
                    return 0.;
                }
            }
        }
        d.sqrt()
    }
    // Intersect a transverse line with all rings. Sorted pairs are walkable
    // intervals. Heights interpolate between the two actual boundary points.
    fn candidates(&self, axis: Vec2, x: f64) -> Vec<Vec3> {
        let mut hits = Vec::new();
        for &(a, b) in &self.edges {
            let (lo, hi) = (a.xy().dot(axis), b.xy().dot(axis));
            if (lo > x) != (hi > x) {
                hits.push(mix(a, b, (x - lo) / (hi - lo)));
            }
        }
        let side = Vec2::new(-axis.y, axis.x);
        hits.sort_by(|a, b| a.xy().dot(side).total_cmp(&b.xy().dot(side)));
        let mut out = Vec::new();
        for &[a, b] in hits.as_chunks::<2>().0 {
            let span = distance(a, b);
            if span < 2. * NetworkPedestrian::RADIUS {
                continue;
            }
            let steps = (span / 0.25).ceil().clamp(2., 20.) as usize;
            for i in 0..=steps {
                let t = (i as f64 / steps as f64 - 0.5)
                    * (1. - 2. * NetworkPedestrian::RADIUS / span)
                    + 0.5;
                let p = mix(a, b, t);
                if self.clearance(p, p) > 0. {
                    out.push(p);
                }
            }
        }
        out
    }
    // A curved cap is often split into many short chords. It has no open
    // straight portal of its own. Enter a little inside the cap, where the
    // whole pedestrian disk first fits, while retaining all boundary checks.
    fn inset(&self, axis: Vec2, tip: Vec3, sign: f64, length: f64) -> Option<Vec3> {
        let station = tip.xy().dot(axis);
        for i in 0..8 {
            let delta = NetworkPedestrian::RADIUS + i as f64 * 0.1;
            if delta > 0.25 * length {
                break;
            }
            let row = self.candidates(axis, station + sign * delta);
            if let Some(p) = row
                .into_iter()
                .filter(|&p| distance(tip, p) <= 2. * delta)
                .min_by(|&a, &b| distance(tip, a).total_cmp(&distance(tip, b)))
            {
                return Some(p);
            }
        }
        None
    }

    // A straight connection is preferred. If a curb or island blocks it,
    // retain the least-cost reachable predecessor for each section sample.
    fn detour(&self, a: Vec3, b: Vec3, axis: Vec2) -> Vec<Vec3> {
        let n = (distance(a, b) / 0.25).ceil().clamp(2., 512.) as usize;
        let mut nodes = vec![(a, 0., 0usize)];
        let mut previous = 0..1;
        for i in 1..=n {
            let x = mix(a, b, i as f64 / n as f64).xy().dot(axis);
            let candidates = if i == n {
                vec![b]
            } else {
                self.candidates(axis, x)
            };
            let start = nodes.len();
            for p in candidates {
                let mut best = None;
                for j in previous.clone() {
                    let (q, cost, _) = nodes[j];
                    let d = distance(p, q);
                    let c = self.clearance(p, q);
                    if c > 0. {
                        let score = cost + d * (1. + 0.06 / c);
                        if best.is_none_or(|(v, _)| score < v) {
                            best = Some((score, j));
                        }
                    }
                }
                if let Some((cost, j)) = best {
                    nodes.push((p, cost, j));
                }
            }
            previous = start..nodes.len();
            if previous.is_empty() {
                return vec![];
            }
        }
        let mut points = vec![b];
        let mut i = nodes.len() - 1;
        while i != 0 {
            let mut next = nodes[i].2;
            while next != 0 && self.clearance(nodes[i].0, nodes[nodes[next].2].0) > 0. {
                next = nodes[next].2;
            }
            points.push(nodes[next].0);
            i = next;
        }
        points.reverse();
        points
    }
}

pub(super) fn through(rings: &[Vec<Vec3>], hint: f64) -> Route {
    let outer = &rings[0];
    let axis = direction(outer, hint);
    let sides: Vec<_> = rings.iter().flat_map(|ring| edges(ring)).collect();
    let (lo, hi) = outer
        .iter()
        .map(|p| p.xy().dot(axis))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| {
            (lo.min(s), hi.max(s))
        });
    let portal = |sign: f64| {
        let score = |p: Vec3| sign * p.xy().dot(axis);
        let mid = |i: usize| mix(sides[i].0, sides[i].1, 0.5);
        let edge = (0..outer.len())
            .filter(|&i| {
                let (a, b) = sides[i];
                score(mid(i)) > sign * 0.5 * (lo + hi)
                    && (a.xy().dot(axis) - b.xy().dot(axis)).abs() < 0.9 * distance(a, b)
            })
            .max_by(|&i, &j| score(mid(i)).total_cmp(&score(mid(j))))
            .filter(|&i| distance(sides[i].0, sides[i].1) >= 2. * NetworkPedestrian::RADIUS);
        let tip = edge.map_or_else(
            || {
                *outer
                    .iter()
                    .max_by(|&&a, &&b| score(a).total_cmp(&score(b)))
                    .unwrap()
            },
            mid,
        );
        (edge, tip)
    };
    let [(left, a), (right, b)] = [portal(-1.), portal(1.)];
    let portals = [left, right];
    let domain = Area {
        edges: sides,
        portals,
    };
    let span = distance(a, b);
    let route = |a: Vec3, b: Vec3| {
        if distance(a, b) < 1e-6 || !contains(rings, a.xy()) || !contains(rings, b.xy()) {
            vec![]
        } else if domain.clearance(a, b) > 0. && contains(rings, mix(a, b, 0.5).xy()) {
            vec![a, b]
        } else {
            domain.detour(a, b, axis)
        }
    };
    let start = if left.is_some() {
        Some(a)
    } else {
        domain.inset(axis, a, 1., span)
    };
    let end = if right.is_some() {
        Some(b)
    } else {
        domain.inset(axis, b, -1., span)
    };
    let mut points = match (start, end) {
        (Some(start), Some(end)) => route(start, end),
        _ => vec![],
    };
    let mut length = 0.;
    let mut width = f64::INFINITY;
    for w in points.windows(2) {
        length += distance(w[0], w[1]);
        width = width.min(2. * domain.clearance(w[0], w[1]));
    }
    if points.is_empty() {
        length = span.max(area(outer).abs().sqrt());
        width = area(outer).abs() / length;
    }
    let mut center = mix(a, b, 0.5);
    let mut remaining = length * 0.5;
    for w in points.windows(2) {
        let d = distance(w[0], w[1]);
        if remaining <= d {
            center = mix(w[0], w[1], remaining / d);
            break;
        }
        remaining -= d;
    }
    // On an oblique portal a lateral offset can cross a cap prematurely.
    // Inset both ends just enough to cover both directed trajectories.
    if points.len() == 2 {
        let offset = (width * 0.5 - 0.4).clamp(0., 0.46);
        let (a, b) = (points[0], points[1]);
        for (i, edge) in portals.into_iter().enumerate() {
            let Some(edge) = edge else { continue };
            let (p, q) = domain.edges[edge];
            let cos =
                ((p.x - q.x) * (b.x - a.x) + (p.y - q.y) * (b.y - a.y)) / (distance(p, q) * length);
            let inset = offset * cos.abs() / (1. - cos * cos).sqrt().max(1e-8);
            points[i] = mix([a, b][i], [b, a][i], (inset / length).min(0.4));
        }
    }
    Route {
        points,
        center,
        heading: (b.y - a.y).atan2(b.x - a.x),
        length,
        width,
    }
}
