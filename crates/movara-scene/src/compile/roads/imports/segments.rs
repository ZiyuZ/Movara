use crate::compile::roads::*;
pub(in crate::compile::roads) fn clipped(
    source: &AuthoredRoad,
    start: f64,
    end: f64,
) -> Vec<PlanGeometry> {
    source
        .geometries
        .iter()
        .filter_map(|&g| {
            let lo = g.s.max(start);
            let hi = (g.s + g.length).min(end);
            if hi - lo <= 1e-9 {
                return None;
            }
            let (x, y, hdg) = intersection::pose(g, lo - g.s);
            Some(PlanGeometry {
                s: lo - start,
                x,
                y,
                hdg,
                length: hi - lo,
                kind: g.kind,
            })
        })
        .collect()
}

pub(crate) fn segment(
    source: &AuthoredRoad,
    index: usize,
    start: f64,
    end: f64,
) -> Result<AuthoredRoad, CoreError> {
    let mut part = source.clone();
    part.auto_junctions = false;
    part.roundabout = false;
    part.junction_crosswalk_width = None;
    part.control_points.clear();
    part.corner_radii.clear();
    part.tangents.clear();
    if index > 0 {
        part.id = format!("{}@{index}", source.id);
    }
    part.geometries = clipped(source, start, end);
    part.elevations = profile::slice(source, start, end);
    part.length = end - start;
    let at_section = |s| source.lane_sections.iter().skip(1).any(|v| v.s == s);
    let seam_start = at_section(start);
    let seam_end = at_section(end);
    part.objects.retain_mut(|object| {
        if object.s < start || object.s > end {
            return false;
        }
        // A section seam has no gap. A point at the seam belongs to the
        // following piece, unless its geometry extends into the first one.
        if (seam_start && object.s == start) || (seam_end && object.s == end) {
            let before = object.attachment_span().0 < object.s;
            if before != (object.s == end) {
                return false;
            }
        }
        object.s -= start;
        true
    });
    // A record active before the cut becomes the first record of the new piece.
    let first = part
        .types
        .partition_point(|t| t.s <= start)
        .saturating_sub(1);
    part.types.drain(..first);
    part.types.retain(|t| t.s < end);
    for t in &mut part.types {
        t.s = (t.s - start).max(0.);
    }
    let index = section::index_at(source, start);
    let mut local = part.lane_sections.swap_remove(index);
    let (start, end) = (start - local.s, end - local.s);
    local.s = 0.;
    part.lane_sections = vec![local];
    let section = &mut part.lane_sections[0];
    if !source.auto_junctions {
        for side in [&mut section.left, &mut section.right] {
            clip_transitions(side, start, end)?;
        }
    }
    if source.auto_junctions {
        for l in section
            .center
            .iter_mut()
            .chain(&mut section.left)
            .chain(&mut section.right)
        {
            let marks = &mut l.road_marks;
            let first = marks
                .partition_point(|m| m.s_offset <= start)
                .saturating_sub(1);
            marks.drain(..first);
            marks.retain(|m| m.s_offset < end);
            for m in marks {
                m.s_offset = (m.s_offset - start).max(0.);
            }
        }
    }
    for l in section.left.iter_mut().chain(&mut section.right) {
        {
            let first = l
                .widths
                .partition_point(|w| w.s0 <= start)
                .saturating_sub(1);
            l.widths.drain(..first);
            l.widths.retain(|w| w.s0 <= end);
            for w in &mut l.widths {
                // A taper cut can fall inside a changing width. Translate the
                // active polynomial to the cut, preserving its derivatives.
                if w.s0 < start {
                    w.a = w.eval(start);
                    w.b = w.deriv(start);
                    w.c += 3. * w.d * (start - w.s0);
                }
                w.s0 = (w.s0 - start).max(0.);
            }
        }
        let first = l
            .speeds
            .partition_point(|v| v.s_offset <= start)
            .saturating_sub(1);
        l.properties.clip(start, end);
        l.speeds.drain(..first);
        l.speeds.retain(|v| v.s_offset < end);
        for v in &mut l.speeds {
            v.s_offset = (v.s_offset - start).max(0.);
        }
    }
    part.stencils = source
        .stencils
        .iter()
        .filter(|m| m.station >= start && m.station < end)
        .cloned()
        .map(|mut m| {
            m.station -= start;
            m
        })
        .collect();
    if source.auto_junctions && !source.signals.is_empty() {
        let mut boards = source.speed_boards();
        boards.retain(|b| b.station >= start && (b.station < end || end == source.length));
        // Width polynomials are already local here, but authored tapers still
        // use source stations until slice_tapers. Evaluate both in the source
        // frame, then give each board its segment-local identity and station.
        let mut signals = section::speed_boards(source, &boards)?;
        for (i, signal) in signals.iter_mut().enumerate() {
            signal.id = format!("{}:limit:{i}", part.id);
            signal.s -= start;
        }
        part.signals = signals;
    }
    Ok(part)
}

// Imported widths already describe the paved wedge. Only a piece retaining
// its zero-width tip also needs the shared travel path and lane reservation.
fn clip_transitions(
    side: &mut [crate::model::AuthoredLane],
    start: f64,
    end: f64,
) -> Result<(), CoreError> {
    for i in 0..side.len() {
        let Some(mut t) = side[i].taper.take() else {
            continue;
        };
        if i == 0 {
            return Err(invalid("A lane transition requires an inner lane"));
        }
        let widening = t.wide > t.tip;
        if (widening && start == t.tip) || (!widening && (end - t.tip).abs() <= 1e-7) {
            (t.wide, t.tip) = if widening {
                (end - start, 0.)
            } else {
                (0., end - start)
            };
            side[i].taper = Some(t);
        } else {
            use movara_core::road_layout::TaperMode;
            match t.mode {
                TaperMode::Shared => (),
                TaperMode::Inner => side[i].lane_type = "driving".into(),
                TaperMode::Outer => side[i - 1].lane_type = "driving".into(),
            }
        }
    }
    Ok(())
}

// Break longitudinal paint at crossings and at the upstream face of a stop
// bar. Only the incoming carriageway reaches that bar. Keep curb lines intact.
pub(in crate::compile::roads) fn trim_dividers(road: &mut AuthoredRoad, first_object: usize) {
    let section = &mut road.spec.lane_sections[0];
    let dividers = |side: &[crate::model::AuthoredLane]| {
        side.iter()
            .take_while(|l| matches!(l.lane_type.as_str(), "driving" | "taper"))
            .count()
            .saturating_sub(1)
    };
    let left = dividers(&section.left);
    let right = dividers(&section.right);
    for lane in section
        .center
        .iter_mut()
        .chain(&mut section.left[..left])
        .chain(&mut section.right[..right])
    {
        let marks = &mut lane.spec.road_marks;
        if marks.is_empty() {
            continue;
        }
        let mut gaps: Vec<(f64, f64)> = Vec::new();
        for o in &road.spec.objects[first_object..] {
            let (start, end) = if o.object_type == "crosswalk" {
                if !o.details.validity.is_empty()
                    && !o.details.validity.iter().any(|&(from, to)| {
                        let outer = lane.spec.id + lane.spec.id.signum();
                        (from..=to).contains(&lane.spec.id) && (from..=to).contains(&outer)
                    })
                {
                    continue;
                }
                let half = o.width * 0.5 + 0.5;
                (o.s - half, o.s + half)
            } else if matches!(
                o.pavement,
                Some(
                    movara_core::road_layout::PavementKind::StopLine
                        | movara_core::road_layout::PavementKind::YieldLine
                )
            ) && f64::from(lane.spec.id) * o.t >= 0.
            {
                if o.t > 0. {
                    (0., o.s + o.width * 0.5)
                } else {
                    (o.s - o.width * 0.5, road.spec.length)
                }
            } else {
                continue;
            };
            gaps.push((start.max(0.), end.min(road.spec.length)));
        }
        if gaps.is_empty() {
            continue;
        }
        let source = std::mem::take(marks);
        let mut stations = source
            .iter()
            .map(|m| m.s_offset)
            .chain(gaps.iter().flat_map(|&(a, b)| [a, b]))
            .collect::<Vec<_>>();
        stations.sort_by(f64::total_cmp);
        stations.dedup();
        for at in stations {
            if at >= road.spec.length - 1e-8 {
                continue;
            }
            let Some(i) = source.partition_point(|m| m.s_offset <= at).checked_sub(1) else {
                continue;
            };
            let mut mark = imports::paint_from(source[i].clone(), at);
            if gaps.iter().any(|&(a, b)| a <= at && at < b) {
                if marks.is_empty() || marks.last().is_some_and(|m| m.kind == "none") {
                    continue;
                }
                mark.kind = "none".into();
                mark.lines.clear();
                // No <type> element is written for an empty marking.
                // Do not carry the interrupted stripe's type into a gap.
                mark.type_name = None;
                mark.type_width = None;
            }
            marks.push(mark);
        }
    }
}

// The two stop lines delimit the portion available for mid-block crossings.
pub(in crate::compile::roads) fn check_approach_space(
    part: &AuthoredRoad,
    first_signal: usize,
    first_object: usize,
) -> Result<(), CoreError> {
    let mut lo = 0.;
    let mut hi = part.length;
    for signal in &part.signals[first_signal..] {
        if signal.orientation == "-" {
            lo = signal.s + 0.5;
        } else {
            hi = signal.s - 0.5;
        }
    }
    if lo > hi
        || part.objects[first_object..]
            .iter()
            .filter(|w| w.object_type == "crosswalk")
            .any(|w| {
                let a = w.s - w.width / 2.;
                let b = w.s + w.width / 2.;
                if w.id.starts_with("crossing-") {
                    a < lo || b > hi
                } else if w.id.ends_with(":start") {
                    b > hi
                } else {
                    a < lo
                }
            })
    {
        return Err(invalid(
            "Leave room between stop lines and adjacent crossings",
        ));
    }
    Ok(())
}

pub(in crate::compile::roads) fn attach(
    part: &mut AuthoredRoad,
    at_start: bool,
    approach: &movara_core::road_layout::ApproachKey,
    walk: Option<f64>,
    offset: f64,
) {
    let junction = &approach.junction;
    let link = Some(RoadLinkTarget {
        element_type: LinkElementType::Junction,
        element_id: junction.into(),
        contact_point: None,
    });
    let station = |d: f64| if at_start { d } else { part.spec.length - d };
    if at_start {
        part.spec.predecessor = link
    } else {
        part.spec.successor = link
    }
    if let Some(width) = walk {
        let mut crossing = road_crossing(
            format!(
                "walk-{}:{junction}:{}",
                part.id,
                if at_start { "start" } else { "end" }
            ),
            station(offset + width / 2.),
            width,
        );
        crossing.crossing_owner = Some(movara_core::road_layout::CrossingOwner::Approach(
            approach.clone(),
        ));
        part.objects.push(crossing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SpeedBoard;
    use movara_core::road_layout::{LaneTaper, TaperMode};

    #[test]
    fn crossing_resumes_a_continuous_inset_line_without_stale_type_metadata() {
        let mut road = crate::straight_road(1, [0., 0.], [70., 0.], false).unwrap();
        let mark = &mut road.lane_sections[0].center.as_mut().unwrap().road_marks[0];
        mark.type_name = Some("solid".into());
        mark.type_width = Some(0.15);
        mark.lines.push(movara_core::road_layout::RoadMarkLine {
            explicit: false,
            length: 6.,
            space: 0.,
            t_offset: -0.18,
            s_offset: 0.,
            width: 0.15,
            color: "white".into(),
            rule: "none".into(),
        });
        road.objects.push(road_crossing("walk".into(), 33., 4.));
        trim_dividers(&mut road, 0);
        let paint = &road.lane_sections[0].center.as_ref().unwrap().road_marks;
        assert_eq!(paint.len(), 3);
        assert!(paint[1].type_name.is_none() && paint[1].type_width.is_none());
        assert!(paint[1].lines.is_empty());
        assert_eq!(paint[2].lines, paint[0].lines);
    }

    #[test]
    fn posts_clear_the_walking_band_on_both_sides() {
        let mut r = crate::straight_road(1, [0., 0.], [60., 0.], false).unwrap();
        let boards = [-1, 1].map(|side| SpeedBoard {
            station: 28.,
            validity: vec![],
            height_m: None,
            side,
            face: None,
            kph: Some(40.),
        });
        for (w, inset) in [
            (1.0, 1.16),
            (1.5, 1.34),
            (2., 1.84),
            (2.5, 0.65),
            (4., 0.65),
        ] {
            let section = &mut r.lane_sections[0];
            section.left[1].widths[0].a = w;
            section.right[1].widths[0].a = w;
            for (s, b) in section::speed_boards(&r, &boards)
                .unwrap()
                .iter()
                .zip(&boards)
            {
                assert!((s.t - f64::from(b.side) * (3.5 + inset)).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn signs_follow_the_curb_across_transition_cuts() {
        let mut r = crate::straight_road(1, [0., 0.], [350., 0.], false).unwrap();
        let lanes = &mut r.lane_sections[0].right;
        let mut second = lanes[0].clone();
        second.id = -2;
        second.tapers = vec![
            LaneTaper {
                tip: 60.,
                wide: 120.,
                mode: TaperMode::Shared,
            },
            LaneTaper {
                tip: 280.,
                wide: 220.,
                mode: TaperMode::Shared,
            },
        ];
        lanes[1].id = -3;
        lanes[1].widths[0].a = 3.;
        lanes.insert(1, second);
        let width = section::nominal_width(&lanes[0], 0.);
        let boards = [10., 90., 156., 250., 298.].map(|station| SpeedBoard {
            station,
            validity: vec![],
            height_m: None,
            side: -1,
            face: None,
            kph: Some(40.),
        });
        r.signals = section::speed_boards(&r, &boards).unwrap();
        for (i, (start, end, n)) in [
            (0., 60., 1.),
            (60., 120., 1.5),
            (120., 220., 2.),
            (220., 280., 1.5),
            (280., 350., 1.),
        ]
        .into_iter()
        .enumerate()
        {
            let part = segment(&r, i, start, end).unwrap();
            assert_eq!(part.signals.len(), 1);
            let sign = &part.signals[0];
            assert_eq!(sign.id, format!("{}:limit:0", part.id));
            assert_eq!(sign.s, boards[i].station - start);
            assert!((sign.t + width * n + 0.65).abs() < 1e-8);
        }
    }

    #[test]
    fn a_cut_keeps_a_single_lane_speed_board_above_the_kerb() {
        let mut r = crate::straight_road(1, [0., 0.], [90., 0.], false).unwrap();
        let side = &mut r.spec.lane_sections[0].right;
        let mut outside = side[0].clone();
        outside.id = -2;
        side[1].id = -3;
        side.insert(1, outside);
        let mut sign = SpeedBoard {
            station: 58.,
            side: -1,
            validity: vec![(-2, -2)],
            height_m: Some(4.15),
            kph: Some(20.),
            face: None,
        };
        r.signals = section::speed_boards(&r, std::slice::from_ref(&sign)).unwrap();
        assert_eq!(r.speed_boards(), vec![sign.clone()]);
        let part = segment(&r, 1, 40., 90.).unwrap();
        assert_eq!(part.signals.len(), 1);
        assert_eq!(part.signals[0].s, 18.);
        assert_eq!(part.signals[0].validity, [(-2, -2)]);
        assert_eq!(part.signals[0].z_offset, 4.15);
        sign.side = 1;
        assert!(section::speed_boards(&r, &[sign]).is_err());
    }
}
