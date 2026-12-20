//! Physical corner returns between adjacent road mouths. Turn permissions
//! describe lane connectivity and do not define the edge of the pavement.
use super::{RoadMarking, RoadNetwork, RoadSurface};
use crate::math::{Vec2, Vec3, normalize_angle};
use crate::road_layout::{LinkElementType, RoadLayout};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    f64::consts::{PI, TAU},
};

/// Matched samples from one cut to the next, counterclockwise about the junction.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionCorner {
    pub edge: Vec<Vec3>,
    pub shoulder: Vec<Vec3>,
    /// Continue matching white edge lines only where no connector already supplies paint.
    pub edge_line: Option<f64>,
}

#[derive(Clone, Copy)]
struct End {
    heading: f64,
    edge: Vec3,
    outside: Vec3,
    paint: Option<f64>,
}

fn delta(a: Vec3, b: Vec3) -> Vec2 {
    Vec2::new(a.x - b.x, a.y - b.y)
}
fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}
fn shift(p: Vec3, u: Vec2, d: f64) -> Vec3 {
    Vec3::new(p.x + u.x * d, p.y + u.y * d, p.z)
}
fn unit(h: f64) -> Vec2 {
    Vec2::new(h.cos(), h.sin())
}

struct Mouth {
    left: End,
    right: End,
}

fn mouth(
    heading: f64,
    start: bool,
    strips: &[&RoadSurface],
    paint: &[&RoadMarking],
) -> Option<Mouth> {
    let normal = unit(heading + PI / 2.);
    let mut ends = vec![];
    for strip in strips {
        if strip.kind == "sidewalk" {
            continue;
        }
        if !matches!(
            strip.kind.as_str(),
            "driving" | "bidirectional" | "shoulder"
        ) {
            return None;
        }
        for line in [&strip.inner_boundary, &strip.outer_boundary] {
            let p = if start { line.first()? } else { line.last()? };
            ends.push((*p, strip.kind != "shoulder"));
        }
    }
    let side = |sign: f64| {
        let score = |p: Vec3| sign * normal.dot(p.xy());
        let farthest = |driving: bool| {
            ends.iter()
                .filter(|(_, drive)| !driving || *drive)
                .map(|&(p, _)| p)
                .max_by(|a, b| score(*a).total_cmp(&score(*b)))
        };
        let edge = farthest(true)?;
        let outside = farthest(false)?;
        let paint = paint.iter().find_map(|m| {
            let end = if start {
                m.polyline.first()?
            } else {
                m.polyline.last()?
            };
            (m.spec.kind == "solid" && m.spec.color == "white" && delta(edge, *end).length() < 0.01)
                .then_some(m.spec.width)
        });
        Some(End {
            edge,
            outside,
            heading,
            paint,
        })
    };
    Some(Mouth {
        left: side(1.)?,
        right: side(-1.)?,
    })
}

fn corner(a: End, b: End, paint: &[&RoadMarking]) -> Option<JunctionCorner> {
    let angle = (b.heading - a.heading).rem_euclid(TAU);
    let (u, v) = (unit(a.heading), unit(b.heading));
    let diff = delta(a.edge, b.edge);
    if (a.edge.z - b.edge.z).abs() > 0.25 || !(PI / 4. - 1e-6..=PI + 1e-6).contains(&angle) {
        return None;
    }
    let mut edge = vec![a.edge];
    let mut shoulder = vec![a.outside];
    if angle < PI - 1e-6 {
        // Intersect the two edge tangents. Use the shorter available run
        // and keep the extra straight distance on the longer side.
        let da = cross(diff, v) / angle.sin();
        let db = cross(diff, u) / angle.sin();
        let run = da.min(db);
        let r = run * (angle / 2.).tan();
        let wa = delta(a.edge, a.outside).length();
        let wb = delta(b.edge, b.outside).length();
        if r <= wa.max(wb) + 0.1 || r > 100. {
            return None;
        }
        let p = shift(a.edge, u, run - da);
        let center = shift(p, unit(a.heading + PI / 2.), r);
        let sweep = PI - angle;
        let steps = (sweep * (r / 0.02).sqrt()).ceil().max(16.) as usize;
        for i in 0..=steps {
            if (i == 0 && da - run < 1e-6) || (i == steps && db - run < 1e-6) {
                continue;
            }
            let t = i as f64 / steps as f64;
            let smooth = t * t * (3. - 2. * t);
            let normal = unit(a.heading + PI / 2. - sweep * t);
            let mut q = shift(center, normal, -r);
            q.z += (b.edge.z - a.edge.z) * smooth;
            edge.push(q);
            shoulder.push(shift(q, normal, wa + (wb - wa) * smooth));
        }
    } else if cross(diff, u).abs() > 0.02 {
        return None;
    }
    edge.push(b.edge);
    shoulder.push(b.outside);
    let already_painted = paint.iter().any(|m| {
        let near = |p: Vec3| delta(p, a.edge).length() < 0.01 || delta(p, b.edge).length() < 0.01;
        m.polyline.first().is_some_and(|p| near(*p)) || m.polyline.last().is_some_and(|p| near(*p))
    });
    let edge_line = a
        .paint
        .zip(b.paint)
        .filter(|_| !already_painted)
        .map(|(x, y)| x.min(y));
    Some(JunctionCorner {
        edge,
        shoulder,
        edge_line,
    })
}

fn perimeter(mut mouths: Vec<Mouth>, paint: &[&RoadMarking]) -> Option<Vec<JunctionCorner>> {
    // Opposing carriageways share a cut. Only their two outside edges
    // bound the junction. The median ends at the cut.
    mouths.sort_by(|a, b| a.left.heading.total_cmp(&b.left.heading));
    let mut arms: Vec<Mouth> = vec![];
    for m in mouths {
        if let Some(arm) = arms
            .iter_mut()
            .find(|a| normalize_angle(a.left.heading - m.left.heading).abs() < 1e-5)
        {
            let along = unit(arm.left.heading);
            if delta(arm.left.edge, m.left.edge).dot(along).abs() > 0.05 {
                return None;
            }
            if cross(along, delta(m.left.edge, arm.left.edge)) > 0. {
                arm.left = m.left;
            }
            if cross(along, delta(m.right.edge, arm.right.edge)) < 0. {
                arm.right = m.right;
            }
        } else {
            arms.push(m);
        }
    }
    if !(3..=4).contains(&arms.len()) {
        return None;
    }
    arms.iter()
        .zip(arms.iter().cycle().skip(1))
        .map(|(a, b)| corner(a.left, b.right, paint))
        .collect()
}

impl RoadNetwork {
    pub(crate) fn compile_corners(
        &mut self,
        layout: &RoadLayout,
    ) -> Result<(), crate::error::CoreError> {
        let mut surfaces = BTreeMap::new();
        let mut shoulders = std::collections::BTreeSet::new();
        let mut walks = std::collections::BTreeSet::new();
        for s in &self.view.road_surfaces {
            surfaces
                .entry((s.key.road_id.as_str(), s.key.section_index))
                .or_insert_with(Vec::new)
                .push(s);
        }
        let mut marks = BTreeMap::new();
        for m in &self.view.road_markings {
            marks
                .entry(m.key.road_id.as_str())
                .or_insert_with(Vec::new)
                .push(m);
        }
        let mut mouths = BTreeMap::new();
        let mut existing = BTreeMap::new();
        for road in &layout.roads {
            let paint = marks.get(road.id.as_str()).map_or(&[][..], Vec::as_slice);
            if let Some(id) = &road.junction_id {
                existing
                    .entry(id.as_str())
                    .or_insert_with(Vec::new)
                    .extend_from_slice(paint);
                continue;
            }
            for (start, link) in [(true, &road.predecessor), (false, &road.successor)] {
                let Some(link) = link
                    .as_ref()
                    .filter(|l| l.element_type == LinkElementType::Junction)
                else {
                    continue;
                };
                let i = if start {
                    0
                } else {
                    road.lane_sections.len() - 1
                };
                if let Some(s) = surfaces.get(&(road.id.as_str(), i)) {
                    if s.iter().any(|strip| strip.kind == "sidewalk") {
                        walks.insert(link.element_id.as_str());
                    }
                    if s.iter().any(|strip| strip.kind == "shoulder") {
                        shoulders.insert(link.element_id.as_str());
                    }
                }
                let h = road
                    .eval_reference_line(if start { 0. } else { road.length })?
                    .heading
                    + if start { 0. } else { PI };
                let end = surfaces
                    .get(&(road.id.as_str(), i))
                    .and_then(|s| mouth(normalize_angle(h), start, s, paint));
                mouths
                    .entry(link.element_id.as_str())
                    .or_insert_with(Vec::new)
                    .push(end);
            }
        }
        for j in layout.junctions.iter().filter(|j| !j.direct) {
            // A sidewalk-only road network already has an explicit curb
            // envelope. At a mixed intersection taper the highway shoulder
            // into the curb at the end of the local road.
            if walks.contains(j.id.as_str()) && !shoulders.contains(j.id.as_str()) {
                continue;
            }
            let Some(ends) = mouths
                .remove(j.id.as_str())
                .and_then(|v| v.into_iter().collect::<Option<Vec<_>>>())
            else {
                continue;
            };
            let paint = existing.get(j.id.as_str()).map_or(&[][..], Vec::as_slice);
            if let Some(corners) = perimeter(ends, paint) {
                self.view.junction_corners.insert(j.id.clone(), corners);
            }
        }
        Ok(())
    }
}
