//! Clip barriers in reference stations before sampling the actual lane boundary.
use crate::model::{ProjectLayout, RoadSpan};
use movara_core::{GuardrailKind, GuardrailRun, RoadLayout, RoadNetwork, Vec3};
use std::collections::BTreeMap;

pub(crate) fn build(
    source: &ProjectLayout,
    layout: &RoadLayout,
    spans: &BTreeMap<String, RoadSpan>,
    network: &mut RoadNetwork,
) {
    let authored: BTreeMap<_, _> = source
        .roads
        .iter()
        .filter(|r| r.median_guardrail || r.bike_guardrail)
        .map(|r| (r.id.as_str(), r))
        .collect();
    if authored.is_empty() {
        return;
    }
    let roads: BTreeMap<_, _> = layout.roads.iter().map(|r| (r.id.as_str(), r)).collect();
    let view = &mut network.view;
    for lane in &view.road_surfaces {
        let key = &lane.key;
        if lane.is_junction_lane || key.opposite || lane.stations.len() < 2 {
            continue;
        }
        let id = spans
            .get(&key.road_id)
            .map_or(key.road_id.as_str(), |s| s.road.as_str());
        let Some(r) = authored.get(id) else { continue };
        let road = roads[key.road_id.as_str()];
        let section = &road.lane_sections[key.section_index];
        let median = r.median_guardrail
            && key.lane_id == -1
            && lane.kind == "driving"
            && section
                .left
                .first()
                .is_some_and(|l| l.lane_type == "driving");
        let separator = r.bike_guardrail && lane.kind == "biking";
        if !median && !separator {
            continue;
        }
        let divider = if median {
            section.center.as_ref()
        } else {
            let side = if key.lane_id > 0 {
                &section.left
            } else {
                &section.right
            };
            side.iter()
                .find(|l| l.id.abs() == key.lane_id.abs() - 1 && l.lane_type == "driving")
        };
        let Some(divider) = divider else { continue };
        let end = *lane.stations.last().unwrap() - 3.;
        let mut gaps = Vec::new();
        for object in &road.objects {
            if object.object_type == "crosswalk" {
                let s = object.s - section.s;
                let pad = object.width / 2. + 1.5;
                gaps.push((s - pad, s + pad));
            }
        }
        for (i, mark) in divider.road_marks.iter().enumerate() {
            if mark.kind.contains("broken") || mark.kind == "none" {
                gaps.push((
                    mark.s_offset,
                    divider.road_marks.get(i + 1).map_or(end, |m| m.s_offset),
                ));
            }
        }
        gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut start = 3_f64;
        for (until, next) in gaps.into_iter().chain([(end, end)]) {
            let stop = end.min(until);
            if stop - start >= 2. {
                let at = |s: f64| {
                    let i = lane.stations.partition_point(|&v| v < s).max(1);
                    let a = lane.inner_boundary[i - 1];
                    let b = lane.inner_boundary[i];
                    let t = (s - lane.stations[i - 1]) / (lane.stations[i] - lane.stations[i - 1]);
                    Vec3::new(
                        a.x + t * (b.x - a.x),
                        a.y + t * (b.y - a.y),
                        a.z + t * (b.z - a.z),
                    )
                };
                let mut run = vec![at(start)];
                for (&s, &p) in lane.stations.iter().zip(&lane.inner_boundary) {
                    if s > start && s < stop {
                        run.push(p);
                    }
                }
                run.push(at(stop));
                view.guardrails.push(GuardrailRun {
                    kind: if median {
                        GuardrailKind::Median
                    } else {
                        GuardrailKind::Bike
                    },
                    points: run,
                });
            }
            start = start.max(next);
        }
    }
}
