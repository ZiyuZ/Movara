//! A pedestrian crossing is an edge between two named walking areas. The
//! crossing road supplies the width, not a third spawnable sidewalk.
use super::*;
use crate::road_layout::{CrossPathLink, JunctionSpec};

pub(super) fn crossing_roads(layout: &RoadLayout) -> BTreeSet<&str> {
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

pub(super) fn compile(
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
            let [start, end] = [road(&path.start.road)?, road(&path.end.road)?];
            if crossing.junction_id.as_deref() != Some(&j.id)
                || crossing.lane_sections.len() != 1
                || path.start.links.is_empty()
                || path.start.links.len() != path.end.links.len()
            {
                return Err(map_error(format!(
                    "cross path {} needs a single crossing section with paired ends in junction {}",
                    path.id, j.id
                )));
            }
            let mut seen = BTreeSet::new();
            for a in &path.start.links {
                let Some(b) = path.end.links.iter().find(|v| v.to == a.to) else {
                    return Err(map_error(format!("unpaired end of cross path {}", path.id)));
                };
                if !seen.insert(a.to)
                    || !matches!(
                        lane_at(crossing, 0, a.to)?.lane_type.as_str(),
                        "walking" | "sidewalk"
                    )
                {
                    return Err(map_error(format!(
                        "expected distinct walking lanes on cross path {}",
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
                let (dx, dy) = (v.x - u.x, v.y - u.y);
                let length = dx.hypot(dy);
                let width = crossing
                    .eval_lane_center(0, a.to, crossing.length / 2.)?
                    .width;
                if i == k || length <= 0. || !width.is_finite() || width <= 0. {
                    return Err(map_error(format!(
                        "invalid dimensions or landings of cross path {}",
                        path.id
                    )));
                }
                let heading = dy.atan2(dx);
                network.crosswalks.push(Crosswalk3D {
                    landings: Some([i, k]),
                    owner: None,
                    signal_junction_id: None,
                    signal_group: signal_group_for_direction(heading.cos(), heading.sin()),
                    id: format!("crossPath:{}:{}:{}", j.id, path.id, a.to),
                    center: Vec3::new((u.x + v.x) / 2., (u.y + v.y) / 2., (u.z + v.z) / 2.),
                    heading,
                    length,
                    width,
                });
            }
        }
    }
    Ok(())
}
