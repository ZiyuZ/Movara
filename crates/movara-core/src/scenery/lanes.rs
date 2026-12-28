//! Project roadside solids onto the occupied part of a strip once per map.
//! A rider needs to see a pier before reaching it, including on a curve.
use super::{Bounds, StaticIndex, normal, offset, xyz};
use crate::{DirectedLane, Vec2, network::walk::delta};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Intrusion {
    pub start: f64,
    pub end: f64,
    pub right: f64,
    pub left: f64,
}

impl StaticIndex {
    pub fn intrusions(&self, lane: &DirectedLane, height: f64) -> Vec<Intrusion> {
        let mut intervals: Vec<Intrusion> = Vec::new();
        let Some(root) = &self.root else {
            return intervals;
        };
        if lane.is_junction_lane || lane.widths.len() != lane.polyline.len() {
            return intervals;
        }
        let mut seen = std::collections::BTreeMap::<usize, usize>::new();
        for (i, pair) in lane.polyline.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let run = offset(b, a);
            let length = run.length();
            let half = lane.widths[i].max(lane.widths[i + 1]) * 0.5;
            if length < 1e-6 || half < 0.1 {
                continue;
            }
            let along = Vec2::new(run.x / length, run.y / length);
            let left = normal(along);
            let area = Bounds::segment(xyz(a), xyz(b), half, height);
            root.visit(&self.solids, area, &mut |solid| {
                // Clip the projected box to this segment. Projecting the
                // entire length of an angled wall would close a clear lane.
                let corners = solid.corners(0.).map(|q| {
                    let d = delta(q, a.xy());
                    Vec2::new(d.dot(along), d.dot(left))
                });
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                let mut right = f64::INFINITY;
                let mut side = f64::NEG_INFINITY;
                for j in 0..4 {
                    let (p, q) = (corners[j], corners[(j + 1) % 4]);
                    if p.x.min(q.x) > length || p.x.max(q.x) < 0. {
                        continue;
                    }
                    for v in [p, q] {
                        let x = v.x.clamp(0., length);
                        let y = if p.x == q.x {
                            v.y
                        } else {
                            p.y + (x - p.x) / (q.x - p.x) * (q.y - p.y)
                        };
                        lo = lo.min(x);
                        hi = hi.max(x);
                        right = right.min(y);
                        side = side.max(y);
                    }
                }
                // Ignore the kerb margin already reserved by the rider.
                if lo > hi || right >= half - 0.08 || side <= 0.08 - half {
                    return;
                }
                let mid = lo.midpoint(hi);
                let u = (offset(a, solid.center).dot(solid.axis) + mid * along.dot(solid.axis))
                    .clamp(-solid.half, solid.half);
                let z = solid.center.z + solid.grade * u;
                let road = a.z + (b.z - a.z) * (mid / length);
                if z >= road + height || z + solid.height <= road {
                    return;
                }
                let start = lane.stations[i] + lo;
                let end = lane.stations[i] + hi;
                if let Some(&idx) = seen.get(&solid.index) {
                    let old = &mut intervals[idx];
                    if old.end + 0.01 >= start {
                        old.end = end;
                        old.right = old.right.min(right);
                        old.left = old.left.max(side);
                        return;
                    }
                }
                seen.insert(solid.index, intervals.len());
                intervals.push(Intrusion {
                    start,
                    end,
                    right,
                    left: side,
                });
            });
        }
        intervals
    }
}
