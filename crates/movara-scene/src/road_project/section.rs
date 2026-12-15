//! Road-relative width controls and pedestrian crossings for local streets.
use super::*;
use movara_core::RoadObjectSpec;

pub(crate) fn widths(points: &[[f64; 2]], length: f64) -> Result<Vec<CubicPoly>, CoreError> {
    if points.first().is_none_or(|p| p[0] != 0.)
        || points
            .iter()
            .any(|[s, w]| !s.is_finite() || *s > length || !(1.0..=12.0).contains(w))
        || points.windows(2).any(|p| p[1][0] - p[0][0] < 0.1)
    {
        return Err(invalid(
            "Start widths at 0 m, space stations at least 0.1 m apart within the street and use widths of 1 to 12 m",
        ));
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

pub(crate) fn auto(road: &RoadSpec) -> Option<&RoadObjectSpec> {
    road.objects
        .first()
        .filter(|o| o.id == format!("walk-{}", road.id))
}
pub(crate) fn manual(road: &RoadSpec) -> &[RoadObjectSpec] {
    &road.objects[usize::from(auto(road).is_some())..]
}
pub(crate) fn set_crossings(
    road: &mut RoadSpec,
    auto_width: Option<f64>,
    points: &[[f64; 2]],
) -> Result<(), CoreError> {
    let template = street_crossing(road.id.parse().map_err(invalid)?, road.length, true).remove(0);
    let mut walks = vec![];
    if let Some(width) = auto_width {
        walks.push(RoadObjectSpec {
            width,
            ..template.clone()
        });
    }
    for (i, &[s, width]) in points.iter().enumerate() {
        walks.push(RoadObjectSpec {
            id: format!("crossing-{}-{i}", road.id),
            s,
            width,
            ..template.clone()
        });
    }
    if walks
        .iter()
        .any(|w| !w.s.is_finite() || !(0.5..=12.).contains(&w.width))
    {
        return Err(invalid("Use a crosswalk width of 0.5 to 12 m"));
    }
    road.objects = walks;
    Ok(())
}
pub(crate) fn manual_points(road: &RoadSpec) -> Vec<[f64; 2]> {
    manual(road).iter().map(|w| [w.s, w.width]).collect()
}

// Authored axes have one outer sidewalk on each side.
pub(crate) fn counts(road: &RoadSpec) -> [usize; 2] {
    let s = &road.lane_sections[0];
    [s.right.len() - 1, s.left.len() - 1]
}

pub(crate) fn width_at(lane: &LaneSpec, s: f64) -> f64 {
    let polys = &lane.widths;
    polys[polys.partition_point(|p| p.s0 <= s) - 1].eval(s)
}

pub(crate) fn carriageway(lanes: &[LaneSpec], s: f64) -> f64 {
    lanes
        .iter()
        .filter(|l| l.lane_type == "driving")
        .map(|l| width_at(l, s))
        .sum()
}

pub(crate) fn widest_side(road: &RoadSpec, s: f64) -> f64 {
    let section = &road.lane_sections[0];
    carriageway(&section.left, s).max(carriageway(&section.right, s))
}

pub(crate) fn profile(road: &RoadSpec, at: f64) -> [Vec<f64>; 2] {
    let section = &road.lane_sections[0];
    [&section.right, &section.left].map(|side| {
        side.iter()
            .filter(|l| l.lane_type == "driving")
            .map(|l| width_at(l, at))
            .collect()
    })
}

// Only used to initialise a new continuation or a generated bend.
pub(crate) fn initialise(road: &mut RoadSpec, profile: [Vec<f64>; 2]) {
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

pub(crate) fn bend_radius(road: &RoadSpec, s: f64) -> f64 {
    6.5 + widest_side(road, s)
}

pub(crate) fn resize(road: &mut RoadSpec, [forward, reverse]: [usize; 2]) {
    let s = &mut road.lane_sections[0];
    for (lanes, n, sign) in [(&mut s.right, forward, -1), (&mut s.left, reverse, 1)] {
        let mut path = lanes.pop().unwrap();
        lanes.truncate(n);
        for i in lanes.len()..n {
            lanes.push(lane(sign * (i + 1) as i32, i + 1 == n));
        }
        for (i, l) in lanes.iter_mut().enumerate() {
            l.road_marks = lane(l.id, i + 1 == n).road_marks;
        }
        path.id = sign * (n + 1) as i32;
        lanes.push(path);
    }
}

pub(crate) fn span(road: &RoadSpec) -> f64 {
    let s = &road.lane_sections[0];
    [&s.left, &s.right]
        .into_iter()
        .map(|side| {
            side.iter()
                .map(|lane| lane.widths.iter().map(|p| p.a).fold(0., f64::max))
                .sum::<f64>()
        })
        .fold(0., f64::max)
}

pub(crate) fn finish_walks(part: &mut RoadSpec) -> Result<(), CoreError> {
    part.objects.sort_by(|a, b| a.s.total_cmp(&b.s));
    let mut edge = 0.;
    for walk in part
        .objects
        .iter_mut()
        .filter(|w| w.object_type == "crosswalk")
    {
        if walk.s - walk.width / 2. < edge - 1e-7 || walk.s + walk.width / 2. > part.length + 1e-7 {
            return Err(invalid(
                "Move crosswalks apart and keep them inside the street",
            ));
        }
        edge = walk.s + walk.width / 2. + 1.;
        let section = &part.lane_sections[0];
        let left = carriageway(&section.left, walk.s);
        let right = carriageway(&section.right, walk.s);
        walk.length = left + right;
        walk.t = (left - right) / 2.;
    }
    Ok(())
}
