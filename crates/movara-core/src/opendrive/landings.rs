//! Recover stale landing references only on the named road, with evidence
//! from a single crossing endpoint and the adjoining walking strip.
use super::*;
use std::collections::BTreeMap;

pub(super) fn reconcile(
    roads: &[RoadSpec],
    junctions: &mut [JunctionSpec],
    warnings: &mut Vec<String>,
) -> Result<(), CoreError> {
    let by_id = roads
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect::<BTreeMap<_, _>>();
    let get = |id: &str| {
        by_id
            .get(id)
            .copied()
            .ok_or_else(|| map_error(format!("unknown cross path road {id}")))
    };
    for junction in junctions {
        for path in &mut junction.context.paths {
            let crossing = get(&path.crossing_road)?;
            for end in [&mut path.start, &mut path.end] {
                let road = get(&end.road)?;
                for link in &mut end.links {
                    let old = link.station;
                    let Some(matches) = recover(road, link, crossing)? else {
                        continue;
                    };
                    let [(lane, station)] = matches.as_slice() else {
                        return Err(map_error(format!(
                            "junction {} cross path {}: road {} lane {} at {old} m has no unique walking landing",
                            junction.id, path.id, road.id, link.from
                        )));
                    };
                    if *lane != link.from {
                        warnings.push(format!("Junction {} cross path {} on road {}: replaced curb lane {} with adjacent walking lane {} at {station:.3} m using the crossing endpoint",junction.id,path.id,road.id,link.from,lane));
                        link.from = *lane;
                    }
                    if *station != old {
                        let reason = if (0.0..=road.length).contains(&old) {
                            "displaced"
                        } else {
                            "out-of-range"
                        };
                        warnings.push(format!("Junction {} cross path {} on road {} lane {}: replaced {reason} station {old} m with the unique crossing endpoint projection {station:.3} m",junction.id,path.id,road.id,link.from));
                        link.station = *station;
                    }
                }
            }
        }
    }
    Ok(())
}

fn recover(
    road: &RoadSpec,
    link: &CrossPathLink,
    crossing: &RoadSpec,
) -> Result<Option<Vec<(i32, f64)>>, CoreError> {
    let mut matches = vec![];
    // An intervening lane section can renumber the crossing strip.
    // Do not probe a lane ID that only exists at the opposite end.
    let Some(last) = crossing.lane_sections.len().checked_sub(1) else {
        return Err(map_error(format!(
            "crossing road {} has no sections",
            crossing.id
        )));
    };
    let ends = [(0, 0.), (last, crossing.length)]
        .into_iter()
        .filter(|(i, _)| {
            let section = &crossing.lane_sections[*i];
            section.left.iter().chain(&section.right).any(|lane| {
                lane.id == link.to && matches!(lane.lane_type.as_str(), "walking" | "sidewalk")
            })
        })
        .map(|(i, s)| Ok((s, crossing.eval_lane_center(i, link.to, s)?)))
        .collect::<Result<Vec<_>, CoreError>>()?;
    let station = link.station;
    if !(0.0..=road.length).contains(&station) {
        for (_, at) in &ends {
            candidates(road, link.from, at.position, &mut matches)?;
        }
        return Ok(Some(matches));
    }

    let Some(i) = road
        .lane_sections
        .partition_point(|v| v.s <= station)
        .checked_sub(1)
    else {
        return Ok(None);
    };
    let current = &road.lane_sections[i];
    let lanes = || current.left.iter().chain(&current.right);
    // A station can still be in range after a road is shortened or reversed.
    // Preserve attachment to either the road reference or the crossing strip.
    // Only reproject when neither can reach the declared landing.
    if lanes().any(|l| l.id == link.from && matches!(l.lane_type.as_str(), "walking" | "sidewalk"))
    {
        let target = road.eval_lane_center(i, link.from, station)?;
        let near = |p: crate::Vec3, width: f64| {
            (p.x - target.position.x).hypot(p.y - target.position.y) <= (target.width + width) * 0.5
                && (p.z - target.position.z).abs() <= 0.75
        };
        for (s, at) in &ends {
            if near(at.position, at.width) || near(crossing.eval_reference_line(*s)?.position, 0.) {
                return Ok(None);
            }
        }
        for (_, at) in &ends {
            candidates(road, link.from, at.position, &mut matches)?;
        }
        return Ok(Some(matches));
    }
    if !lanes().any(|l| l.id == link.from && l.lane_type == "curb") {
        return Ok(None);
    }

    // Some maps link a crossing to a curb. Check the unique adjoining
    // walking strip at the declared station, regardless of road direction.
    for lane in lanes().filter(|lane| {
        lane.id.abs_diff(link.from) == 1
            && matches!(lane.lane_type.as_str(), "walking" | "sidewalk")
    }) {
        let target = road.eval_lane_center(i, lane.id, station)?;
        let (sin, cos) = target.heading.sin_cos();
        for (_, at) in &ends {
            let dx = at.position.x - target.position.x;
            let dy = at.position.y - target.position.y;
            if (dx * cos + dy * sin).abs() <= at.width * 0.5
                && (dx * sin - dy * cos).abs() <= target.width * 0.5
                && (at.position.z - target.position.z).abs() <= 0.75
            {
                matches.push((lane.id, station));
            }
        }
    }
    Ok(Some(matches))
}

fn candidates(
    road: &RoadSpec,
    lane: i32,
    at: crate::Vec3,
    out: &mut Vec<(i32, f64)>,
) -> Result<(), CoreError> {
    for (i, section) in road.lane_sections.iter().enumerate() {
        let lanes = || section.left.iter().chain(&section.right);
        let curb = lanes().any(|l| l.id == lane && l.lane_type == "curb");
        for strip in lanes().filter(|l| {
            matches!(l.lane_type.as_str(), "walking" | "sidewalk")
                && (l.id == lane || curb && l.id.abs_diff(lane) == 1)
        }) {
            let start = section.s;
            let end = road.lane_sections.get(i + 1).map_or(road.length, |s| s.s);
            let steps = ((end - start) / 0.5).ceil().clamp(2., 8192.) as usize;
            let sample = |s: f64| road.eval_lane_center(i, strip.id, s);
            let distance = |s: f64| -> Result<f64, CoreError> {
                let point = sample(s)?.position;
                Ok((point.x - at.x).hypot(point.y - at.y))
            };
            let step = (end - start) / steps as f64;
            let values = (0..=steps)
                .map(|k| distance(start + k as f64 * step))
                .collect::<Result<Vec<_>, _>>()?;
            for k in 0..=steps {
                if k > 0 && values[k - 1] <= values[k] || k < steps && values[k + 1] < values[k] {
                    continue;
                }
                let middle = start + k as f64 * step;
                let mut lo = (middle - step).max(start);
                let mut hi = (middle + step).min(end);
                for _ in 0..36 {
                    let third = (hi - lo) / 3.;
                    if distance(lo + third)? < distance(hi - third)? {
                        hi -= third;
                    } else {
                        lo += third;
                    }
                }
                let s = (lo + hi) * 0.5;
                let landing = sample(s)?;
                if distance(s)? <= landing.width * 0.5
                    && (landing.position.z - at.z).abs() <= 0.75
                    && out.last().is_none_or(|(last_id, last)| {
                        *last_id != strip.id || (last - s).abs() > 1e-5
                    })
                {
                    out.push((strip.id, s));
                }
            }
        }
    }
    Ok(())
}
