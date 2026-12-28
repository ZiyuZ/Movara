//! Author changes in the number of lanes along one continuous reference line.
//! The compiler alone assigns physical IDs to individual wedges and flats.
use super::*;
use movara_core::road_layout::TaperMode;
pub(in crate::project) fn change_count(
    road: &mut AuthoredRoad,
    sign: i32,
    range: [f64; 2],
    to: usize,
    mode: TaperMode,
) -> Result<(), CoreError> {
    if !open(road) || !matches!(sign, -1 | 1) || !(1..=crate::MAX_DRIVING_LANES).contains(&to) {
        return Err(invalid(
            "Choose an open road and one to eight lanes on an existing side",
        ));
    }
    let [start, end] = range;
    let side = usize::from(sign > 0);
    if !range.iter().all(|s| (0.0..=road.length).contains(s)) || start == end {
        return Err(invalid("Choose two distinct points on the road"));
    }
    let from = section::profile(road, start)[side].len();
    let stages = from.abs_diff(to);
    if from == 0 || stages == 0 {
        return Err(invalid("Choose a different lane count on an existing side"));
    }
    let lanes = &road.lane_sections[0];
    let lanes = if sign > 0 { &lanes.left } else { &lanes.right };
    if lanes
        .iter()
        .flat_map(|l| &l.tapers)
        .any(|t| t.tip.min(t.wide) < start.max(end) && t.tip.max(t.wide) > start.min(end))
    {
        return Err(invalid(
            "Pick a constant lane count between existing transitions",
        ));
    }
    let mut counts = section::counts(road);
    counts[side] = counts[side].max(to);
    section::resize(road, counts);
    let lanes = &mut road.lane_sections[0];
    let lanes = if sign > 0 {
        &mut lanes.left
    } else {
        &mut lanes.right
    };
    // Validation uses the width at each wide end. A bus bay elsewhere on
    // this road must not constrain the length of this transition.
    section::append_tapers(lanes, [from, to], range, stages, mode);
    Ok(())
}
