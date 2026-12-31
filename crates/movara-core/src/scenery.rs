//! Stationary physical geometry. Author lengths in metres in the road
//! network's local Z-up frame. Build the spatial index once per map.
mod lanes;
use crate::{
    CoreError, Footprint, GuardrailKind, Pose3, RoadNetwork, Vec2, Vec3,
    contact::{PoseSample, interpolate_pose},
    math::normalize_angle,
    network::walk::{projection, segment_clearance2},
    road_layout::map_error,
};
pub(crate) use lanes::Intrusion;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaticKind {
    Guardrail,
    Median,
    Barrier,
    Wall,
    Pier,
    Building,
    Pole,
    Tree,
    Furniture,
    ParkedVehicle,
}

/// A solid between two end-face centres at the bottom of the object.
/// Its bottom and top follow the grade between the ends. Omit `end`
/// for a vertical cylinder whose diameter is `width`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaticObject {
    pub kind: StaticKind,
    pub start: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<[f64; 3]>,
    pub width: f64,
    pub height: f64,
}

/// Report contact with fixed scenery separately from two-actor accidents.
/// The driver can steer away without acknowledging or resetting an accident.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaticContact {
    pub kind: StaticKind,
    pub object_index: usize,
    pub position: Vec3,
    pub time_s: f64,
    pub speed_mps: f64,
}

// A small stand-off keeps the rendered panels on the correct side of
// the vehicle, also when a browser interpolates the final two frames.
const SKIN: f64 = 0.012;

#[derive(Clone, Copy, Debug)]
struct Bounds {
    low: [f64; 3],
    high: [f64; 3],
}

impl Bounds {
    fn segment(a: [f64; 3], b: [f64; 3], padding: f64, height: f64) -> Self {
        Self {
            low: [
                a[0].min(b[0]) - padding,
                a[1].min(b[1]) - padding,
                a[2].min(b[2]),
            ],
            high: [
                a[0].max(b[0]) + padding,
                a[1].max(b[1]) + padding,
                a[2].max(b[2]) + height,
            ],
        }
    }

    fn union(mut self, other: Self) -> Self {
        for i in 0..3 {
            self.low[i] = self.low[i].min(other.low[i]);
            self.high[i] = self.high[i].max(other.high[i]);
        }
        self
    }

    fn intersects(self, b: Self) -> bool {
        (0..3).all(|i| self.low[i] <= b.high[i] && b.low[i] <= self.high[i])
    }
}

#[derive(Debug)]
struct Solid {
    bounds: Bounds,
    index: usize,
    kind: StaticKind,
    center: Vec3,
    axis: Vec2,
    half: f64,
    side: f64,
    grade: f64,
    height: f64,
}

fn offset(a: Vec3, b: Vec3) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}

fn normal(d: Vec2) -> Vec2 {
    Vec2::new(-d.y, d.x)
}

fn xyz(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

impl Solid {
    fn compile(index: usize, s: StaticObject) -> Result<Self, CoreError> {
        let a = s.start;
        let b = s.end.unwrap_or(a);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if !a.into_iter().chain(b).all(|x| x.is_finite())
            || !(s.width > 0. && s.width.is_finite() && s.height > 0. && s.height.is_finite())
            || !length.is_finite()
            || (s.end.is_some() && length < 1e-6)
        {
            return Err(map_error(format!("Invalid static obstacle {index}")));
        }
        let side = 0.5 * s.width;
        let (axis, grade) = if length > 0. {
            (Vec2::new(dx / length, dy / length), (b[2] - a[2]) / length)
        } else {
            (Vec2::new(1., 0.), 0.)
        };
        let bounds = Bounds::segment(a, b, side, s.height);
        if !grade.is_finite()
            || !bounds
                .low
                .into_iter()
                .chain(bounds.high)
                .all(f64::is_finite)
        {
            return Err(map_error(format!(
                "Invalid extent of static obstacle {index}"
            )));
        }
        Ok(Self {
            index,
            bounds,
            kind: s.kind,
            center: Vec3::new(
                a[0].midpoint(b[0]),
                a[1].midpoint(b[1]),
                a[2].midpoint(b[2]),
            ),
            axis,
            half: 0.5 * length,
            side,
            grade,
            height: s.height,
        })
    }

    /// Signed SAT separation in the road plane. Limit the vertical test
    /// to the part of a sloping span that can actually touch this body.
    fn gap(&self, body: Body) -> f64 {
        if self.grade == 0. {
            let base = body.pose.position.z;
            if base >= self.center.z + self.height || base + body.height <= self.center.z {
                return f64::INFINITY;
            }
        } else if !self.overlaps_height(body) {
            return f64::INFINITY;
        }
        self.planar_gap(body)
    }

    fn overlaps_height(&self, body: Body) -> bool {
        let d = offset(body.pose.position, self.center);
        let u = d.dot(self.axis);
        let reach = body.extent(self.axis);
        let z0 = self.center.z + self.grade * (u - reach).clamp(-self.half, self.half);
        let z1 = self.center.z + self.grade * (u + reach).clamp(-self.half, self.half);
        let base = body.pose.position.z;
        base < z0.max(z1) + self.height && base + body.height > z0.min(z1)
    }

    fn planar_gap(&self, body: Body) -> f64 {
        let d = offset(body.pose.position, self.center);
        let u = d.dot(self.axis);
        let v = d.dot(normal(self.axis));
        let x = d.dot(body.axis).abs();
        let y = d.dot(normal(body.axis)).abs();
        let rect = |a: f64, b: f64| a.max(0.).hypot(b.max(0.)) + a.max(b).min(0.);
        if self.half == 0. {
            if body.circle {
                return d.length() - self.side - body.side;
            }
            return rect(x - body.half, y - body.side) - self.side;
        }
        if body.circle {
            return rect(u.abs() - self.half, v.abs() - self.side) - body.side;
        }
        let along = self.axis.dot(body.axis).abs();
        let lateral = normal(self.axis).dot(body.axis).abs();
        (u.abs() - self.half - (body.half * along + body.side * lateral))
            .max(v.abs() - self.side - body.extent(normal(self.axis)))
            .max(x - body.half - self.half * along - self.side * lateral)
            .max(y - body.side - self.half * lateral - self.side * along)
    }

    fn corners(&self, margin: f64) -> [Vec2; 4] {
        let u = if self.half == 0. {
            self.side
        } else {
            self.half
        } + margin;
        let v = self.side + margin;
        [(u, v), (-u, v), (-u, -v), (u, -v)].map(|(x, y)| {
            Vec2::new(
                self.center.x + self.axis.x * x - self.axis.y * y,
                self.center.y + self.axis.y * x + self.axis.x * y,
            )
        })
    }

    /// Sweep a walking disc along a prospective shortcut. Test the
    /// corner arcs too, so a diagonal approach can pass a round post.
    fn blocks_walk(&self, a: Vec3, b: Vec3, radius: f64, height: f64) -> bool {
        let (t, distance2) = projection(self.center.xy(), a.xy(), b.xy());
        let z = a.z + (b.z - a.z) * t;
        let u = (offset(a, self.center).dot(self.axis) + offset(b, a).dot(self.axis) * t)
            .clamp(-self.half, self.half);
        let base = self.center.z + u * self.grade;
        if z >= base + self.height || z + height <= base {
            return false;
        }
        if self.half == 0. {
            return distance2 < (radius + self.side).powi(2);
        }
        let v = offset(a, self.center);
        if v.dot(self.axis).abs() <= self.half && v.dot(normal(self.axis)).abs() <= self.side {
            return true;
        }
        let q = self.corners(0.);
        (0..4).any(|i| segment_clearance2(a.xy(), b.xy(), q[i], q[(i + 1) % 4]) < radius * radius)
    }

    fn nearest(&self, p: Vec3) -> Vec3 {
        let d = offset(p, self.center);
        let (x, y) = if self.half == 0. {
            let k = self.side / d.length().max(1e-10);
            (d.x * k, d.y * k)
        } else {
            (
                d.dot(self.axis).clamp(-self.half, self.half),
                d.dot(normal(self.axis)).clamp(-self.side, self.side),
            )
        };
        Vec3::new(
            self.center.x + x * self.axis.x - y * self.axis.y,
            self.center.y + x * self.axis.y + y * self.axis.x,
            self.center.z + self.grade * x + self.height.min(0.54),
        )
    }
}

#[derive(Clone, Copy)]
struct Body {
    pose: Pose3,
    axis: Vec2,
    half: f64,
    side: f64,
    height: f64,
    circle: bool,
}

impl Body {
    fn new(pose: Pose3, footprint: Footprint, height: f64) -> Self {
        let (half, side, circle) = match footprint {
            Footprint::Rectangle { length, width } => (length * 0.5, width * 0.5, false),
            Footprint::Circle { radius } => (0., radius, true),
        };
        Self {
            pose,
            axis: Vec2::new(1., 0.),
            half,
            side,
            height,
            circle,
        }
        .at(pose)
    }

    fn at(mut self, pose: Pose3) -> Self {
        self.pose = pose;
        if !self.circle {
            let (s, c) = pose.yaw.sin_cos();
            self.axis = Vec2::new(c, s);
        }
        self
    }

    fn extent(self, axis: Vec2) -> f64 {
        if self.circle {
            return self.side;
        }
        self.half * self.axis.dot(axis).abs() + self.side * normal(self.axis).dot(axis).abs()
    }
}

#[derive(Debug)]
struct Node {
    bounds: Bounds,
    range: std::ops::Range<usize>,
    children: Option<Box<[Node; 2]>>,
}

impl Node {
    fn new(solids: &mut [Solid], offset: usize) -> Self {
        let bounds = solids
            .iter()
            .map(|s| s.bounds)
            .reduce(Bounds::union)
            .unwrap();
        let range = offset..offset + solids.len();
        let children = if solids.len() > 8 {
            let axis = usize::from(bounds.high[1] - bounds.low[1] > bounds.high[0] - bounds.low[0]);
            let mid = solids.len() / 2;
            solids.select_nth_unstable_by(mid, |a, b| {
                let center = |s: &Solid| s.bounds.low[axis].midpoint(s.bounds.high[axis]);
                center(a).total_cmp(&center(b)).then(a.index.cmp(&b.index))
            });
            let (a, b) = solids.split_at_mut(mid);
            Some(Box::new([Self::new(a, offset), Self::new(b, offset + mid)]))
        } else {
            None
        };
        Self {
            bounds,
            range,
            children,
        }
    }

    fn visit<'a>(&self, solids: &'a [Solid], area: Bounds, visit: &mut impl FnMut(&'a Solid)) {
        if !self.bounds.intersects(area) {
            return;
        }
        if let Some(pair) = &self.children {
            for n in pair.iter() {
                n.visit(solids, area, visit)
            }
        } else {
            for s in &solids[self.range.clone()] {
                if s.bounds.intersects(area) {
                    visit(s)
                }
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct StaticIndex {
    solids: Vec<Solid>,
    root: Option<Node>,
}

impl StaticIndex {
    pub fn walk_blocked(&self, a: Vec3, b: Vec3, radius: f64, height: f64) -> bool {
        let Some(root) = &self.root else { return false };
        let area = Bounds::segment(xyz(a), xyz(b), radius, height);
        let mut blocked = false;
        root.visit(&self.solids, area, &mut |s| {
            blocked = blocked || s.blocks_walk(a, b, radius, height);
        });
        blocked
    }

    /// Only materialize nearby alternatives when a direct path was
    /// actually obstructed. Do not insert the city's trees into the graph.
    pub fn walking_corners(&self, path: &[Vec3], radius: f64, height: f64) -> Vec<Vec2> {
        let Some(root) = &self.root else {
            return Vec::new();
        };
        let mut corners = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let range = radius + 1.6;
            let area = Bounds::segment(xyz(a), xyz(b), range, height);
            root.visit(&self.solids, area, &mut |s| {
                if !seen.contains(&s.index) && s.blocks_walk(a, b, range, height) {
                    corners.extend(s.corners(radius + 0.07));
                    seen.insert(s.index);
                }
            });
        }
        corners
    }

    pub fn overlap(
        &self,
        pose: Pose3,
        footprint: Footprint,
        height: f64,
    ) -> Option<(StaticKind, usize, f64)> {
        let body = Body::new(pose, footprint, height);
        let p = xyz(pose.position);
        let area = Bounds::segment(p, p, footprint.bounding_radius(), height);
        let mut hit = None;
        self.root.as_ref()?.visit(&self.solids, area, &mut |s| {
            let depth = -s.gap(body);
            if depth > 0. && hit.is_none_or(|(_, _, d)| depth > d) {
                hit = Some((s.kind, s.index, depth));
            }
        });
        hit
    }

    pub fn build(network: &RoadNetwork) -> Result<Self, CoreError> {
        let rails = network.view.guardrails.iter().flat_map(|run| {
            let (kind, default) = match run.kind {
                GuardrailKind::Median => (StaticKind::Median, [0.12, 1.12]),
                GuardrailKind::Bike => (StaticKind::Guardrail, [0.12, 0.88]),
                GuardrailKind::Concrete => (StaticKind::Guardrail, [0.42, 0.88]),
            };
            run.points
                .windows(2)
                .enumerate()
                .filter(|(_, p)| offset(p[0], p[1]).length_squared() > 1e-12)
                .filter_map(move |(i, p)| {
                    // Enclose the two end sections of a taper. The centre
                    // line follows road elevation even on the approach ramp.
                    let [width, height] = run
                        .dimensions
                        .as_ref()
                        .and_then(|v| v.get(i..=i + 1))
                        .map_or(default, |d| [d[0][0].max(d[1][0]), d[0][1].max(d[1][1])]);
                    (width > 0. && height > 0.).then(|| StaticObject {
                        kind,
                        start: xyz(p[0]),
                        end: Some(xyz(p[1])),
                        width,
                        height,
                    })
                })
        });
        let poles = network
            .view
            .signals
            .iter()
            .filter_map(|s| s.mast)
            .filter(|m| m.suspension == 0.)
            .flat_map(|m| std::iter::once(m.position).chain(m.repeater))
            .map(|p| StaticObject {
                kind: StaticKind::Pole,
                start: xyz(p),
                end: None,
                width: 0.24,
                height: 7.32,
            });
        let post = |p, width, height| StaticObject {
            kind: StaticKind::Pole,
            start: xyz(p),
            end: None,
            width,
            height,
        };
        let small = network.view.street_posts.iter().flat_map(|sites| {
            let signs = sites.roadside.iter().filter_map(|(&index, &p)| {
                let s = network.view.signals.get(index)?;
                let (diameter, height) = if s.dynamic {
                    (0.134, 3.35)
                } else {
                    (0.091, 2.36)
                };
                Some(post(
                    p,
                    diameter,
                    if s.z_offset > 0. { s.z_offset } else { height },
                ))
            });
            let cycles = sites.cycle.values().map(|&p| post(p, 0.116, 3.48));
            let walks = sites
                .crossings
                .values()
                .flatten()
                .flatten()
                .map(|&p| post(p, 0.098, 2.45));
            signs.chain(cycles).chain(walks)
        });
        Self::from_objects(
            network
                .static_objects
                .iter()
                .copied()
                .chain(rails)
                .chain(poles)
                .chain(
                    network
                        .view
                        .signals
                        .iter()
                        .filter_map(|s| s.mast?.island_posts)
                        .flatten()
                        .map(|p| post(p, 0.16, 3.85)),
                )
                .chain(small),
        )
    }

    fn from_objects(objects: impl Iterator<Item = StaticObject>) -> Result<Self, CoreError> {
        let mut solids = objects
            .enumerate()
            .map(|(i, s)| Solid::compile(i, s))
            .collect::<Result<Vec<_>, _>>()?;
        let root = (!solids.is_empty()).then(|| Node::new(&mut solids, 0));
        Ok(Self { solids, root })
    }

    /// Clip a proposed motion before resolving contacts between actors.
    /// The sweep uses the same poses, including steering, as dynamic CCD.
    /// A final stationary sample preserves the rest of the host tick.
    pub fn clip(
        &self,
        samples: &mut Vec<PoseSample>,
        footprint: Footprint,
        height: f64,
        previous: Option<StaticContact>,
        now: f64,
    ) -> Option<StaticContact> {
        let root = self.root.as_ref()?;
        let first = *samples.first()?;
        let dt = samples.last()?.t;
        let body = Body::new(first.pose, footprint, height);
        let reach = body.half.hypot(body.side);
        let area = samples
            .iter()
            .map(|sample| {
                let p = xyz(sample.pose.position);
                Bounds::segment(p, p, reach + SKIN, height)
            })
            .reduce(Bounds::union)?;
        let mut candidates = Vec::new();
        root.visit(&self.solids, area, &mut |s| candidates.push(s));
        if candidates.is_empty() {
            return None;
        }
        let mut last = first;
        let mut moved = false;
        for i in 1..samples.len() {
            let target = samples[i];
            let distance = offset(target.pose.position, last.pose.position).length();
            let angle = normalize_angle(target.pose.yaw - last.pose.yaw).abs();
            let travel = distance + if body.circle { 0. } else { reach * angle };
            if travel == 0. && target.pose.position.z == last.pose.position.z {
                last = target;
                continue;
            }
            moved = true;
            let elapsed = target.t - last.t;
            // No point on the body moves more than twice the skin between
            // tests. Even a corner brushing a thin rail can't pass through.
            let parts = (travel / (2. * SKIN)).ceil().max(1.) as usize;
            let interval = [last, target];
            // The projection on any fixed separating axis can close by
            // at most travel. Avoid substeps along a long parallel fence.
            // Ignore Z for this rejection because a sloping rail may rise.
            if parts > 1 {
                let from = body.at(last.pose);
                if candidates
                    .iter()
                    .all(|s| s.planar_gap(from) >= travel + SKIN)
                {
                    last = target;
                    continue;
                }
            }
            for j in 1..=parts {
                let t = interval[0].t + elapsed * (j as f64 / parts as f64);
                let next = if j == parts {
                    target
                } else {
                    PoseSample {
                        t,
                        pose: interpolate_pose(&interval, t),
                    }
                };
                let current_body = body.at(next.pose);
                let mut hit: Option<(&Solid, PoseSample)> = None;
                for &s in &candidates {
                    let gap = s.gap(current_body);
                    if gap >= SKIN {
                        continue;
                    }
                    let before = s.gap(body.at(last.pose));
                    // Imported spawns and manual takeovers may already
                    // touch a solid. Always permit motion out of it.
                    if before <= SKIN && gap >= before {
                        continue;
                    }
                    let mut free = last;
                    let mut blocked = next.t;
                    if before > SKIN {
                        for _ in 0..16 {
                            let t = free.t.midpoint(blocked);
                            let pose = interpolate_pose(&interval, t);
                            if s.gap(body.at(pose)) >= SKIN {
                                free = PoseSample { t, pose };
                            } else {
                                blocked = t;
                            }
                        }
                    }
                    if hit.is_none_or(|(other, p)| {
                        free.t < p.t || (free.t == p.t && s.index < other.index)
                    }) {
                        hit = Some((s, free));
                    }
                }
                if let Some((s, free)) = hit {
                    samples.truncate(i);
                    if free.t > interval[0].t {
                        samples.push(free);
                    }
                    samples.push(PoseSample {
                        t: dt,
                        pose: free.pose,
                    });
                    return previous
                        .filter(|old| old.object_index == s.index)
                        .or_else(|| {
                            Some(StaticContact {
                                kind: s.kind,
                                object_index: s.index,
                                position: s.nearest(free.pose.position),
                                time_s: now + free.t,
                                speed_mps: distance / elapsed,
                            })
                        });
                }
                last = next;
            }
        }
        if moved { None } else { previous }
    }
}
