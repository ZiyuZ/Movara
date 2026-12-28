//! Cut an imported through road only in the resolved layout. Its original
//! axis, lane IDs, markings and existing junctions remain authored data.
mod links;
mod segments;

use crate::model::AuthoredLane;

use super::*;
pub(super) use links::apply;
pub use links::{ImportedMovement, imported_movements};
use movara_core::road_layout::RoadMarkSpec;
pub(crate) use segments::segment;
pub(super) use segments::{attach, check_approach_space, clipped, trim_dividers};
use std::collections::BTreeMap;

/// The automatic junction solver uses plan-view lines and minor arcs, with
/// driving lanes numbered from the centre, shoulders, a cycle lane and a sidewalk.
pub fn can_intersect_import(road: &AuthoredRoad) -> bool {
    if road.temporary_lanes.is_some() || road.lane_sections.is_empty() {
        return false;
    }
    let supported = |side: &[AuthoredLane]| {
        let mut driving = true;
        for (i, l) in side.iter().enumerate() {
            if l.taper.is_some()
                || l.id.unsigned_abs() as usize != i + 1
                || l.widths.first().is_none_or(|p| p.s0 != 0.)
            {
                return false;
            }
            match l.lane_type.as_str() {
                "driving" if driving && !l.bidirectional() && l.forward(road) == (l.id < 0) => {}
                // The cycle track may sit behind a physical separation
                // strip, including on an imported divided carriageway.
                "shoulder" | "border" => driving = false,
                "biking"
                    if i + 1 == side.len() - usize::from(section::has_walk(side))
                        && !l.bidirectional()
                        && l.forward(road) == (l.id < 0) =>
                {
                    driving = false;
                }
                "sidewalk" if i + 1 == side.len() => {}
                _ => return false,
            }
        }
        true
    };
    !road.auto_junctions
        && road.junction_id.is_none()
        && road.right_hand_traffic
        && road.has_reference()
        && road
            .reference_controls
            .iter()
            .all(|p| p.dx == 0. && p.dy == 0.)
        && !road.id.contains(['@', '+', ':'])
        && road.geometries.iter().all(|g| {
            matches!(
                g.kind,
                PlanGeometryKind::Line | PlanGeometryKind::Arc { .. }
            ) && curvature(*g).abs() * g.length < std::f64::consts::PI
        })
        && road.lane_sections.iter().all(|s| {
            s.left
                .iter()
                .chain(&s.right)
                .any(|l| l.lane_type == "driving")
                && supported(&s.left)
                && supported(&s.right)
        })
}

// Preserve the original section-local widths, paint and lane IDs. The two
// sides of a section seam retain their own explicit lane links.
pub(super) fn add_seams(
    source: &AuthoredRoad,
    cuts: &mut Vec<Cut>,
    reserved: &mut Vec<(f64, f64)>,
) -> Result<(), CoreError> {
    for section in source.lane_sections.iter().skip(1) {
        let at = section.s;
        if reserved.iter().any(|&(a, b)| at >= a && at <= b) {
            return Err(invalid(
                "Move the junction clear of the imported lane section boundary",
            ));
        }
        reserved.push((at, at));
        cuts.push(Cut {
            at,
            visit: 0,
            junction: None,
            setback: [0.; 2],
        });
    }
    Ok(())
}
pub(super) fn link_seam(roads: &mut [AuthoredRoad], i: usize) {
    let (before, after) = roads.split_at_mut(i);
    let (a, b) = (&mut before[i - 1], &mut after[0]);
    a.successor = Some(RoadLinkTarget {
        element_type: LinkElementType::Road,
        element_id: b.id.clone(),
        contact_point: Some(ContactPoint::Start),
    });
    b.predecessor = Some(RoadLinkTarget {
        element_type: LinkElementType::Road,
        element_id: a.id.clone(),
        contact_point: Some(ContactPoint::End),
    });
}

pub(super) fn bounds(r: &AuthoredRoad) -> [(f64, f64); 2] {
    let mut result = [(f64::INFINITY, f64::NEG_INFINITY); 2];
    for g in &r.geometries {
        let margin = g.length + section::span(r);
        for ((lo, hi), x) in result.iter_mut().zip([g.x, g.y]) {
            *lo = lo.min(x - margin);
            *hi = hi.max(x + margin);
        }
    }
    result
}

pub(super) fn check_clear(r: &AuthoredRoad, reserved: &[(f64, f64)]) -> Result<(), CoreError> {
    for &(a, b) in reserved {
        profile::check_level_cut(r, a, b)?;
        if r.infrastructure.intersects(a, b) {
            return Err(invalid(format!(
                "Road {}: junction or cut at {a}..{b} m would divide a structure, object reference or external surface",
                r.id
            )));
        }
        let inside = |s: f64| s > a && s < b;
        if r.signals.iter().any(|o| inside(o.s))
            || r.signal_references.iter().any(|o| inside(o.s))
            || r.objects.iter().any(|o| {
                let (lo, hi) = o.attachment_span();
                hi > a && lo < b
            })
        {
            return Err(invalid(format!(
                "Move the junction clear of existing signals and objects on road {}",
                r.id
            )));
        }
    }
    Ok(())
}

// Translate the active paint record to a new origin without restarting its
// dash cycle. Explicit strokes retain only their remaining painted length.
pub(super) fn paint_from(mut mark: RoadMarkSpec, at: f64) -> RoadMarkSpec {
    let d = at - mark.s_offset;
    mark.s_offset = at;
    if d <= 0. {
        return mark;
    }
    mark.lines.retain_mut(|l| {
        l.s_offset -= d;
        if l.s_offset < 0. && !l.explicit && l.space == 0. {
            // A continuous offset line resumes immediately after the cut.
            l.s_offset = 0.;
        } else if l.s_offset < 0. && !l.explicit && l.length + l.space > 0. {
            l.s_offset = -(-l.s_offset).rem_euclid(l.length + l.space);
        }
        if l.explicit && l.s_offset < 0. {
            l.length += l.s_offset;
            l.s_offset = 0.;
            return l.length > 0.;
        }
        true
    });
    let first = mark.sway.partition_point(|p| p.s0 <= d).saturating_sub(1);
    mark.sway.drain(..first);
    for p in &mut mark.sway {
        if p.s0 < d {
            p.a = p.eval(d);
            p.b = p.deriv(d);
            p.c += 3. * p.d * (d - p.s0);
        }
        p.s0 = (p.s0 - d).max(0.);
    }
    mark
}

pub(super) fn slice(part: &mut AuthoredRoad, start: f64, end: f64, source: &AuthoredRoad) {
    let index = section::index_at(source, start);
    let origin = source.lane_sections[index].s;
    let limit = source
        .lane_sections
        .get(index + 1)
        .map_or(source.length, |s| s.s);
    part.reference_controls.clear();
    part.reference_base.clear();
    if let Some(anchor) = &part.ramp_anchor
        && if anchor.merge {
            end < source.length
        } else {
            start > 0.
        }
    {
        part.ramp_anchor = None;
    }
    part.infrastructure
        .retain_segment(start, end, end == source.length);
    profile::slice_import(part, source, start, end);
    // Point attachments at a retained lane-section seam are owned by
    // the next piece, consistent with section::index_at at that station.
    let owns =
        |s: f64| s >= start && (s < end || s == end && (end != limit || end == source.length));
    part.signals.retain_mut(|o| {
        let keep = owns(o.s);
        o.s -= start;
        keep
    });
    part.signal_references.retain_mut(|o| {
        let keep = owns(o.s);
        o.s -= start;
        keep
    });
    for o in &mut part.objects {
        o.rebase_road_positions(start);
    }
    let s = &mut part.lane_sections[0];
    for l in s.center.iter_mut().chain(&mut s.left).chain(&mut s.right) {
        if start > origin {
            l.predecessors = Default::default();
        }
        if end < limit {
            l.successors = Default::default();
        }
        let (start, end) = (start - origin, end - origin);
        let first = l
            .road_marks
            .partition_point(|m| m.s_offset <= start)
            .saturating_sub(1);
        l.road_marks.drain(..first);
        l.road_marks.retain(|m| m.s_offset < end);
        for m in &mut l.road_marks {
            if m.s_offset < start {
                *m = paint_from(m.clone(), start);
            }
            m.s_offset -= start;
        }
    }
}

// The first piece retains the original ID. Move references to the original
// end, including explicit restrictions, to the last piece.
pub(super) fn rebind(
    layout: &mut ProjectLayout,
    tails: &BTreeMap<String, String>,
) -> Result<(), CoreError> {
    if tails.is_empty() {
        return Ok(());
    }
    let roads = layout
        .roads
        .iter()
        .map(|r| (&r.id, r))
        .collect::<BTreeMap<_, _>>();
    for j in &mut layout.junctions {
        for c in &mut j.connections {
            if j.direct
                && c.contact_point == ContactPoint::End
                && let Some(new) = tails.get(&c.connecting_road)
            {
                c.connecting_road.clone_from(new);
            }
            if let Some(new) = tails.get(&c.incoming_road) {
                // Sidewalks are bidirectional. A negative sidewalk lane can
                // connect at the start even on a right-hand traffic road.
                let contact = roads
                    .get(&c.connecting_road)
                    .and_then(|r| match c.contact_point {
                        ContactPoint::Start => r.predecessor.as_ref(),
                        ContactPoint::End => r.successor.as_ref(),
                    })
                    .filter(|l| {
                        l.element_type == LinkElementType::Road && l.element_id == c.incoming_road
                    })
                    .and_then(|l| l.contact_point);
                let end = if let Some(contact) = contact {
                    contact == ContactPoint::End
                } else {
                    let points_here = |l: &Option<RoadLinkTarget>| {
                        l.as_ref().is_some_and(|l| {
                            l.element_type == LinkElementType::Junction && l.element_id == j.id
                        })
                    };
                    match (
                        points_here(&roads[&c.incoming_road].predecessor),
                        points_here(&roads[new].successor),
                    ) {
                        (true, false) => false,
                        (false, true) => true,
                        _ => {
                            return Err(invalid(format!(
                                "Ambiguous connection to junction {} on road {}",
                                j.id, c.incoming_road
                            )));
                        }
                    }
                };
                if end {
                    c.incoming_road.clone_from(new);
                }
            }
        }
        j.blocked_entries = std::mem::take(&mut j.blocked_entries)
            .into_iter()
            .map(|[mut from, mut via]| {
                if from.lane_id < 0
                    && let Some(id) = tails.get(&from.road_id)
                {
                    from.road_id.clone_from(id);
                    from.section_index = 0;
                }
                if via.lane_id > 0
                    && let Some(id) = tails.get(&via.road_id)
                {
                    via.road_id.clone_from(id);
                    via.section_index = 0;
                }
                [from, via]
            })
            .collect();
    }
    for r in &mut layout.roads {
        for link in [&mut r.spec.predecessor, &mut r.spec.successor]
            .into_iter()
            .flatten()
        {
            if link.element_type == LinkElementType::Road
                && link.contact_point == Some(ContactPoint::End)
                && let Some(new) = tails.get(&link.element_id)
            {
                link.element_id.clone_from(new);
            }
        }
    }
    Ok(())
}

pub(super) fn finish_walks(part: &mut AuthoredRoad, first_object: usize) {
    let cross = &part.spec.lane_sections[0];
    for o in &mut part.spec.objects[first_object..] {
        if o.object_type != "crosswalk" {
            continue;
        }
        let extent = |side: &[AuthoredLane]| {
            side.iter()
                .take_while(|l| l.lane_type != "sidewalk")
                .map(|l| section::nominal_width(l, o.s))
                .sum::<f64>()
        };
        let (left, right) = (extent(&cross.left), extent(&cross.right));
        o.t = (left - right) * 0.5;
        o.length = left + right;
    }
}

// Resolve every station against the same split map used by the viewport.
// A new vehicle junction cannot consume an existing pedestrian crossing.
pub(super) fn rebind_crossings(
    layout: &mut ProjectLayout,
    spans: &BTreeMap<String, crate::model::RoadSpan>,
) -> Result<(), CoreError> {
    let piece = |road: &str, a: f64, b: f64| -> Result<Option<(&String, f64)>, CoreError> {
        if !spans.contains_key(road) {
            return Ok(None);
        }
        let mut matches = spans.iter().filter(|(_, span)| {
            !span.bend && span.road == road && span.start <= a && span.end >= b
        });
        if let Some((id, span)) = matches.next()
            && matches.next().is_none()
        {
            return Ok(Some((id, span.start)));
        }
        Err(invalid(format!(
            "Road {road}: the junction would cut through a crossing at {a}–{b} m"
        )))
    };
    for station in &mut layout.context.stations {
        for platform in &mut station.platforms {
            for seg in &mut platform.segments {
                if let Some((id, start)) = piece(&seg.road, seg.start, seg.end).map_err(|_| {
                    invalid(format!(
                        "Move the junction clear of station {} platform {} on road {}",
                        station.id, platform.id, seg.road
                    ))
                })? {
                    seg.road.clone_from(id);
                    seg.start -= start;
                    seg.end -= start;
                }
            }
        }
    }
    for (signal_id, anchor) in layout
        .roads
        .iter_mut()
        .flat_map(|r| &mut r.signals)
        .flat_map(|s| s.physical_anchors_mut())
    {
        if let movara_core::road_layout::SignalPosition::Road { road, s, .. } = anchor
            && let Some((id, start)) = piece(road, *s, *s).map_err(|_| {
                invalid(format!(
                    "Move the junction clear of signal {signal_id} on road {road} at {s} m"
                ))
            })?
        {
            road.clone_from(id);
            *s -= start;
        }
    }
    for j in &mut layout.junctions {
        if let Some(v) = &mut j.context.span
            && let Some((id, start)) = piece(&v.main_road, v.start, v.end)?
        {
            for r in j
                .context
                .priorities
                .iter_mut()
                .flatten()
                .filter(|r| **r == v.main_road)
            {
                r.clone_from(id);
            }
            v.main_road.clone_from(id);
            v.start -= start;
            v.end -= start;
        }
        for path in &mut j.context.paths {
            for end in [&mut path.start, &mut path.end] {
                let mut stations = end.links.iter().map(|l| l.station);
                let Some(first) = stations.next() else {
                    return Err(invalid("Missing crossing landing"));
                };
                let (lo, hi) = stations.fold((first, first), |(a, b), s| (a.min(s), b.max(s)));
                if let Some((id, start)) = piece(&end.road, lo, hi)? {
                    end.road.clone_from(id);
                    for l in &mut end.links {
                        l.station -= start;
                    }
                }
            }
        }
    }
    Ok(())
}
