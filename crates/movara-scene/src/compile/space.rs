//! Planar checks on the compiled lane ribbons, independent of the scenery asset.
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::single::SingleFloatOverlay,
    i_shape::float::area::Area,
    mesh::float::{
        outline::offset::OutlineOffset,
        style::{LineJoin, OutlineStyle},
    },
};
use movara_core::{
    NetworkView, Vec3,
    network::{CornerPlanting, PavementMark, RoadSurface},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, serde::Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct JunctionSpace {
    pub sidewalk_overlap_m2: f64,
    pub island_clearance_m: Option<f64>,
    pub planting_count: usize,
}

type Ring = Vec<[f64; 2]>;

fn ribbon(a: &[Vec3], b: &[Vec3]) -> Ring {
    let mut points: Ring = a.iter().chain(b.iter().rev()).map(|p| [p.x, p.y]).collect();
    if points.area() < 0. {
        points.reverse();
    }
    points
}

fn clearance(ring: &Ring, c: Vec3) -> f64 {
    let mut inside = false;
    let mut distance = f64::INFINITY;
    for (&[x, y], &[u, v]) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let (dx, dy) = (u - x, v - y);
        if (y > c.y) != (v > c.y) && c.x < x + dx * (c.y - y) / dy {
            inside = !inside;
        }
        let t = (((c.x - x) * dx + (c.y - y) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0., 1.);
        distance = distance.min((x + t * dx - c.x).hypot(y + t * dy - c.y));
    }
    if inside { 0. } else { distance }
}

// Collect protected footprints once, including surfaces from neighbouring junctions.
fn exclusions(view: &NetworkView) -> Vec<Ring> {
    let mut blocked: Vec<_> = view
        .road_surfaces
        .iter()
        .map(|s| ribbon(&s.inner_boundary, &s.outer_boundary))
        .collect();
    let square = |Vec3 { x, y, .. }: Vec3, r: f64| {
        vec![
            [x - r, y - r],
            [x + r, y - r],
            [x + r, y + r],
            [x - r, y + r],
        ]
    };
    for cross in &view.crosswalks {
        blocked.push(square(cross.center, cross.width.hypot(cross.length) * 0.5));
        for contour in &cross.contours {
            blocked.push(ribbon(contour, &[]));
        }
    }
    if let Some(posts) = &view.street_posts {
        for p in posts
            .roadside
            .values()
            .chain(posts.cycle.values())
            .chain(posts.crossings.values().flatten().flatten())
        {
            blocked.push(square(*p, 0.35));
        }
    }
    for rail in &view.guardrails {
        for pair in rail.points.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            let angle = (b.y - a.y).atan2(b.x - a.x);
            let (x, y) = (angle.sin() * 0.15, -angle.cos() * 0.15);
            blocked.push(vec![
                [a.x + x, a.y + y],
                [b.x + x, b.y + y],
                [b.x - x, b.y - y],
                [a.x - x, a.y - y],
            ]);
        }
    }
    blocked
}

// Paint the tapered spaces left by rounding the kerb. Clip both the
// outline and chevrons to the actual gap between the traffic ribbons.
fn fork_mark(
    id: u64,
    edge: &RoadSurface,
    free: &[Vec<Ring>],
    kerb: &Ring,
    z: f64,
) -> Option<PavementMark> {
    let point = |[x, y]: [f64; 2]| Vec3 { x, y, z };
    let pad = free
        .outline(&OutlineStyle::new(-0.075))
        .into_iter()
        .find(|p| p.len() == 1 && clearance(&p[0], point(kerb[0])) < 0.01)?;
    let surround = |r| std::slice::from_ref(kerb).outline(&OutlineStyle::new(r));
    let tips = pad.overlay(&surround(0.23), OverlayRule::Difference, FillRule::NonZero);
    let mut contours: Vec<Vec<Vec3>> = Vec::new();
    let mut used = None;
    for end in [edge.inner_boundary.first()?, edge.inner_boundary.last()?] {
        let distance = |p: &[f64; 2]| (p[0] - end.x).hypot(p[1] - end.y);
        let Some(tip) = tips
            .iter()
            .filter(|p| p.len() == 1 && p.area() > 0.45)
            .min_by(|a, b| clearance(&a[0], *end).total_cmp(&clearance(&b[0], *end)))
        else {
            continue;
        };
        if used == Some(tip) {
            continue;
        }
        used = Some(tip);
        let ring = &tip[0];
        let &[x, y] = ring
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        // The opening between the two traffic ribbons can extend far
        // upstream. Measure the painted triangle from the rounded kerb
        // instead, using the chord across its nose as the base.
        let arc: Vec<_> = ring
            .iter()
            .copied()
            .filter(|&p| clearance(kerb, point(p)) < 0.24)
            .collect();
        let span = |([a, b], [c, d]): ([f64; 2], [f64; 2])| (c - a).hypot(d - b);
        let Some((a, b)) = arc
            .iter()
            .enumerate()
            .flat_map(|(i, &a)| arc[..i].iter().map(move |&b| (a, b)))
            .max_by(|&a, &b| span(a).total_cmp(&span(b)))
        else {
            continue;
        };
        let u = (a[0] + b[0]) * 0.5;
        let v = (a[1] + b[1]) * 0.5;
        let length = (v - y).hypot(u - x).min(3.6);
        let (sin, cos) = (v - y).atan2(u - x).sin_cos();
        let world = |[s, t]: [f64; 2]| {
            [
                u + (s - length) * cos - t * sin,
                v + (s - length) * sin + t * cos,
            ]
        };
        let half = span((a, b)) * 0.5;
        let triangle = vec![
            world([0., 0.]),
            world([length, -half]),
            world([length, half]),
        ];
        let inset = triangle.outline(&OutlineStyle::new(-0.15));
        let paint = tip.overlay(&triangle, OverlayRule::Intersect, FillRule::NonZero);
        let mut strokes = paint.overlay(&inset, OverlayRule::Difference, FillRule::NonZero);
        strokes.extend(paint.overlay(&surround(0.38), OverlayRule::Intersect, FillRule::NonZero));
        for a in [length - 2.65, length - 1.55] {
            let chevron = [
                [a, 0.],
                [a + 2., -3.],
                [a + 2.36, -3.],
                [a + 0.36, 0.],
                [a + 2.36, 3.],
                [a + 2., 3.],
            ]
            .map(world);
            strokes.extend(paint.overlay(
                &chevron.to_vec(),
                OverlayRule::Intersect,
                FillRule::NonZero,
            ));
        }
        for shape in strokes {
            if let [r] = shape.as_slice()
                && r.area() > 0.001
            {
                contours.push(r.iter().copied().map(point).collect());
            }
        }
    }
    if contours.is_empty() {
        return None;
    }
    let mut bounds = contours.iter().flatten();
    let mut min = *bounds.next()?;
    let mut max = min;
    for p in bounds {
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    let center = point([(min.x + max.x) / 2., (min.y + max.y) / 2.]);
    Some(PavementMark {
        kind: movara_core::road_layout::PavementKind::Gore,
        id: format!("fork-{id}-{}", edge.key.road_id),
        name: "Gore".into(),
        center,
        heading: 0.,
        length: max.x - min.x,
        width: max.y - min.y,
        grade: 0.,
        lane_index: None,
        road_s: 0.,
        contours,
    })
}

// Round the corner facing the centre of the square separately from the
// two painted noses. Intersect with the original footprint to retain clearance.
fn round_corner(ring: &Ring, center: Vec3) -> Ring {
    let dist = |p: &[f64; 2]| (p[0] - center.x).hypot(p[1] - center.y);
    let Some((i, &p)) = ring
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| dist(a).total_cmp(&dist(b)))
    else {
        return ring.clone();
    };
    let mut path = ring.clone();
    path.rotate_left(i);
    let outside = |q: &[f64; 2]| (q[0] - p[0]).hypot(q[1] - p[1]) >= 5.;
    let (Some(first), Some(last)) = (
        path.iter().position(outside),
        path.iter().rposition(outside),
    ) else {
        return path;
    };
    if last <= first + 2 {
        return path;
    }
    let (a, b) = (path[last], path[first]);
    let mut clipped = path[first..=last].to_vec();
    for step in 1..16 {
        let t = step as f64 / 16.;
        clipped.push(
            [0, 1].map(|k| (1. - t) * (1. - t) * a[k] + 2. * t * (1. - t) * p[k] + t * t * b[k]),
        );
    }
    ring.overlay(&clipped, OverlayRule::Intersect, FillRule::NonZero)
        .into_iter()
        .filter(|s| s.len() == 1)
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .map_or(path, |mut s| s.remove(0))
}

fn planters(
    marks: &mut Vec<PavementMark>,
    blocked: &mut Vec<Ring>,
    id: u64,
    center: Vec3,
    island: Option<f64>,
    surfaces: &[&RoadSurface],
) -> (Vec<CornerPlanting>, Vec<CornerPlanting>) {
    let offset = |r| OutlineStyle::new(r).line_join(LineJoin::Round(0.18));
    let lift = |ring: &Ring| {
        ring.iter()
            .map(|&[x, y]| Vec3 { x, y, z: center.z })
            .collect()
    };
    let mut result = vec![];
    let mut separators = vec![];
    for walk in surfaces.iter().filter(|s| s.kind == "sidewalk") {
        let curb = &walk.inner_boundary;
        // Both ends must match the same turning movement, even on skew approaches.
        let gap = |a: &Vec3, b: &Vec3| (a.x - b.x).hypot(a.y - b.y);
        let Some((d, edge)) = surfaces
            .iter()
            .filter(|s| s.kind == "driving")
            .filter_map(|s| {
                let e = &s.outer_boundary;
                Some((
                    gap(curb.first()?, e.first()?).max(gap(curb.last()?, e.last()?)),
                    s,
                ))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            continue;
        };
        if d > 6. {
            continue;
        }
        // At a signalised square split off the right turn on the inside.
        // Exclusions below also cut out the through cycle track.
        let strip = if island.is_some() {
            ribbon(&edge.inner_boundary, &[center])
        } else {
            ribbon(curb, &edge.outer_boundary)
        };
        // Limit polygon clipping to the corner, preserving precision on large maps.
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for point in &strip {
            for k in 0..2 {
                min[k] = min[k].min(point[k]);
                max[k] = max[k].max(point[k]);
            }
        }
        let local: Vec<_> = blocked
            .iter()
            .filter(|r| {
                (0..2).all(|k| r.iter().any(|p| p[k] >= min[k]) && r.iter().any(|p| p[k] <= max[k]))
            })
            .cloned()
            .collect();
        // A dedicated bicycle bypass leaves a narrow raised separator
        // between the two right turns. Exclude both tapered merge ends.
        if island.is_some()
            && let Some(cycle) = surfaces.iter().find(|s| {
                s.kind == "biking"
                    && s.outer_boundary
                        .first()
                        .zip(curb.first())
                        .is_some_and(|(a, b)| gap(a, b) < 0.3)
                    && s.outer_boundary
                        .last()
                        .zip(curb.last())
                        .is_some_and(|(a, b)| gap(a, b) < 0.3)
            })
        {
            let band = ribbon(&edge.outer_boundary, &cycle.inner_boundary);
            let opening = band.overlay(blocked, OverlayRule::Difference, FillRule::NonZero);
            let split = opening.outline(&offset(-0.84)).outline(&offset(0.60));
            if let Some(divider) = split
                .iter()
                .filter(|p| p.len() == 1 && p.area() > 3.)
                .max_by(|a, b| a.area().total_cmp(&b.area()))
            {
                let inset = divider.outline(&offset(-0.18));
                let Some(inner) = inset
                    .iter()
                    .filter(|p| p.len() == 1)
                    .max_by(|a, b| a.area().total_cmp(&b.area()))
                else {
                    continue;
                };
                marks.extend(fork_mark(id, cycle, &opening, &divider[0], center.z));
                separators.push(CornerPlanting {
                    junction_id: id,
                    perimeter: lift(&divider[0]),
                    planting: lift(&inner[0]),
                });
                blocked.push(divider[0].clone());
            }
        }
        let free = strip.overlay(&local, OverlayRule::Difference, FillRule::NonZero);
        // Round off narrow noses while retaining 30 cm of clearance at both edges.
        let mut cores = free.outline(&offset(-0.94));
        if let Some(radius) = island {
            // Ignore pockets near the statue and between parallel through lanes.
            cores.retain(|core| {
                core.len() == 1
                    && clearance(&core[0], center) > radius + 1.
                    && edge
                        .inner_boundary
                        .iter()
                        .any(|p| clearance(&core[0], *p) < 1.5)
            });
            // A through cycle track may split the gap twice. Prefer the
            // pocket beside the bend over a sliver along the approach.
            let apex = edge.inner_boundary[edge.inner_boundary.len() / 2];
            cores.sort_by(|a, b| clearance(&a[0], apex).total_cmp(&clearance(&b[0], apex)));
            cores.truncate(1);
        }
        for core in cores {
            if core.area() < 2. {
                continue;
            }
            for shape in core.outline(&offset(0.64)) {
                let [outer] = shape.as_slice() else { continue };
                let rounded;
                let outer = if island.is_some() {
                    rounded = round_corner(outer, center);
                    &rounded
                } else {
                    outer
                };
                let inset = std::slice::from_ref(outer).outline(&offset(-0.18));
                let [inner] = inset.as_slice() else { continue };
                if inner.len() != 1 {
                    continue;
                }
                if island.is_some() {
                    marks.extend(fork_mark(id, edge, &free, outer, center.z));
                }
                result.push(CornerPlanting {
                    junction_id: id,
                    perimeter: lift(outer),
                    planting: lift(&inner[0]),
                });
                blocked.push(outer.clone());
            }
        }
    }
    (result, separators)
}

pub(crate) fn build(
    view: &mut NetworkView,
    enabled: &BTreeSet<u64>,
) -> BTreeMap<u64, JunctionSpace> {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for s in &view.road_surfaces {
        if let Some(id) = s.junction_id {
            groups.entry(id).or_default().push(s);
        }
    }
    let mut blocked = if enabled.is_empty() {
        vec![]
    } else {
        exclusions(view)
    };
    let mut report = BTreeMap::new();
    for (id, surfaces) in groups {
        let Some(&center) = view.junction_centers.get(&id) else {
            continue;
        };
        // Never flatten a flyover or a graded connector into a planar obstacle.
        if surfaces
            .iter()
            .flat_map(|s| s.inner_boundary.iter().chain(&s.outer_boundary))
            .any(|p| (p.z - center.z).abs() > 0.05)
        {
            continue;
        }
        let mut walks = vec![];
        let mut traffic = vec![];
        for s in &surfaces {
            let target = match s.kind.as_str() {
                "driving" | "biking" => &mut traffic,
                "sidewalk" => &mut walks,
                _ => continue,
            };
            target.push(ribbon(&s.inner_boundary, &s.outer_boundary));
        }
        if traffic.is_empty() {
            continue;
        }
        let sidewalk_overlap_m2 = traffic
            .overlay(&walks, OverlayRule::Intersect, FillRule::NonZero)
            .area();
        let island_clearance_m = view.junction_islands.get(&id).map(|radius| {
            traffic
                .iter()
                .map(|p| clearance(p, center))
                .fold(f64::INFINITY, f64::min)
                - radius
        });
        let start = view.corner_plantings.len();
        if enabled.contains(&id) {
            let (generated, separators) = planters(
                &mut view.pavement_marks,
                &mut blocked,
                id,
                center,
                view.junction_islands.get(&id).copied(),
                &surfaces,
            );
            // At a large square, put low repeaters inside the upstream noses,
            // leaving the through lanes and bypasses clear of pole bases.
            if generated.iter().filter(|b| !b.planting.is_empty()).count() == 4
                && island_clearance_m.is_some()
            {
                let pads: Vec<_> = generated
                    .iter()
                    .filter(|b| !b.planting.is_empty())
                    .map(|bed| vec![ribbon(&bed.perimeter, &[])].outline(&OutlineStyle::new(-0.65)))
                    .collect();
                for s in view
                    .signals
                    .iter_mut()
                    .filter(|s| s.junction_id == Some(id))
                {
                    let Some(mast) = &mut s.mast else { continue };
                    if mast.repeater.is_none() || mast.suspension > 0. {
                        continue;
                    }
                    let (y, x) = s.heading.sin_cos();
                    let along = |p: &[f64; 2]| (p[0] - center.x) * x + (p[1] - center.y) * y;
                    let tips: Vec<_> = pads
                        .iter()
                        .filter_map(|pad| {
                            let p = pad
                                .iter()
                                .filter_map(|shape| shape.first())
                                .flatten()
                                .min_by(|a, b| along(a).total_cmp(&along(b)))?;
                            (along(p) < -1.).then_some(Vec3 {
                                x: p[0],
                                y: p[1],
                                z: center.z + 0.18,
                            })
                        })
                        .collect();
                    if let Ok(posts) = tips.try_into() {
                        mast.island_posts = Some(posts);
                        mast.repeater = None;
                    }
                }
            }
            view.corner_plantings.extend(generated);
            view.corner_plantings.extend(separators);
        }
        report.insert(
            id,
            JunctionSpace {
                sidewalk_overlap_m2,
                island_clearance_m,
                planting_count: view.corner_plantings[start..]
                    .iter()
                    .filter(|b| !b.planting.is_empty())
                    .count(),
            },
        );
    }
    report
}
