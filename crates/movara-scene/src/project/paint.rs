//! Author boundary paint in source station space. Each record extends to
//! the next station. Physical cuts are generated separately during compilation.
use super::*;
use movara_core::road_layout::RoadMarkSpec as Mark;
pub(super) fn apply(
    road: &mut AuthoredRoad,
    lane: i32,
    change: &LayoutEdit,
) -> Result<Vec<Mark>, CoreError> {
    let length = road.length;
    let (marks, divider) = boundary(road, lane)?;
    let (start, end, pattern, color, width) = match change {
        LayoutEdit::RoadMarking {
            pattern,
            color,
            width,
            ..
        } => (0., length, pattern, color, *width),
        LayoutEdit::RoadMarkingRange {
            start,
            end,
            pattern,
            color,
            width,
            ..
        } => (*start, *end, pattern, color, *width),
        _ => unreachable!(),
    };
    if !matches!(
        pattern.as_str(),
        "solid" | "broken" | "solid solid" | "broken broken" | "solid broken" | "broken solid"
    ) || !matches!(color.as_str(), "white" | "yellow")
        || !(0.05..=0.5).contains(&width)
    {
        return Err(invalid(
            "Use solid, broken or double solid paint in white or yellow, 0.05 to 0.5 m wide",
        ));
    }
    if !(0. ..length).contains(&start) || !(start + 0.05..=length).contains(&end) {
        return Err(invalid("Choose two distinct stations inside the boundary"));
    }
    let mut mark = marks
        .first()
        .ok_or_else(|| invalid("Missing boundary style"))?
        .clone();
    mark.s_offset = start;
    mark.kind = pattern.clone();
    mark.color = color.clone();
    mark.width = width;
    // The first stripe is on the negative-t side. Lane ids increase with t.
    mark.lane_change = match (divider, pattern.as_str()) {
        (true, "broken" | "broken broken") => "both",
        (true, "broken solid") => "increase",
        (true, "solid broken") => "decrease",
        _ => "none",
    }
    .into();
    let original = std::mem::take(marks);
    marks.extend(original.iter().filter(|m| m.s_offset < start).cloned());
    marks.push(mark);
    if end < length {
        let mut after = original[original.partition_point(|m| m.s_offset <= end) - 1].clone();
        after.s_offset = end;
        marks.push(after);
        marks.extend(original.iter().filter(|m| m.s_offset > end).cloned());
    }
    coalesce(marks);
    Ok(original)
}
pub(super) fn coalesce(marks: &mut Vec<Mark>) {
    marks.dedup_by(|next, prev| {
        let mut style = next.clone();
        style.s_offset = prev.s_offset;
        style == *prev
    });
}

pub(super) fn boundary(
    road: &mut AuthoredRoad,
    lane: i32,
) -> Result<(&mut Vec<Mark>, bool), CoreError> {
    if !road.auto_junctions {
        return Err(invalid("Choose a boundary on a drawn road"));
    }
    let s = &mut road.spec.lane_sections[0];
    let side = if lane > 0 { &mut s.left } else { &mut s.right };
    let divider = lane != 0
        && (lane.unsigned_abs() as usize) < side.len() - usize::from(section::has_walk(side));
    let marks = &mut s
        .center
        .iter_mut()
        .chain(side)
        .find(|l| l.id == lane && (lane == 0 || l.lane_type == "driving"))
        .ok_or_else(|| invalid("Choose a centre line or driving lane boundary"))?
        .road_marks;
    Ok((marks, divider))
}
