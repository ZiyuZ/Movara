//! Cut cross sections at both ends of a taper. The curb moves independently
//! of the paths through the two outermost driving lanes.
use super::*;
use movara_core::road_layout::{LaneTaper, TaperMode};

pub(super) fn validate(road: &RoadSpec) -> Result<(), CoreError> {
    let section = &road.lane_sections[0];
    for side in [&section.left, &section.right] {
        for (i, l) in side.iter().enumerate() {
            let Some(t) = l.taper else { continue };
            if closed(road) || i == 0 || i + 2 != side.len() {
                return Err(invalid(
                    "Choose the outermost of at least two driving lanes on an open street",
                ));
            }
            let inner = &side[i - 1];
            if l.widths.len() != 1 {
                return Err(invalid(
                    "Use a constant width for the outer lane of a transition",
                ));
            }
            let (a, b) = (t.wide.min(t.tip), t.wide.max(t.tip));
            if !t.wide.is_finite()
                || !t.tip.is_finite()
                || a <= 0.
                || b >= road.length
                || b - a + 1e-7 < 2. * (l.widths[0].a + section::width_at(inner, t.wide))
            {
                return Err(invalid(
                    "Lengthen the transition and keep both ends inside the street",
                ));
            }
            let merging = (t.tip > t.wide) == (l.id < 0);
            if merging
                && t.mode != TaperMode::Shared
                && !inner
                    .road_marks
                    .first()
                    .is_some_and(|m| m.lane_change == "both")
            {
                return Err(invalid("Use a broken divider for an advance merge"));
            }
        }
    }
    Ok(())
}

pub(super) fn add_cuts(
    road: &RoadSpec,
    cuts: &mut Vec<Cut>,
    reserved: &mut Vec<(f64, f64)>,
) -> Result<(), CoreError> {
    let section = &road.lane_sections[0];
    let mut ranges = Vec::new();
    for t in section
        .left
        .iter()
        .chain(&section.right)
        .filter_map(|l| l.taper)
    {
        let range = (t.wide.min(t.tip), t.wide.max(t.tip));
        if ranges.contains(&range) {
            continue;
        }
        if ranges.iter().any(|&(a, b)| a < range.1 && b > range.0) {
            return Err(invalid(
                "Align the two transitions or keep their ranges separate",
            ));
        }
        if reserved.iter().any(|&(a, b)| a < range.1 && b > range.0)
            || road
                .objects
                .iter()
                .any(|w| w.s + w.width / 2. + 0.5 > range.0 && w.s - w.width / 2. - 0.5 < range.1)
        {
            return Err(invalid(
                "Keep transitions clear of junctions and crosswalks",
            ));
        }
        ranges.push(range);
        for at in [range.0, range.1] {
            cuts.push(Cut {
                at,
                visit: 0,
                setback: 0.,
                junction: None,
            });
            reserved.push((at, at));
        }
    }
    Ok(())
}

pub(super) fn shape(part: &mut RoadSpec, start: f64, end: f64) -> Result<(), CoreError> {
    let section = &mut part.lane_sections[0];
    for side in [&mut section.left, &mut section.right] {
        let Some(i) = side.len().checked_sub(2) else {
            continue;
        };
        let Some(t) = side[i].taper.take() else {
            continue;
        };
        let wide = t.wide;
        let tip = t.tip;
        let narrow = if wide < tip { start >= tip } else { end <= tip };
        if narrow {
            let outer = side.remove(i);
            side[i - 1].road_marks = outer.road_marks;
            side[i].id = outer.id;
        } else if start == wide.min(tip) && end == wide.max(tip) {
            let w = side[i].widths[0].a;
            let len = part.length;
            let (a, b) = if wide < tip { (w, 0.) } else { (0., w) };
            side[i].widths = vec![CubicPoly {
                s0: 0.,
                a,
                b: 0.,
                c: 3. * (b - a) / len.powi(2),
                d: -2. * (b - a) / len.powi(3),
            }];
            side[i].taper = Some(LaneTaper {
                wide: wide - start,
                tip: tip - start,
                mode: t.mode,
            });
            side[i - 1].road_marks.clear();
            match t.mode {
                TaperMode::Shared => {}
                TaperMode::Inner => side[i].lane_type = "taper".into(),
                TaperMode::Outer => side[i - 1].lane_type = "taper".into(),
            }
        } else if (tip > wide) == (side[i].id < 0)
            && t.mode != TaperMode::Shared
            && (start == wide || end == wide)
            && part.length < 20.
        {
            return Err(invalid(
                "Leave at least 20 m before the transition for lane changes",
            ));
        }
    }
    Ok(())
}

// Each end declares its through paths. At a shared merge the two wide
// lanes both target the same narrow lane. The reverse direction fans out.
pub(super) fn link(roads: &mut [RoadSpec], index: usize) {
    let (before, after) = roads.split_at_mut(index);
    let a = before.last_mut().unwrap();
    let b = &mut after[0];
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
    let a = &mut a.lane_sections[0];
    let b = &mut b.lane_sections[0];
    for (x, y) in [(&mut a.left, &mut b.left), (&mut a.right, &mut b.right)] {
        let target = |i: usize, len: usize, other: &[movara_core::road_layout::LaneSpec]| {
            let j = if i + 1 == len {
                other.len() - 1
            } else if len < other.len() && i + 2 == len && other[i].lane_type == "taper" {
                i + 1
            } else {
                i.min(other.len() - 2)
            };
            other[j].id
        };
        for i in 0..x.len() {
            x[i].successor_id = Some(target(i, x.len(), y));
        }
        for i in 0..y.len() {
            y[i].predecessor_id = Some(target(i, y.len(), x));
        }
    }
}
