//! Convert independent signed t-coordinates to the relative widths used by the compiler.
use super::*;

pub(super) fn normalize(
    group: Node<'_, '_>,
    lanes: &mut [LaneSpec],
    offset: bool,
    length: f64,
) -> Result<(), CoreError> {
    let mut borders = std::collections::BTreeMap::new();
    for lane in children(group, "lane") {
        // ASAM 11.6 gives explicit widths precedence over redundant borders.
        if children(lane, "width").next().is_some() || children(lane, "border").next().is_none() {
            continue;
        }
        if offset {
            return Err(xml_error(
                lane,
                "lane borders cannot be combined with laneOffset",
            ));
        }
        let outer = parse_polys(lane, "border", "sOffset")?;
        if outer[0].s0 != 0. {
            return Err(xml_error(lane, "first lane border must start at offset 0"));
        }
        borders.insert(scalar::<i32>(lane, "id")?, outer);
    }
    if borders.is_empty() {
        return Ok(());
    }
    if borders.len() != lanes.len() {
        return Err(xml_error(
            group,
            "each lane on this side needs a border, or use widths throughout",
        ));
    }
    let mut inner = &[CubicPoly {
        s0: 0.,
        a: 0.,
        b: 0.,
        c: 0.,
        d: 0.,
    }][..];
    for lane in lanes {
        let outer = &borders[&lane.id];
        let mut knots: Vec<_> = outer.iter().chain(inner).map(|p| p.s0).collect();
        knots.sort_by(f64::total_cmp);
        knots.dedup();
        let sign = f64::from(lane.id.signum());
        for (k, &s0) in knots.iter().enumerate() {
            let [i, o] = [inner, &outer[..]].map(|parts| {
                let p = parts[parts.partition_point(|p| p.s0 <= s0) - 1];
                [p.eval(s0), p.deriv(s0), p.c + 3. * p.d * (s0 - p.s0), p.d]
            });
            let [a, b, c, d] = std::array::from_fn(|n| sign * (o[n] - i[n]));
            let p = CubicPoly { s0, a, b, c, d };
            let end = knots.get(k + 1).copied().unwrap_or(length);
            if end <= s0 || !ordered(p, end) {
                return Err(xml_error(
                    group,
                    format!("invalid border order for lane {} at offset {s0}", lane.id),
                ));
            }
            lane.widths.push(p);
        }
        inner = outer;
    }
    Ok(())
}

// Check both one-sided endpoints and every interior extremum. A sampled
// centerline can miss a short overlap between independent cubic borders.
fn ordered(p: CubicPoly, end: f64) -> bool {
    let valid = |s| {
        let width = p.eval(s);
        width.is_finite() && width >= -1e-9
    };
    if !valid(p.s0) || !valid(end) {
        return false;
    }
    let check = |ds: f64| ds <= 0. || ds >= end - p.s0 || valid(p.s0 + ds);
    if p.d == 0. {
        return p.c == 0. || check(-p.b / (2. * p.c));
    }
    let disc = p.c * p.c - 3. * p.d * p.b;
    if disc <= 0. {
        return true;
    }
    let q = -p.c - disc.sqrt().copysign(p.c);
    check(q / (3. * p.d)) && check(p.b / q)
}
