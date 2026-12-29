//! Lane numbers are local to a cross section. For example, a median
//! starting at zero width moves the first through lane from -1 to -2.
use crate::{AuthoredRoad, CoreError, invalid};

pub(crate) type LanePairs = Vec<(i32, i32)>;

pub(crate) fn peer(ids: &[(i32, i32)], reverse: bool, id: i32) -> Option<i32> {
    ids.iter().find_map(|&(u, v)| {
        let (src, dst) = if reverse { (v, u) } else { (u, v) };
        (src == id).then_some(dst)
    })
}

pub(crate) fn pairs(
    from: &AuthoredRoad,
    start: bool,
    to: &AuthoredRoad,
    at_start: bool,
    optional_walk: bool,
) -> Result<LanePairs, CoreError> {
    let end = |r: &AuthoredRoad, first: bool| {
        if first {
            (0, 0.)
        } else {
            (r.lane_sections.len() - 1, r.length)
        }
    };
    let (i, s) = end(from, start);
    let (j, t) = end(to, at_start);
    let a = &from.lane_sections[i];
    let b = &to.lane_sections[j];
    let mismatch = || {
        invalid(format!(
            "Align the lane centres, widths and heading between roads {} and {}",
            from.id, to.id
        ))
    };
    let tapers = |kind: &str, width: f64| {
        matches!(kind, "border" | "shoulder" | "median") && width.abs() < 1e-6
    };
    let mut pairs = Vec::new();
    for left in [true, false] {
        let source = if left { &a.left } else { &a.right };
        let target = if left ^ (start == at_start) {
            &b.left
        } else {
            &b.right
        };
        // Compare from the median outward. Storage order may differ for
        // the positive-id lanes of an imported OpenDRIVE lane section.
        let mut incoming = source.iter().collect::<Vec<_>>();
        let mut outgoing = target.iter().collect::<Vec<_>>();
        incoming.sort_by_key(|l| l.id.unsigned_abs());
        outgoing.sort_by_key(|l| l.id.unsigned_abs());
        let mut available = Vec::new();
        for other in outgoing {
            let v = to.eval_lane_center(j, other.id, t)?;
            if !tapers(&other.lane_type, v.width) {
                available.push((other, v));
            }
        }
        let mut next = available.into_iter().peekable();
        for lane in incoming {
            let u = from.eval_lane_center(i, lane.id, s)?;
            if tapers(&lane.lane_type, u.width) {
                continue;
            }
            if optional_walk
                && lane.lane_type == "sidewalk"
                && !next
                    .peek()
                    .is_some_and(|(other, _)| other.lane_type == "sidewalk")
            {
                continue;
            }
            let Some((other, v)) = next.next() else {
                return Err(mismatch());
            };
            if lane.lane_type != other.lane_type {
                return Err(invalid(
                    "Match the driving lanes and cycle tracks at the imported endpoint",
                ));
            }
            let gap = (u.position.x - v.position.x)
                .hypot(u.position.y - v.position.y)
                .hypot(u.position.z - v.position.z);
            if gap > 0.02
                || (u.width - v.width).abs() > 0.02
                || (u.heading - v.heading).cos() < 0.99999
            {
                return Err(mismatch());
            }
            pairs.push((lane.id, other.id));
        }
        // A shared footway may split into a bike track and a footway
        // beyond an automatic street. Neither inherits a motor link.
        if next.any(|(other, _)| {
            !optional_walk || !matches!(other.lane_type.as_str(), "sidewalk" | "biking")
        }) {
            return Err(mismatch());
        }
    }
    Ok(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_width_divider_does_not_disconnect_or_reclassify_the_through_lane() {
        let a = crate::straight_road(1, [0., 0.], [100., 0.], false).unwrap();
        let mut b = crate::straight_road(2, [100., 0.], [165., 0.], false).unwrap();
        let r = &mut b.lane_sections[0].right;
        let mut median = r[0].clone();
        median.id = -1;
        median.lane_type = "border".into();
        median.widths[0].a = 0.;
        for lane in r.iter_mut() {
            lane.id -= 1;
        }
        r.insert(0, median);
        let ids = pairs(&a, false, &b, true, false).unwrap();
        assert!(ids.contains(&(-1, -2)));
        assert!(
            pairs(&b, true, &a, false, false)
                .unwrap()
                .contains(&(-2, -1))
        );
        b.lane_sections[0].right[0].widths[0].a = 0.35;
        assert!(pairs(&a, false, &b, true, false).is_err());
        b.lane_sections[0].right[0].widths[0].a = 0.;
        b.lane_sections[0].right[1].lane_type = "biking".into();
        assert!(pairs(&a, false, &b, true, false).is_err());
    }
}
