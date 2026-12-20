//! A pedestrian crossing is an edge between two named walking areas. The
//! crossing road supplies its own geometry without becoming a third sidewalk.
use super::*;
use crate::network::walk::WalkingPath;
use crate::road_layout::{CrossPathLink, JunctionSpec};

pub(crate) fn crossing_roads(layout: &RoadLayout) -> BTreeSet<&str> {
    layout
        .junctions
        .iter()
        .flat_map(|j| &j.context.paths)
        .map(|p| p.crossing_road.as_str())
        .collect()
}

fn landing(
    network: &RoadNetwork,
    road: &RoadSpec,
    link: &CrossPathLink,
) -> Result<(usize, Vec3), CoreError> {
    let s = checked_station(link.station, 0., road.length)?;
    let section = road.lane_sections.partition_point(|v| v.s <= s) - 1;
    let lane = lane_at(road, section, link.from)?;
    let mut candidates = network.sidewalk_keys.iter().enumerate().filter(|(_, k)| {
        k.road_id == road.id
            && k.section_index == section
            && (k.lane_id == link.from
                || (lane.lane_type == "curb" && k.lane_id.abs_diff(link.from) == 1))
    });
    if let Some((i, k)) = candidates.next()
        && candidates.next().is_none()
    {
        return Ok((i, road.eval_lane_center(section, k.lane_id, s)?.position));
    }
    Err(map_error(format!(
        "cross path needs a unique walking area on road {} at {s} m, lane {}",
        road.id, link.from
    )))
}

fn check_span(j: &JunctionSpec, roads: &BTreeMap<&str, &RoadSpec>) -> Result<(), CoreError> {
    if let Some(v) = &j.context.span
        && (!v.start.is_finite()
            || !v.end.is_finite()
            || v.start < 0.
            || v.start >= v.end
            || roads
                .get(v.main_road.as_str())
                .is_none_or(|r| v.end > r.length))
    {
        return Err(map_error(format!(
            "invalid virtual junction {} on road {}",
            j.id, v.main_road
        )));
    }
    Ok(())
}

pub(crate) fn compile(
    layout: &RoadLayout,
    roads: &BTreeMap<&str, &RoadSpec>,
    network: &mut RoadNetwork,
) -> Result<(), CoreError> {
    let road = |id: &str| {
        roads
            .get(id)
            .copied()
            .ok_or_else(|| map_error(format!("unknown cross path road {id}")))
    };
    for j in &layout.junctions {
        check_span(j, roads)?;
        for path in &j.context.paths {
            let crossing = road(&path.crossing_road)?;
            let axis = RoadAxis::from(crossing);
            let [start, end] = [road(&path.start.road)?, road(&path.end.road)?];
            if crossing.junction_id.as_deref() != Some(&j.id)
                || path.start.links.is_empty()
                || path.start.links.len() != path.end.links.len()
            {
                return Err(map_error(format!(
                    "cross path {} needs paired ends in junction {}",
                    path.id, j.id
                )));
            }
            let mut seen = BTreeSet::new();
            for a in &path.start.links {
                let (mut line, width, last) = sample_crossing(crossing, &axis, a.to)?;
                let Some(b) = path.end.links.iter().find(|v| v.to == last) else {
                    return Err(map_error(format!("unpaired end of cross path {}", path.id)));
                };
                if !seen.insert(last) {
                    return Err(map_error(format!(
                        "multiple paths reach the same end of cross path {}",
                        path.id
                    )));
                }
                for (r, link) in [(start, a), (end, b)] {
                    if let Some(v) = &j.context.span
                        && v.main_road == r.id
                        && !(v.start..=v.end).contains(&link.station)
                    {
                        return Err(map_error(format!(
                            "cross path {} falls outside virtual junction {}",
                            path.id, j.id
                        )));
                    }
                }
                let (i, u) = landing(network, start, a)?;
                let (k, v) = landing(network, end, b)?;
                if i == k {
                    return Err(map_error(format!(
                        "cross path {} must have distinct landings",
                        path.id
                    )));
                }
                // Crossing roads can be authored in either reference direction.
                // Both named landings determine the order of the entire sampled strip.
                let distance = |a: Vec3, b: Vec3| (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z);
                let (first, last) = (line[0], line[line.len() - 1]);
                let direct = distance(first, u) + distance(last, v);
                let reversed = distance(first, v) + distance(last, u);
                if (direct - reversed).abs() < 1e-6 {
                    return Err(map_error(format!(
                        "ambiguous landing order for cross path {}",
                        path.id
                    )));
                }
                if reversed < direct {
                    line.reverse();
                }
                let strip = WalkingPath::new(&line)?;
                let length = strip.length();
                let middle = strip.pose(length * 0.5, 1.)?;
                let heading = middle.yaw;
                network.view.crosswalks.push(Crosswalk3D {
                    centerline: strip.points,
                    landing_points: Some([u, v]),
                    contours: vec![],
                    landings: Some([i, k]),
                    owner: None,
                    signal_junction_id: None,
                    signal_group: signal_group_for_direction(heading.cos(), heading.sin()),
                    id: format!("crossPath:{}:{}:{}", j.id, path.id, a.to),
                    center: middle.position,
                    heading,
                    length,
                    width,
                });
            }
        }
    }
    Ok(())
}

/// Keep profile breakpoints and sample the lane axis directly so the route
/// remains curved even when road surfaces are requested at a coarse resolution.
fn sample_crossing(
    road: &RoadSpec,
    axis: &RoadAxis,
    mut id: i32,
) -> Result<(Vec<Vec3>, f64, i32), CoreError> {
    let mut line: Vec<Vec3> = vec![];
    let mut width = f64::INFINITY;
    for (i, section) in road.lane_sections.iter().enumerate() {
        let lane = lane_at(road, i, id)?;
        if !matches!(lane.lane_type.as_str(), "walking" | "sidewalk") {
            return Err(map_error(format!(
                "expected walking lane {id} on crossing road {} section {i}",
                road.id
            )));
        }
        let next = road.lane_sections.get(i + 1);
        let end = next.map_or(road.length, |s| s.s);
        let path = LanePath::compile(road, 0, i, id)?;
        let mut knots = path.breakpoints(axis);
        knots.push(end);
        let mut start = section.s;
        for stop in knots {
            let pieces = ((stop - start) / 0.25).ceil().max(1.) as usize;
            line.try_reserve(pieces)
                .map_err(|e| map_error(format!("crossing road {}: {e}", road.id)))?;
            for k in 0..=pieces {
                let s = if k == pieces {
                    stop
                } else {
                    start + (stop - start) * (k as f64 / pieces as f64)
                };
                let sample = path.evaluate(axis, s, true)?;
                width = width.min(sample.width);
                let p = sample.position;
                if let Some(q) = line.last().copied() {
                    let gap = (q.x - p.x).hypot(q.y - p.y).hypot(q.z - p.z);
                    if gap < 1e-7 {
                        continue;
                    }
                    if k == 0 && gap > 1e-3 {
                        return Err(map_error(format!(
                            "disconnected cross path on road {} lane {id} at s={s}",
                            road.id
                        )));
                    }
                }
                line.push(p);
            }
            start = stop;
        }
        if next.is_some() {
            let [to] = lane.successors.permanent.as_slice() else {
                return Err(map_error(format!(
                    "crossing road {} section {i} lane {id} requires one walking successor",
                    road.id
                )));
            };
            if lane_at(road, i + 1, *to)?.predecessors.permanent.as_slice() != [id] {
                return Err(map_error(format!(
                    "crossing road {} needs a reciprocal walking link at s={end}",
                    road.id
                )));
            }
            id = *to;
        }
    }
    if line.len() < 2 || width <= 0. || !width.is_finite() {
        return Err(map_error(format!(
            "invalid crossing strip on road {}",
            road.id
        )));
    }
    Ok((line, width, id))
}
