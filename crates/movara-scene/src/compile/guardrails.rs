//! Clip barriers in reference stations before sampling the actual lane boundary.
use crate::model::{ProjectLayout, RoadSpan};
use movara_core::{GuardrailKind, GuardrailRun, RoadLayout, RoadNetwork, Vec3, road_layout::*};
use std::collections::BTreeMap;

/// The editor and exchange writer use the same clipped intervals. Keep
/// reference stations for OpenDRIVE and the sampled grade in the view.
struct Strip<'a> {
    lane: &'a movara_core::network::RoadSurface,
    start: f64,
    stop: f64,
    kind: GuardrailKind,
}

fn strips<'a>(
    source: &ProjectLayout,
    layout: &RoadLayout,
    spans: &BTreeMap<String, RoadSpan>,
    network: &'a RoadNetwork,
) -> Vec<Strip<'a>> {
    let mut result = Vec::new();
    let authored: BTreeMap<_, _> = source
        .roads
        .iter()
        .filter(|r| r.median_guardrail || r.bike_guardrail)
        .map(|r| (r.id.as_str(), r))
        .collect();
    if authored.is_empty() {
        return result;
    }
    let roads: BTreeMap<_, _> = layout.roads.iter().map(|r| (r.id.as_str(), r)).collect();
    let view = &network.view;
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
            side.iter().find(|l| {
                l.id.abs() == key.lane_id.abs() - 1
                    && matches!(l.lane_type.as_str(), "driving" | "border")
            })
        };
        let Some(divider) = divider else { continue };
        let end = *lane.stations.last().unwrap() - 3.;
        let mut gaps = Vec::new();
        for object in &road.objects {
            if object.object_type == "crosswalk"
                && (object.details.validity.is_empty()
                    || object.details.validity.iter().any(|&(from, to)| {
                        (from..=to).contains(&divider.id) && (from..=to).contains(&key.lane_id)
                    }))
            {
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
                result.push(Strip {
                    lane,
                    start,
                    stop,
                    kind: if median {
                        GuardrailKind::Median
                    } else {
                        GuardrailKind::Bike
                    },
                });
            }
            start = start.max(next);
        }
    }
    result
}

pub(crate) fn build(
    source: &ProjectLayout,
    layout: &RoadLayout,
    spans: &BTreeMap<String, RoadSpan>,
    network: &mut RoadNetwork,
) {
    let generated: Vec<_> = strips(source, layout, spans, network)
        .into_iter()
        .map(
            |Strip {
                 lane,
                 start,
                 stop,
                 kind,
             }| {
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

                GuardrailRun {
                    kind,
                    points: run,
                    dimensions: None,
                }
            },
        )
        .collect();
    network.view.guardrails.extend(generated);
}

const GENERATED: &str = "movara.guardrail";

/// Other readers see standard continuous barriers. Only Movara needs
/// this hint to recover editable flags (and recut gaps after road edits).
pub(crate) fn restore(road: &mut crate::model::AuthoredRoad) {
    road.spec.objects.retain(|o| {
        if o.object_type != "barrier"
            || o.details.subtype.as_deref() != Some("guardRail")
            || o.details.repeats.is_empty()
            || o.details.repeats.iter().any(|r| r.distance != 0.)
        {
            return true;
        }
        match o
            .details
            .user_data
            .iter()
            .find(|a| a.code == GENERATED)
            .and_then(|a| a.value.as_deref())
        {
            Some("median") => road.median_guardrail = true,
            Some("bike") => road.bike_guardrail = true,
            _ => return true,
        }
        false
    });
}

pub(crate) fn project(
    source: &ProjectLayout,
    layout: &mut RoadLayout,
    spans: &BTreeMap<String, RoadSpan>,
    network: &RoadNetwork,
) -> Result<(), movara_core::CoreError> {
    let mut ids: std::collections::BTreeSet<_> = layout
        .roads
        .iter()
        .flat_map(|r| &r.objects)
        .map(|o| o.id.clone())
        .collect();
    let mut serial = 0;
    let runs = strips(source, layout, spans, network);
    let mut roads: BTreeMap<_, _> = layout.roads.iter_mut().map(|r| (r.id.clone(), r)).collect();
    for strip in runs {
        let key = &strip.lane.key;
        let road = roads.get_mut(&key.road_id).unwrap();
        let base = road.lane_sections[key.section_index].s;
        let (label, height) = match strip.kind {
            GuardrailKind::Median => ("median", 1.12),
            GuardrailKind::Bike => ("bike", 0.88),
            // Continuous parapets are authored road objects already.
            GuardrailKind::Concrete => continue,
        };
        let stations = std::iter::once(strip.start)
            .chain(
                strip
                    .lane
                    .stations
                    .iter()
                    .copied()
                    .filter(|s| *s > strip.start && *s < strip.stop),
            )
            .chain([strip.stop]);
        let points = stations
            .map(|s| {
                road.lane_inner_offset(key.section_index, key.lane_id, s)
                    .map(|t| (s + base, t))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut repeats = Vec::new();
        // Split at lateral changes only. Curvature and elevation follow
        // the reference line, so a long bend often needs just one repeat.
        let mut pending = vec![(0, points.len() - 1)];
        while let Some((first, last)) = pending.pop() {
            let (s, t) = points[first];
            let (end, to) = points[last];
            let length = end - s;
            if length <= 1e-8 {
                continue;
            }
            if let Some((index, _)) = (first + 1..last)
                .map(|j| {
                    let (x, y) = points[j];
                    (j, (y - (t + (to - t) * (x - s) / length)).abs())
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|p| p.1 > 0.004)
            {
                pending.push((index, last));
                pending.push((first, index));
                continue;
            }
            repeats.push(ObjectRepeat {
                s,
                length,
                distance: 0.,
                t: [t, to],
                height: [height; 2],
                z_offset: [0.; 2],
                width: [Some(0.12); 2],
                object_length: [None; 2],
                radius: [None; 2],
                detached: None,
                lateral_coefficients: [None; 3],
            });
        }
        let id = loop {
            serial += 1;
            let id = format!("mv-rail-{serial}");
            if ids.insert(id.clone()) {
                break id;
            }
        };
        let (s, t) = points[0];
        road.objects.push(RoadObjectSpec {
            id,
            name: format!("{label} guardrail"),
            object_type: "barrier".into(),
            temporary: false,
            invalidated: false,
            radius: None,
            crossing_owner: None,
            pavement: None,
            outlines: vec![],
            s,
            t,
            z_offset: 0.,
            hdg: 0.,
            length: 0.,
            width: 0.,
            height,
            details: ObjectDetails {
                subtype: Some("guardRail".into()),
                orientation: Some("none".into()),
                repeats,
                user_data: vec![UserAttribute {
                    code: GENERATED.into(),
                    value: Some(label.into()),
                    records: vec![],
                }],
                ..Default::default()
            },
        });
    }
    Ok(())
}
