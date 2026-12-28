//! An end-to-end continuation has no crossing movement or signal phase.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct End {
    pub axis: usize,
    pub side: usize, // 0 = start, 1 = end
}
pub(super) struct Join {
    pub a: End,
    pub b: End,
    pub trim: f64,
}
impl Join {
    pub(super) fn new(a: End, b: End, x: f64, y: f64, radius: f64) -> Result<Self, CoreError> {
        let d = y - x
            + if a.side == b.side {
                std::f64::consts::PI
            } else {
                0.
            };
        let angle = d.sin().atan2(d.cos()).abs();
        if angle > 145_f64.to_radians() {
            return Err(invalid(
                "Road ends point back along each other. Open the corner or separate them",
            ));
        }
        let trim = if angle < 1e-6 {
            0.
        } else {
            radius * (angle * 0.5).tan()
        };
        Ok(Self { a, b, trim })
    }
    pub(super) fn build(
        &self,
        ends: &[[usize; 2]],
        roads: &mut Vec<AuthoredRoad>,
    ) -> Result<(), CoreError> {
        let a = ends[self.a.axis][self.a.side];
        let b = ends[self.b.axis][self.b.side];
        let front = self.a.side == 0;
        let back = self.b.side == 0;
        let (mut lanes, walks) =
            section::oriented_profile(&roads[a], if front { 0. } else { roads[a].length }, front);
        let (mut next, other) =
            section::oriented_profile(&roads[b], if back { 0. } else { roads[b].length }, !back);
        if lanes.iter().zip(&next).any(|(x, y)| x.len() != y.len()) {
            return Err(invalid(
                "Match lane counts at the shared endpoint before joining",
            ));
        }
        if self.trim == 0. {
            let endpoint =
                |r: &AuthoredRoad, start| profile::sample(r, if start { 0. } else { r.length });
            let [_, z, g] = endpoint(&roads[a], front);
            let [_, h, k] = endpoint(&roads[b], back);
            if (z - h).abs() > 1e-6 || (g - if front == back { -k } else { k }).abs() > 1e-5 {
                return Err(invalid("Match elevation and grade at the shared end"));
            }
            if a != b {
                let [first, second] = roads.get_disjoint_mut([a, b]).unwrap();
                section::blend_join(first, front, second, back)?;
                section::finish_walks(first)?;
                section::finish_walks(second)?;
                if section::has_taper(first) || section::has_taper(second) {
                    tapers::link_ends(first, front, second, back);
                    return Ok(());
                }
            }
            return link(roads, a, front, b, back);
        }
        let mut p = roads[a].eval_reference_line(if front { 0. } else { roads[a].length })?;
        let mut q = roads[b].eval_reference_line(if back { 0. } else { roads[b].length })?;
        if front {
            p.heading += std::f64::consts::PI;
        }
        if !back {
            q.heading += std::f64::consts::PI;
        }
        let id = format!("bend:{}+{}", roads[a].id, roads[b].id);
        let geometries = tangent_path(&id, p, q)?;
        if geometries.iter().any(|g| {
            let side = usize::from(curvature(*g) > 0.);
            curvature(*g).abs()
                >= 1.
                    / ((lanes[side].iter().sum::<f64>() + walks[side])
                        .max(next[side].iter().sum::<f64>() + other[side]))
        }) {
            return Err(invalid(
                "Insufficient sidewalk clearance. Move the road ends or widen the bend",
            ));
        }
        let mut bend = crate::compile::construction::straight_road(1, [0., 0.], [10., 0.], false)?;
        section::initialise(&mut bend, lanes.clone());
        bend.id = id;
        bend.name = "Bend".into();
        bend.auto_junctions = false;
        bend.length = geometries.iter().map(|g| g.length).sum();
        bend.geometries = geometries;
        bend.elevations = profile::blend(
            bend.length,
            p.position.z,
            q.position.z,
            if front { p.pitch.tan() } else { -p.pitch.tan() },
            if back { -q.pitch.tan() } else { q.pitch.tan() },
        );
        let edge_profile = |r: &AuthoredRoad, flip: bool, i: usize| {
            let cross = &r.lane_sections[0];
            let side = if (i == 0) ^ flip {
                &cross.right
            } else {
                &cross.left
            };
            side.iter()
                .find(|l| matches!(l.lane_type.as_str(), "biking" | "shoulder"))
                .map(|l| {
                    (
                        l.widths[0].a,
                        l.lane_type == "shoulder",
                        l.automatic_shoulder(),
                    )
                })
        };
        let s = &mut bend.spec.lane_sections[0];
        for (i, side) in [&mut s.right, &mut s.left].into_iter().enumerate() {
            if walks[i] == 0. || other[i] == 0. {
                side.pop();
            }
            match (
                edge_profile(&roads[a], front, i),
                edge_profile(&roads[b], !back, i),
            ) {
                (Some((x, closed_a, auto_a)), Some((y, closed_b, auto_b))) => {
                    let sign = if i == 0 { -1 } else { 1 };
                    let n = lanes[i].len();
                    let mut cycle = crate::compile::construction::lane(sign * (n as i32 + 1), true);
                    cycle.lane_type = if closed_a || closed_b {
                        "shoulder"
                    } else {
                        "biking"
                    }
                    .into();
                    if auto_a || auto_b {
                        cycle.set_automatic_shoulder();
                    }
                    if let Some(walk) = side.get_mut(n) {
                        walk.id += sign;
                    }
                    side.insert(n, cycle);
                    lanes[i].push(x);
                    next[i].push(y);
                }
                (None, None) => {}
                _ => return Err(invalid("Match cycle lanes at the shared endpoint")),
            }
            lanes[i].push(walks[i]);
            next[i].push(other[i]);
            for ((l, &x), &y) in side.iter_mut().zip(&lanes[i]).zip(&next[i]) {
                l.widths = section::blend_width(
                    &l.lane_type,
                    x,
                    y,
                    [0., bend.spec.length],
                    bend.spec.length,
                )?;
            }
        }
        let via = roads.len();
        roads.push(bend);
        link(roads, a, front, via, true)?;
        link(roads, via, false, b, back)
    }
}

fn link(
    roads: &mut [AuthoredRoad],
    a: usize,
    front: bool,
    b: usize,
    back: bool,
) -> Result<(), CoreError> {
    let s = &roads[a].lane_sections[0];
    let t = &roads[b].lane_sections[0];
    let ids = s
        .left
        .iter()
        .chain(&s.right)
        .filter(|l| {
            l.lane_type != "sidewalk"
                || section::has_walk(if (l.id > 0) ^ (front == back) {
                    &t.left
                } else {
                    &t.right
                })
        })
        .map(|l| l.id)
        .collect::<Vec<_>>();
    link_lanes(roads, a, front, b, back, &ids)
}
fn link_lanes(
    roads: &mut [AuthoredRoad],
    a: usize,
    front: bool,
    b: usize,
    back: bool,
    ids: &[i32],
) -> Result<(), CoreError> {
    for (i, start, j, other) in [(a, front, b, back), (b, back, a, front)] {
        let next = RoadLinkTarget {
            element_type: LinkElementType::Road,
            element_id: roads[j].id.clone(),
            contact_point: Some(if other {
                ContactPoint::Start
            } else {
                ContactPoint::End
            }),
        };
        let road = &mut roads[i];
        let slot = if start {
            &mut road.predecessor
        } else {
            &mut road.successor
        };
        if slot.is_some() {
            return Err(invalid("Road endpoint is already connected"));
        }
        *slot = Some(next);
        let idx = if start {
            0
        } else {
            road.lane_sections.len() - 1
        };
        let section = &mut road.lane_sections[idx];
        for lane in section.left.iter_mut().chain(&mut section.right) {
            let dst = if start == other { -lane.id } else { lane.id };
            if !ids.contains(&(if i == a { lane.id } else { dst })) {
                continue;
            }
            if start {
                lane.predecessors = (dst).into();
            } else {
                lane.successors = (dst).into();
            }
        }
    }
    Ok(())
}

// An imported road keeps its original geometry, sections, signals and links.
// Only a free end with coincident lane centres can accept a direct continuation.
pub(super) fn connect_imports(
    axes: &[&AuthoredRoad],
    ends: &[[usize; 2]],
    imported: &[[usize; 2]],
    roads: &mut [AuthoredRoad],
) -> Result<(), CoreError> {
    for (i, axis) in axes.iter().enumerate() {
        if !axis.auto_junctions || closed(axis) {
            continue;
        }
        for (side, &a) in ends[i].iter().enumerate() {
            let front = side == 0;
            let p = axis.eval_reference_line(if front { 0. } else { axis.length })?;
            for pair in imported {
                for (back, b) in [(true, pair[0]), (false, pair[1])] {
                    let target = &roads[b];
                    let s = if back { 0. } else { target.length };
                    let q = target.eval_reference_line(s)?;
                    if (p.position.x - q.position.x).hypot(p.position.y - q.position.y) > 1e-6
                        || (p.position.z - q.position.z).abs() >= 4.99
                    {
                        continue;
                    }
                    let incoming = &roads[a];
                    let start = if front { 0. } else { incoming.length };
                    let section = if back {
                        0
                    } else {
                        target.lane_sections.len() - 1
                    };
                    let end = &target.lane_sections[section];
                    let lanes = end.left.iter().chain(&end.right);
                    if target.junction_id.is_some()
                        || if back {
                            target.predecessor.is_some()
                        } else {
                            target.successor.is_some()
                        }
                    {
                        return Err(invalid("This imported endpoint is already connected"));
                    }
                    if !target.right_hand_traffic
                        || lanes.clone().filter(|l| l.lane_type == "driving").count()
                            != section::counts(incoming).iter().sum::<usize>()
                        || lanes.clone().any(|l| {
                            if back {
                                !l.predecessors.is_empty()
                            } else {
                                !l.successors.is_empty()
                            }
                        })
                    {
                        return Err(invalid(
                            "Match the free driving lanes at the imported endpoint",
                        ));
                    }
                    let mut ids = Vec::new();
                    let authored = &incoming.lane_sections[0];
                    for source in authored.left.iter().chain(&authored.right) {
                        let id = source.id;
                        let other = if front == back { -id } else { id };
                        // A cycle track continues on the matching cycle
                        // track, never on a motor lane with the same ID.
                        if !lanes
                            .clone()
                            .any(|l| l.id == other && l.lane_type == source.lane_type)
                        {
                            if source.lane_type == "sidewalk" {
                                continue;
                            }
                            return Err(invalid(
                                "Match the driving lanes and cycle tracks at the imported endpoint",
                            ));
                        }
                        let u = incoming.eval_lane_center(0, id, start)?;
                        let v = target.eval_lane_center(section, other, s)?;
                        let gap = (u.position.x - v.position.x)
                            .hypot(u.position.y - v.position.y)
                            .hypot(u.position.z - v.position.z);
                        if gap > 0.02
                            || (u.width - v.width).abs() > 0.02
                            || (u.heading - v.heading).cos() < 0.99999
                        {
                            return Err(invalid(
                                "Align the new road with the imported lane centres, widths and heading",
                            ));
                        }
                        ids.push(id);
                    }
                    link_lanes(roads, a, front, b, back, &ids)?;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn ramp_cuts(
    layout: &ProjectLayout,
    axes: &[&AuthoredRoad],
    cuts: &mut [Vec<Cut>],
) -> Result<(), CoreError> {
    let mut gores = vec![Vec::new(); axes.len()];
    for ramp in &layout.roads {
        let Some(anchor) = &ramp.ramp_anchor else {
            continue;
        };
        let i = axes
            .iter()
            .position(|r| r.id == anchor.road)
            .ok_or_else(|| invalid("The ramp needs its original straight carriageway"))?;
        let r = axes[i];
        let guide = crate::compile::ramp::ramp_guide(r)?
            .ok_or_else(|| invalid("The ramp needs its original straight carriageway"))?;
        if ramp.auto_junctions
            || ramp.lane_sections.len() != 1
            || !anchor.station.is_finite()
            || anchor.station <= 0.
            || anchor.station >= r.length
            || !(80.0..=500.).contains(&anchor.radius)
        {
            return Err(invalid("Invalid ramp attachment"));
        }
        // Only the physical openings and chevrons need exclusive space.
        // Adjacent solid lane lines may join into one continuous marking.
        let reach = crate::compile::ramp::gore_reach(anchor.radius, guide.width);
        let s = anchor.station;
        gores[i].push(if anchor.merge {
            (s - reach, s)
        } else {
            (s, s + reach)
        });
        cuts[i].push(Cut {
            visit: 0,
            at: anchor.station,
            setback: [0.; 2],
            junction: None,
        });
    }
    for intervals in &mut gores {
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        if intervals.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err(invalid("Move the ramps apart to separate their gore areas"));
        }
    }
    Ok(())
}

pub(super) fn connect_ramps(
    layout: &mut ProjectLayout,
    spans: &BTreeMap<String, crate::model::RoadSpan>,
) -> Result<(), CoreError> {
    for i in 0..layout.roads.len() {
        let Some(anchor) = layout.roads[i].ramp_anchor.take() else {
            continue;
        };
        let at = anchor.station;
        let find = |end: bool| {
            layout
                .roads
                .iter()
                .position(|r| {
                    spans.get(&r.id).is_some_and(|s| {
                        s.road == anchor.road
                            && (if end { s.end } else { s.start } - at).abs() < 1e-6
                    })
                })
                .ok_or_else(|| invalid("Move the ramp clear of other junctions"))
        };
        let (prev, next) = (find(true)?, find(false)?);
        let [before, after, ramp] = layout
            .roads
            .get_disjoint_mut([prev, next, i])
            .map_err(|_| invalid("Invalid ramp attachment"))?;
        let (old, through) = if anchor.merge {
            (after, before)
        } else {
            (before, after)
        };
        let id = format!("ramp:{}", ramp.id);
        let j = crate::compile::ramp::connect(old, through, ramp, id, anchor.merge, anchor.radius)?;
        let lane = j.connections[1].lane_links[0].clone();
        let join = if anchor.merge { lane.to } else { lane.from };
        let p = old.eval_lane_center(0, join, if anchor.merge { 0. } else { old.length })?;
        let q = ramp.eval_lane_center(0, -1, if anchor.merge { ramp.length } else { 0. })?;
        if (p.position.x - q.position.x).hypot(p.position.y - q.position.y) > 0.01
            || (p.position.z - q.position.z).abs() > 0.01
            || (p.heading - q.heading).cos() < 1. - 1e-5
        {
            return Err(invalid("Keep the ramp tangent to the outside lane"));
        }
        layout.junctions.push(j);
    }
    Ok(())
}
