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

// Work in metres along and across the incoming road. A through cycle track
// can separate the painted fork from the raised island. Keep it unpainted.
fn fork_mark(
    id: u64,
    edge: &RoadSurface,
    free: &[Vec<Ring>],
    kerb: &Ring,
    z: f64,
) -> Option<PavementMark> {
    let a = edge.inner_boundary.first()?;
    let b = edge.inner_boundary.get(1)?;
    let heading = (b.y - a.y).atan2(b.x - a.x);
    let (sin, cos) = heading.sin_cos();
    let local = |&[x, y]: &[f64; 2]| {
        [
            (x - a.x) * cos + (y - a.y) * sin,
            (y - a.y) * cos - (x - a.x) * sin,
        ]
    };
    let world = |[u, v]: [f64; 2]| Vec3 {
        x: a.x + cos * u - sin * v,
        y: a.y + sin * u + cos * v,
        z,
    };
    // Select the taper beginning at the actual right-turn split, never
    // a pocket near the monument or on the far side of a cycle crossing.
    let inset = free.outline(&OutlineStyle::new(-0.08));
    let pad = inset
        .iter()
        .find(|p| p.len() == 1 && p.area() > 3. && clearance(&p[0], *a) < 4.)?;
    let rim: Ring = pad[0].iter().map(local).collect();
    let bounds = |s: f64| {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (&[x, y], &[u, v]) in rim.iter().zip(rim.iter().cycle().skip(1)) {
            if (x > s) != (u > s) {
                let t = y + (s - x) * (v - y) / (u - x);
                lo = lo.min(t);
                hi = hi.max(t);
            }
        }
        (lo, hi)
    };
    // Stop at the upstream nose, not at the far end of the unoccupied
    // polygon. The latter can continue well into the intersection.
    let nose = kerb.iter().map(local).map(|p| p[0]).reduce(f64::min)?;
    let mut sides = [Ring::new(), Ring::new()];
    let mut stripes = vec![];
    let mut s = 0.;
    let mut next = 0.;
    while s < nose - 0.25 {
        let (l, r) = bounds(s);
        if r - l >= 0.32 {
            if sides[0].is_empty() {
                next = s + 1.;
            }
            sides[0].push([s, l]);
            sides[1].push([s, r]);
            if s >= next && r - l > 0.68 && s + 0.36 < nose - 0.25 {
                let t = (l + r) * 0.5;
                let tip = s - (0.36 * (r - l)).min(1.);
                stripes.push(vec![
                    [s, l],
                    [s + 0.36, l],
                    [tip + 0.36, t],
                    [s + 0.36, r],
                    [s, r],
                    [tip, t],
                ]);
                next = s + 2.;
            }
        } else if !sides[0].is_empty() {
            break;
        }
        s += 0.5;
    }
    if stripes.is_empty() {
        return None;
    }
    // Close the wide end and trace each curved edge as one continuous strip.
    let [end, lo] = *sides[0].last()?;
    let hi = sides[1].last()?[1];
    stripes.push(vec![
        [end - 0.15, lo],
        [end, lo],
        [end, hi],
        [end - 0.15, hi],
    ]);
    for (side, width) in sides.iter().zip([0.15, -0.15]) {
        let mut border = side.clone();
        border.extend(side.iter().rev().map(|[x, y]| [*x, y + width]));
        stripes.push(border);
    }
    // Clip each stroke separately so the renderer receives simple filled rings.
    let contours: Vec<Vec<Vec3>> = stripes
        .into_iter()
        .flat_map(|stroke| stroke.overlay(&rim, OverlayRule::Intersect, FillRule::NonZero))
        .filter(|part| part.len() == 1 && part.area() > 0.001)
        .map(|mut part| part.remove(0).into_iter().map(world).collect())
        .collect();
    let [start, _] = *sides[0].first()?;
    let middle = (start + end) * 0.5;
    let (left, right) = bounds(middle);
    if contours.is_empty() || right <= left {
        return None;
    }
    let center = world([middle, (left + right) * 0.5]);
    Some(PavementMark {
        kind: movara_core::road_layout::PavementKind::Gore,
        id: format!("fork-{id}-{}", edge.key.road_id),
        name: "Gore".into(),
        center,
        heading,
        length: end - start,
        width: right - left,
        grade: 0.,
        lane_index: None,
        road_s: 0.,
        contours,
    })
}

fn planters(
    marks: &mut Vec<PavementMark>,
    blocked: &mut Vec<Ring>,
    id: u64,
    center: Vec3,
    island: Option<f64>,
    surfaces: &[&RoadSurface],
) -> Vec<CornerPlanting> {
    let offset = |r| OutlineStyle::new(r).line_join(LineJoin::Round(0.18));
    let lift = |ring: &Ring| {
        ring.iter()
            .map(|&[x, y]| Vec3 { x, y, z: center.z })
            .collect()
    };
    let mut result = vec![];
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
                let inset = shape.outline(&offset(-0.18));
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
    result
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
            let generated = planters(
                &mut view.pavement_marks,
                &mut blocked,
                id,
                center,
                view.junction_islands.get(&id).copied(),
                &surfaces,
            );
            // At a large square, put low repeaters inside the upstream noses,
            // leaving the through lanes and bypasses clear of pole bases.
            if generated.len() == 4 && island_clearance_m.is_some() {
                let pads: Vec<_> = generated
                    .iter()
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
        }
        report.insert(
            id,
            JunctionSpace {
                sidewalk_overlap_m2,
                island_clearance_m,
                planting_count: view.corner_plantings.len() - start,
            },
        );
    }
    report
}
