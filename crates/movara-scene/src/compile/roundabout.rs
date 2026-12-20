//! An anticlockwise one-way road with a seam between two approaches.
use super::*;
use movara_core::PlanGeometryKind;
use std::f64::consts::{FRAC_PI_2, PI};
pub(crate) fn dimensions(radius: f64, width: Option<f64>) -> Result<(), CoreError> {
    if !(10.0..=500.).contains(&radius) || width.is_some_and(|w| !(2.5..=8.).contains(&w)) {
        return Err(invalid(
            "Use an island radius of 10–500 m and a lane width of 2.5–8 m",
        ));
    }
    Ok(())
}

// A pasted count expands into lane records, sampled surfaces and junction
// movements. Bound that allocation before constructing the section.
pub(crate) fn check_counts([forward, reverse]: [usize; 2]) -> Result<(), CoreError> {
    if forward == 0 || reverse != 0 {
        return Err(invalid(
            "A circular road needs at least one circulating lane and no opposing lanes",
        ));
    }
    if forward > 256 {
        return Err(invalid(
            "Too many lanes to generate a circular road in one operation",
        ));
    }
    Ok(())
}

pub(crate) fn validate(r: &AuthoredRoad) -> Result<(), CoreError> {
    check_counts(section::counts(r))?;
    if r.geometries.len() != 4
        || !r.control_points.is_empty()
        || r.junction_crosswalk_width.is_some()
        || !r.objects.is_empty()
        || r.lane_sections[0]
            .right
            .iter()
            .filter(|l| l.lane_type == "driving")
            .any(|l| l.widths.len() != 1 || !(2.5..=8.).contains(&l.widths[0].a))
        || section::has_taper(r)
        || r.elevations
            .iter()
            .any(|p| p.a != 0. || p.b != 0. || p.c != 0. || p.d != 0.)
    {
        return Err(invalid(
            "Keep the circular road level with continuous lanes and place crossings on the approaches",
        ));
    }
    let radius = r.length / (2. * PI);
    dimensions(radius, None)?;
    if !r.geometries.iter().all(|g|matches!(g.kind,PlanGeometryKind::Arc{curvature} if (curvature*radius-1.).abs()<1e-9 && (g.length/radius-FRAC_PI_2).abs()<1e-9)){
        return Err(invalid("Use the island radius to edit the roundabout"));
    }
    Ok(())
}

/// Share the available arc between neighbouring returns. Explicit settings
/// bypass this fit and are checked against the same geometric limits.
pub(crate) fn clearance(
    length: f64,
    entries: &[f64],
    station: f64,
    side: i32,
    angle: f64,
    edge: f64,
    requested: f64,
) -> f64 {
    let radius = length / (2. * PI);
    let gap = entries
        .iter()
        .filter(|&&s| s != station)
        .map(|&s| ((s - station) * f64::from(side)).rem_euclid(length))
        .fold(length, f64::min);
    let limit = (gap * 0.5 - 1.).min(radius * angle * 0.4 - 1e-5);
    requested.min(((limit - edge) * (angle * 0.5).tan()).max(2.))
}
