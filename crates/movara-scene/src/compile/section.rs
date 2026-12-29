//! Road-relative width controls and pedestrian crossings for local roads.
mod transitions;
use super::*;
pub(crate) use transitions::{
    append_tapers, blend_width, slice_tapers, transition, walk_transition,
};
pub(crate) fn oriented_profile(
    road: &AuthoredRoad,
    at: f64,
    flip: bool,
) -> ([Vec<f64>; 2], [f64; 2]) {
    let mut lanes = profile(road, at);
    let mut walks = sidewalks(road, at);
    if flip {
        lanes.reverse();
        walks.reverse();
    }
    (lanes, walks)
}

pub(crate) fn widths(
    kind: &str,
    points: &[[f64; 2]],
    length: f64,
) -> Result<Vec<CubicPoly>, CoreError> {
    // A paved verge can be narrower than a usable travel lane and run
    // out at a fork. Keep the minimum on all traversable lanes and walks.
    let minimum = if matches!(kind, "border" | "shoulder") {
        0.
    } else {
        1.
    };
    if points.first().is_none_or(|p| p[0] != 0.)
        || points
            .iter()
            .any(|[s, w]| !s.is_finite() || *s > length || !(minimum..=12.0).contains(w))
        || points.windows(2).any(|p| p[1][0] - p[0][0] < 0.1)
    {
        return Err(invalid(format!(
            "Start widths at 0 m, space stations at least 0.1 m apart within the road and use widths of {minimum} to 12 m"
        )));
    }
    // Hermite interpolation with zero slope at each control. Repeating a width
    // keeps a stretch constant. After the final control the width stays fixed.
    Ok(points
        .iter()
        .enumerate()
        .map(|(i, &[s0, a])| {
            let [end, w] = points.get(i + 1).copied().unwrap_or([s0 + 1., a]);
            let span = end - s0;
            CubicPoly {
                s0,
                a,
                b: 0.,
                c: 3. * (w - a) / span.powi(2),
                d: -2. * (w - a) / span.powi(3),
            }
        })
        .collect())
}

pub(crate) fn controls(polys: &[CubicPoly]) -> Vec<[f64; 2]> {
    polys.iter().map(|p| [p.s0, p.a]).collect()
}

pub(crate) fn set_crossings(
    road: &mut AuthoredRoad,
    auto_width: Option<f64>,
    points: &[[f64; 2]],
) -> Result<(), CoreError> {
    let mut walks: Vec<_> = points
        .iter()
        .enumerate()
        .map(|(i, &[s, width])| road_crossing(format!("crossing-{}-{i}", road.id), s, width))
        .collect();
    if auto_width.is_some_and(|width| !(0.5..=12.).contains(&width))
        || walks
            .iter()
            .any(|w| !w.s.is_finite() || !(0.5..=12.).contains(&w.width))
    {
        return Err(invalid("Use a crosswalk width of 0.5 to 12 m"));
    }
    let mut spans: Vec<_> = points
        .iter()
        .map(|[s, w]| (s - w / 2., s + w / 2.))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    if spans.windows(2).any(|p| p[0].1 > p[1].0) {
        return Err(invalid("Separate overlapping crosswalks"));
    }
    // The standard editor specifies full-width crossings only. Keep
    // explicitly lane-scoped crossings through nearby edits and undo.
    walks.extend(
        road.objects
            .iter()
            .filter(|w| !w.details.validity.is_empty())
            .cloned(),
    );
    road.junction_crosswalk_width = auto_width;
    road.objects = walks;
    Ok(())
}
pub(crate) fn manual_points(road: &AuthoredRoad) -> Vec<[f64; 2]> {
    road.objects
        .iter()
        .filter(|w| w.details.validity.is_empty())
        .map(|w| [w.s, w.width])
        .collect()
}

// Imported cross sections can include shoulders or omit either sidewalk.
pub(crate) fn counts(road: &AuthoredRoad) -> [usize; 2] {
    let s = &road.lane_sections[0];
    [&s.right, &s.left].map(|side| {
        side.iter()
            .filter(|l| matches!(l.lane_type.as_str(), "driving" | "taper"))
            .count()
    })
}

pub(crate) fn has_taper(road: &AuthoredRoad) -> bool {
    let s = &road.lane_sections[0];
    s.left
        .iter()
        .chain(&s.right)
        .any(|l| l.taper.is_some() || !l.tapers.is_empty())
}

pub(crate) fn nominal_width(lane: &AuthoredLane, s: f64) -> f64 {
    let polys = &lane.widths;
    polys[polys.partition_point(|p| p.s0 <= s) - 1].eval(s)
}

pub(crate) fn width_at(lane: &AuthoredLane, s: f64) -> f64 {
    nominal_width(lane, s) * width_factor(lane, s)
}

pub(crate) fn width_factor(lane: &AuthoredLane, s: f64) -> f64 {
    // Between alternating transitions either neighbour gives the same width.
    let i = lane.tapers.partition_point(|t| t.wide.max(t.tip) < s);
    if let Some(t) = lane.tapers.get(i).or_else(|| lane.tapers.last()) {
        let u = ((s - t.tip) / (t.wide - t.tip)).clamp(0., 1.);
        return u * u * (3. - 2. * u);
    }
    1.
}

pub(crate) fn carriageway(lanes: &[AuthoredLane], s: f64) -> f64 {
    lanes
        .iter()
        .filter(|l| {
            matches!(
                l.lane_type.as_str(),
                "driving" | "border" | "biking" | "shoulder"
            )
        })
        .map(|l| width_at(l, s))
        .sum()
}

pub(crate) fn post_inset(lanes: &[AuthoredLane], s: f64, desired: f64) -> f64 {
    // Keep the middle of a narrow sidewalk clear. A post 75 cm from
    // the kerb would sit exactly on a 1.5 m walkway's centreline.
    lanes
        .last()
        .filter(|l| l.lane_type == "sidewalk")
        .map_or(desired, |l| {
            let w = width_at(l, s);
            if w < 1.5 {
                // A narrow verge cannot accommodate a post and a walking
                // band. Place the post immediately beyond its outer edge.
                w + 0.16
            } else if w < 2.25 {
                w - 0.16
            } else {
                (w * 0.5 - 0.6).min(desired)
            }
        })
}

// Both arrays use the same order as counts: right (forward), left (reverse).
pub(crate) fn has_walk(side: &[AuthoredLane]) -> bool {
    side.last().is_some_and(|l| l.lane_type == "sidewalk")
}

pub(crate) fn remove_outer(side: &mut Vec<AuthoredLane>, i: usize) {
    let outer = side.remove(i);
    side[i - 1].road_marks = outer.spec.road_marks;
    for lane in &mut side[i..] {
        lane.id -= lane.id.signum();
    }
}

pub(crate) fn set_walk(side: &mut Vec<AuthoredLane>, sign: i32, enabled: bool) {
    match (has_walk(side), enabled) {
        (true, false) => {
            side.pop();
        }
        (false, true) => {
            let mut path = lane(sign * (side.len() as i32 + 1), true);
            path.lane_type = "sidewalk".into();
            path.widths[0].a = 2.;
            path.road_marks.clear();
            side.push(path);
        }
        _ => {}
    }
}

pub(crate) fn sidewalks(road: &AuthoredRoad, at: f64) -> [f64; 2] {
    let s = &road.lane_sections[index_at(road, at)];
    let at = at - s.s;
    [&s.right, &s.left].map(|side| {
        side.last()
            .filter(|l| l.lane_type == "sidewalk")
            .map_or(0., |l| width_at(l, at))
    })
}

pub(crate) fn index_at(road: &AuthoredRoad, s: f64) -> usize {
    road.lane_sections
        .partition_point(|c| c.s <= s)
        .saturating_sub(1)
}

pub(crate) fn clearance_span(road: &AuthoredRoad, s: f64) -> f64 {
    let [right, left] = clearance_sides(road, s);
    right.max(left)
}

/// Distances from the road axis, in order of negative then positive lateral offset.
pub(crate) fn clearance_sides(road: &AuthoredRoad, s: f64) -> [f64; 2] {
    let section = &road.lane_sections[index_at(road, s)];
    let s = s - section.s;
    // Existing clearance includes a standard two-metre walk. Reserve any
    // additional width so the inside edge can follow the corner.
    let reach = |side: &[AuthoredLane]| {
        side.iter()
            .map(|l| {
                let width = width_at(l, s);
                if l.lane_type == "sidewalk" {
                    (width - 2.).max(0.)
                } else {
                    width
                }
            })
            .sum::<f64>()
    };
    [reach(&section.right), reach(&section.left)]
}

pub(crate) fn profile(road: &AuthoredRoad, at: f64) -> [Vec<f64>; 2] {
    let section = &road.lane_sections[0];
    [&section.right, &section.left].map(|side| {
        side.iter()
            .filter(|l| matches!(l.lane_type.as_str(), "driving" | "taper"))
            .map(|l| width_at(l, at))
            .filter(|w| *w > 0.)
            .collect()
    })
}

// Only used to initialise a new continuation or a generated bend.
pub(crate) fn initialise(road: &mut AuthoredRoad, profile: [Vec<f64>; 2]) {
    resize(road, [profile[0].len(), profile[1].len()]);
    let section = &mut road.lane_sections[0];
    for (lanes, widths) in [&mut section.right, &mut section.left]
        .into_iter()
        .zip(profile)
    {
        for (l, w) in lanes.iter_mut().zip(widths) {
            l.widths[0].a = w;
        }
    }
}

pub(crate) fn bend_radius(road: &AuthoredRoad, s: f64) -> f64 {
    6.5 + clearance_span(road, s)
}

pub(crate) fn resize(road: &mut AuthoredRoad, [forward, reverse]: [usize; 2]) {
    let was_one_way = counts(road).contains(&0);
    let one_way = forward == 0 || reverse == 0;
    let s = &mut road.lane_sections[0];
    // Lane zero becomes a curb when the opposite direction disappears.
    // Retain custom paint, including non-standard widths and line patterns.
    if was_one_way != one_way
        && let Some(center) = s.center.as_mut()
    {
        let default_marks = |curb| lane(if curb { 1 } else { 0 }, true).spec.road_marks;
        if center.road_marks == default_marks(was_one_way) {
            center.road_marks = default_marks(one_way);
        }
    }
    for (lanes, n, sign) in [(&mut s.right, forward, -1), (&mut s.left, reverse, 1)] {
        let motors = lanes.partition_point(|l| l.lane_type == "driving");
        if motors == n {
            continue;
        }
        let outer = lanes.split_off(motors);
        // Preserve the curb marking when the outside lane moves. Dividers
        // that remain between the same lanes keep their explicit styles.
        let marks = lanes.last_mut().map(|l| std::mem::take(&mut l.road_marks));
        let old = lanes.len();
        lanes.truncate(n);
        for i in lanes.len()..n {
            lanes.push(lane(sign * (i + 1) as i32, i + 1 == n));
        }
        if old > 0 && old < n {
            let former = &mut lanes[old - 1];
            former.road_marks = lane(former.id, false).spec.road_marks;
        }
        if let (Some(curb), Some(marks)) = (lanes.last_mut(), marks) {
            curb.road_marks = marks;
        }
        for mut lane in outer {
            lane.id = sign * (lanes.len() + 1) as i32;
            // Preserve physical widths on resize. An automatic edge can
            // carry riders only beside a lane travelling in that direction.
            if lane.automatic_shoulder() {
                let cycle = n > 0 && lane.widths.first().is_some_and(|w| w.a >= 1.);
                lane.lane_type = if cycle { "biking" } else { "shoulder" }.into();
            }
            lanes.push(lane);
        }
    }
}

// Join two pieces without overwriting either authored width. Only borrow
// flat intervals next to the seam, keeping nearby width controls intact.
pub(crate) fn blend_join(
    a: &mut AuthoredRoad,
    a_start: bool,
    b: &mut AuthoredRoad,
    b_start: bool,
) -> Result<(), CoreError> {
    fn oriented(r: &mut AuthoredRoad, reverse: bool) -> [&mut Vec<AuthoredLane>; 2] {
        let s = &mut r.lane_sections[0];
        if reverse {
            [&mut s.left, &mut s.right]
        } else {
            [&mut s.right, &mut s.left]
        }
    }
    let (la, lb) = (a.length, b.length);
    for (left, right) in oriented(a, a_start).into_iter().zip(oriented(b, !b_start)) {
        // At a terminal tip the disappearing lane has no cross-section.
        // Match the adjacent sidewalk to the sidewalk on the next road.
        let active = |at: f64| move |l: &&mut AuthoredLane| width_at(l, at) > 0.;
        let x_lanes = left
            .iter_mut()
            .filter(active(if a_start { 0. } else { la }));
        let y_lanes = right
            .iter_mut()
            .filter(active(if b_start { 0. } else { lb }));
        for (x, y) in x_lanes.zip(y_lanes) {
            let u = width_at(x, if a_start { 0. } else { la });
            let v = width_at(y, if b_start { 0. } else { lb });
            if (u - v).abs() < 1e-7 {
                continue;
            }
            let distance = (3. * (u - v).abs()).max(3.);
            let available = |lane: &AuthoredLane, len: f64, front: bool| {
                let w = &lane.widths;
                let free = if front {
                    if w[0].c != 0. || w[0].d != 0. {
                        0.
                    } else {
                        w.get(1).map_or(len, |p| p.s0)
                    }
                } else {
                    len - w.last().unwrap().s0
                };
                let d = distance.min(free * 0.45);
                if d < 0.1 { 0. } else { d }
            };
            let dx = available(x, la, a_start);
            let dy = available(y, lb, b_start);
            if dx + dy == 0. {
                return Err(invalid(
                    "Leave a flat width interval at one end of the join",
                ));
            }
            let shared = u + (v - u) * (dx / (dx + dy));
            for (l, len, front, d, w) in [(x, la, a_start, dx, u), (y, lb, b_start, dy, v)] {
                if d == 0. {
                    continue;
                }
                let mut pts = controls(&l.widths);
                if front {
                    pts[0][1] = shared;
                    pts.insert(1, [d, w]);
                } else {
                    pts.extend([[len - d, w], [len, shared]]);
                }
                l.widths = widths(&l.lane_type, &pts, len)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn span(road: &AuthoredRoad) -> f64 {
    road.lane_sections
        .iter()
        .flat_map(|s| [&s.left, &s.right])
        .map(|side| {
            side.iter()
                .map(|lane| lane.widths.iter().map(|p| p.a).fold(0., f64::max))
                .sum::<f64>()
        })
        .fold(0., f64::max)
}

pub(crate) fn finish_walks(part: &mut AuthoredRoad) -> Result<(), CoreError> {
    part.objects.sort_by(|a, b| a.s.total_cmp(&b.s));
    let mut edge = 0.;
    for walk in part
        .spec
        .objects
        .iter_mut()
        .filter(|w| w.object_type == "crosswalk")
    {
        if walk.s - walk.width / 2. < edge - 1e-7
            || walk.s + walk.width / 2. > part.spec.length + 1e-7
        {
            return Err(invalid(
                "Move crosswalks apart and keep them inside the road",
            ));
        }
        walk.crossing_owner
            .get_or_insert(movara_core::road_layout::CrossingOwner::Midblock);
        edge = walk.s + walk.width / 2. + 1.;
        let section = &part.spec.lane_sections[0];
        if !walk.details.validity.is_empty() {
            // OpenDRIVE object validity identifies one contiguous range
            // from the island edge through the outermost travel lane.
            let &[(from, to)] = walk.details.validity.as_slice() else {
                return Err(invalid(
                    "Choose one contiguous lane range for a refuge crossing",
                ));
            };
            let side = if from > 0 {
                &section.left
            } else {
                &section.right
            };
            let inside = from.unsigned_abs().min(to.unsigned_abs()) as usize;
            let outside = from.unsigned_abs().max(to.unsigned_abs()) as usize;
            if from > to
                || from.signum() != to.signum()
                || inside < 2
                || outside >= side.len()
                || side[outside].lane_type != "sidewalk"
                || side[inside - 1..outside].iter().any(|l| {
                    !matches!(
                        l.lane_type.as_str(),
                        "driving" | "biking" | "border" | "shoulder"
                    )
                })
            {
                return Err(invalid("Extend the refuge crossing to the outer sidewalk"));
            }
            let edge = carriageway(&side[..inside - 1], walk.s);
            walk.length = carriageway(&side[inside - 1..outside], walk.s);
            walk.t = f64::from(from.signum()) * (edge + walk.length / 2.);
            walk.crossing_owner = Some(movara_core::road_layout::CrossingOwner::Refuge);
            continue;
        }
        let left = carriageway(&section.left, walk.s);
        let right = carriageway(&section.right, walk.s);
        walk.length = left + right;
        walk.t = (left - right) / 2.;
    }
    Ok(())
}

/// Generated signs use the generic catalogue on roads tagged outside Germany.
/// Keep the original country on legacy projects without a road type.
pub(crate) fn sign_catalogue(road: &AuthoredRoad, s: f64) -> &'static str {
    match road
        .types
        .iter()
        .rev()
        .find(|t| t.s <= s)
        .and_then(|t| t.country.as_deref())
    {
        None | Some("" | "DE" | "DEU") => "DE",
        _ => "OpenDRIVE",
    }
}

/// Regenerate the lateral position against the actual cross section after every cut.
pub(crate) fn speed_boards(
    road: &AuthoredRoad,
    boards: &[crate::model::SpeedBoard],
) -> Result<Vec<movara_core::road_layout::SignalSpec>, CoreError> {
    let mut order = boards.to_vec();
    order.sort_by(|a, b| {
        a.side
            .cmp(&b.side)
            .then_with(|| a.station.total_cmp(&b.station))
    });
    if order
        .windows(2)
        .any(|p| p[0].side == p[1].side && p[1].station - p[0].station < 1.)
    {
        return Err(invalid("Space signs on the same side at least 1 m apart"));
    }
    boards
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let s = b.station;
            if !(0. ..=road.length).contains(&s)
                || !matches!(b.side, -1 | 1)
                || b.kph.is_some_and(|v| !(5. ..=160.).contains(&v))
            {
                return Err(invalid("Check sign station, side and speed (5–160 km/h)"));
            }
            let section = road
                .lane_sections
                .first()
                .ok_or_else(|| invalid("Missing lane section"))?;
            let lanes = if b.side > 0 {
                &section.left
            } else {
                &section.right
            };
            if !lanes
                .iter()
                .any(|l| l.lane_type == "driving" && width_at(l, s) > 0.1)
            {
                return Err(invalid("Place speed signs beside an active carriageway"));
            }
            if b.height_m.is_some_and(|h| !h.is_finite() || h <= 0.) {
                return Err(invalid("Choose a positive sign height"));
            }
            for &(from, to) in &b.validity {
                if from > to
                    || [from, to]
                        .iter()
                        .any(|&id| !lanes.iter().any(|l| l.id == id && width_at(l, s) > 0.1))
                {
                    return Err(invalid(
                        "Sign lane range must be on the selected carriageway",
                    ));
                }
            }
            let (name, code) = if let Some(face) = b.face {
                if b.kph.is_some() {
                    return Err(invalid("Only speed signs accept a speed"));
                }
                ("Traffic sign", face.code())
            } else if b.kph.is_some() {
                ("Speed limit", "274")
            } else {
                ("End speed limit", "278")
            };
            Ok(movara_core::road_layout::SignalSpec {
                details: Default::default(),
                dependencies: vec![],
                temporary: false,
                invalidated: false,
                approach: None,
                stop_line: false,
                id: format!("{}:limit:{i}", road.id),
                name: name.into(),
                s,
                t: f64::from(b.side) * (carriageway(lanes, s) + post_inset(lanes, s, 0.65)),
                z_offset: b.height_m.unwrap_or_default(),
                h_offset: 0.,
                orientation: if b.side > 0 { "-" } else { "+" }.into(),
                dynamic: false,
                signal_type: code.into(),
                country: sign_catalogue(road, s).into(),
                subtype: String::new(),
                value: b.kph,
                unit: b.kph.map(|_| "km/h".into()),
                validity: b.validity.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod crossing_tests {
    use super::*;
    use movara_core::road_layout::CrossingOwner;

    #[test]
    fn refuge_follows_the_selected_side_and_survives_full_crossing_edits() {
        for sign in [-1, 1] {
            let mut road = construction::straight_road(1, [0., 0.], [100., 0.], true).unwrap();
            let section = &mut road.lane_sections[0];
            let side = if sign > 0 {
                &mut section.left
            } else {
                &mut section.right
            };
            set_walk(side, sign, false);
            side.push(lane(sign * 2, false));
            side.push(lane(sign * 3, true));
            set_walk(side, sign, true);
            let mut zebra = road_crossing("island".into(), 63., 4.);
            zebra
                .details
                .validity
                .push(if sign > 0 { (2, 3) } else { (-3, -2) });
            road.objects.push(zebra);
            for manual in [&[[23., 5.]][..], &[]] {
                set_crossings(&mut road, None, manual).unwrap();
                finish_walks(&mut road).unwrap();
                assert_eq!(manual_points(&road), manual);
                let crossing = road.objects.last().unwrap();
                assert_eq!(crossing.crossing_owner, Some(CrossingOwner::Refuge));
                assert_eq!(crossing.t, f64::from(sign) * 7.);
                assert_eq!(crossing.length, 7.);
            }
            for invalid_range in [(1, 2), (2, 2), (-1, 2), (2, 9999), (3, 2)] {
                road.objects[0].details.validity[0] = invalid_range;
                assert!(finish_walks(&mut road).is_err());
            }
        }
    }
}
