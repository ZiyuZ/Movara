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

pub(crate) fn span(road: &RoadSpec) -> f64 {
    let section = &road.lane_sections[0];
    section
        .left
        .iter()
        .chain(&section.right)
        .flat_map(|l| &l.widths)
        .map(|p| p.a)
        .fold(WIDTH, f64::max)
        + 2.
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
        let width = |lanes: &[movara_core::road_layout::LaneSpec]| {
            let polys = &lanes[0].widths;
            polys[polys.partition_point(|p| p.s0 <= walk.s) - 1].eval(walk.s)
        };
        let left = width(&section.left);
        let right = width(&section.right);
        walk.length = left + right;
        walk.t = (left - right) / 2.;
    }
    Ok(())
}
