//! Resolve an out-of-range cross-path station only when one crossing end
//! lies inside the named walking strip. Never search unrelated roads.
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
                    if (0.0..=road.length).contains(&link.station) {
                        continue;
                    }
                    let old = link.station;
                    let mut matches = vec![];
                    for s in [0., crossing.length] {
                        let i = if s == 0. {
                            0
                        } else {
                            crossing.lane_sections.len() - 1
                        };
                        let at = crossing.eval_lane_center(i, link.to, s)?.position;
                        candidates(road, link.from, at, &mut matches)?;
                    }
                    if let [s] = matches.as_slice() {
                        link.station = *s;
                        warnings.push(format!("Junction {} cross path {} on road {} lane {}: replaced out-of-range station {old} m with the unique crossing endpoint projection {s:.3} m",junction.id,path.id,road.id,link.from));
                    } else {
                        return Err(map_error(format!(
                            "junction {} cross path {}: station {old} m outside road {} lane {}, no unique walking landing",
                            junction.id, path.id, road.id, link.from
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

fn candidates(
    road: &RoadSpec,
    lane: i32,
    at: crate::Vec3,
    out: &mut Vec<f64>,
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
                if distance(s)? <= sample(s)?.width * 0.5
                    && out.last().is_none_or(|last| (last - s).abs() > 1e-5)
                {
                    out.push(s);
                }
            }
        }
    }
    Ok(())
}
