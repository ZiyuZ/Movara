//! Vertical alignment along the plan-view reference line. Controls are
//! station (m), elevation (m), and grade (%) in reference direction.
mod surface;

use super::{AuthoredRoad, CoreError, CubicPoly, invalid};
pub(crate) use surface::{check_level_cut, slice_import};

pub fn vertical_profile(r: &AuthoredRoad) -> Vec<[f64; 3]> {
    let mut result = vec![sample(r, 0.)];
    result.extend(
        r.elevations
            .iter()
            .filter(|p| p.s0 > 0. && p.s0 < r.length)
            .map(|p| [p.s0, p.a, p.b * 100.]),
    );
    result.push(sample(r, r.length));
    result
}

pub(crate) fn sample(r: &AuthoredRoad, s: f64) -> [f64; 3] {
    match r.elevations.iter().rev().find(|p| p.s0 <= s) {
        Some(p) => [s, p.eval(s), p.deriv(s) * 100.],
        None => [s, 0., 0.],
    }
}

pub(crate) fn hermite(length: f64, a: f64, end: f64, b: f64, out: f64) -> CubicPoly {
    let slope = (end - a) / length;
    CubicPoly {
        s0: 0.,
        a,
        b,
        c: (3. * slope - 2. * b - out) / length,
        d: (b + out - 2. * slope) / length.powi(2),
    }
}

pub(crate) fn blend(length: f64, a: f64, end: f64, b: f64, out: f64) -> Vec<CubicPoly> {
    if [a, end, b, out].iter().all(|v| *v == 0.) {
        vec![]
    } else {
        vec![hermite(length, a, end, b, out)]
    }
}

pub(crate) fn set(r: &mut AuthoredRoad, mut pts: Vec<[f64; 3]>) -> Result<(), CoreError> {
    check_editable(r)?;
    if pts.is_empty() {
        return replace(r, Vec::new());
    }
    if pts.len() < 2
        || pts[0][0] != 0.
        || (pts.last().unwrap()[0] - r.length).abs() > 1e-6
        || pts.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(invalid(
            "Include both ends of the road in the vertical profile",
        ));
    }
    pts.last_mut().unwrap()[0] = r.length;
    let elevations = pts
        .windows(2)
        .map(|pair| {
            let [s0, a, g] = pair[0];
            let [end, z, out] = pair[1];
            if end - s0 < 1e-6 {
                return Err(invalid("Keep elevation points in increasing station order"));
            }
            // Leave unaffected source cubics bit-for-bit intact, including
            // imported polynomials whose endpoint samples have roundoff.
            if let Ok(i) = r.elevations.binary_search_by(|p| p.s0.total_cmp(&s0))
                && r.elevations.get(i + 1).map_or(r.length, |p| p.s0) == end
                && sample(r, s0) == pair[0]
                && sample(r, end) == pair[1]
            {
                return Ok(r.elevations[i]);
            }
            Ok(CubicPoly {
                s0,
                ..hermite(end - s0, a, z, g / 100., out / 100.)
            })
        })
        .collect::<Result<_, _>>()?;
    replace(r, elevations)
}

fn check_editable(r: &AuthoredRoad) -> Result<(), CoreError> {
    if r.roundabout || r.junction_id.is_some() {
        return Err(invalid("Edit the approach road outside the junction"));
    }
    // A discontinuity cannot be represented by a single height and slope
    // per station. Never smooth an imported break as a side effect.
    if !r.auto_junctions {
        validate(r)?;
    }
    Ok(())
}

pub(crate) fn replace(r: &mut AuthoredRoad, elevations: Vec<CubicPoly>) -> Result<(), CoreError> {
    check_editable(r)?;
    let before = [sample(r, 0.), sample(r, r.length)];
    r.elevations = elevations;
    validate(r)?;
    for (link, [s, z, g]) in [r.predecessor.as_ref(), r.successor.as_ref()]
        .into_iter()
        .zip(before)
    {
        if link.is_some() {
            let [_, h, k] = sample(r, s);
            if (h - z).abs() > 1e-7 || (k - g).abs() > 1e-7 {
                return Err(invalid(
                    "Keep elevation and grade at linked road ends. Add an interior point instead",
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn validate(r: &AuthoredRoad) -> Result<(), CoreError> {
    let mut previous: Option<&CubicPoly> = None;
    for p in &r.elevations {
        if p.s0 >= r.length
            || ![p.a, p.b, p.c, p.d, p.eval(r.length), p.deriv(r.length)]
                .iter()
                .all(|x| x.is_finite())
            || previous.map_or(p.s0 != 0., |q| {
                q.s0 >= p.s0
                    || (q.eval(p.s0) - p.a).abs() > 1e-6
                    || (q.deriv(p.s0) - p.b).abs() > 1e-6
            })
        {
            return Err(invalid(
                "Keep elevation and grade continuous along the road",
            ));
        }
        previous = Some(p);
    }
    Ok(())
}

pub(crate) fn slice(r: &AuthoredRoad, start: f64, end: f64) -> Vec<CubicPoly> {
    slice_polys(&r.elevations, start, end)
}

fn slice_polys(polys: &[CubicPoly], start: f64, end: f64) -> Vec<CubicPoly> {
    let mut out = vec![];
    for (i, p) in polys.iter().enumerate() {
        if p.s0 >= end || polys.get(i + 1).is_some_and(|p| p.s0 <= start) {
            continue;
        }
        let at = start.max(p.s0);
        out.push(CubicPoly {
            s0: at - start,
            a: p.eval(at),
            b: p.deriv(at),
            c: p.c + 3. * p.d * (at - p.s0),
            d: p.d,
        });
    }
    out
}

// A cubic's extrema occur at an end or a real root of its derivative.
pub(crate) fn range(r: &AuthoredRoad, lo: f64, hi: f64) -> [f64; 2] {
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    if r.elevations.is_empty() {
        return [0., 0.];
    }
    // Imported profiles may begin after station zero. Until the first
    // record the reference height is zero, including on overpasses.
    if r.elevations[0].s0 > lo.max(0.) {
        min = 0.;
        max = 0.;
    }
    for (i, p) in r.elevations.iter().enumerate() {
        let start = p.s0.max(lo);
        let end = hi.min(r.elevations.get(i + 1).map_or(r.length, |q| q.s0));
        if start > end {
            continue;
        }
        let mut include = |s: f64| {
            if s >= start && s <= end {
                let z = p.eval(s);
                min = min.min(z);
                max = max.max(z);
            }
        };
        include(start);
        include(end);
        let disc = p.c * p.c - 3. * p.b * p.d;
        if p.d == 0. {
            if p.c != 0. {
                include(p.s0 - p.b / (2. * p.c))
            }
        } else if disc >= 0. {
            let q = -p.c - disc.sqrt().copysign(p.c);
            include(p.s0 + q / (3. * p.d));
            if q != 0. {
                include(p.s0 + p.b / q);
            }
        }
    }
    [min, max]
}

pub(crate) const CLEARANCE: f64 = 5.;
pub(crate) fn separate(
    a: &AuthoredRoad,
    b: &AuthoredRoad,
    s: f64,
    t: f64,
    angle: f64,
) -> Result<bool, CoreError> {
    let dz = sample(a, s)[1] - sample(b, t)[1];
    if dz.abs() < 1e-6 {
        return Ok(false);
    }
    // Bound the full projected carriageways, including shoulders and walks.
    let reach = |r: &AuthoredRoad, other: &AuthoredRoad| {
        (super::section::span(other) + super::section::span(r) * angle.cos().abs())
            / angle.sin().abs().max(1e-8)
    };
    let ra = reach(a, b);
    let rb = reach(b, a);
    let za = range(a, s - ra, s + ra);
    let zb = range(b, t - rb, t + rb);
    let gap = (za[0] - zb[1]).max(zb[0] - za[1]);
    if gap < CLEARANCE - 1e-6 {
        return Err(invalid(format!(
            "Roads {} and {} need 5 m vertical separation across the overlap (available {:.2} m) or matching elevations",
            a.id,
            b.id,
            gap.max(0.)
        )));
    }
    Ok(true)
}

pub(crate) fn join(
    r: &mut AuthoredRoad,
    a: &AuthoredRoad,
    b: &AuthoredRoad,
    trim: f64,
) -> Result<(), CoreError> {
    if a.elevations.is_empty() && b.elevations.is_empty() {
        return Ok(());
    }
    let offset = r.length - b.length;
    let mut pts = vertical_profile(a);
    pts.retain(|p| p[0] < a.length - trim - 1e-7);
    pts.push(sample(a, a.length - trim));
    if trim > 0. {
        let mut p = sample(b, trim);
        p[0] += offset;
        pts.push(p);
    }
    pts.extend(
        vertical_profile(b)
            .into_iter()
            .filter(|p| p[0] > trim + 1e-7)
            .map(|[s, z, g]| [s + offset, z, g]),
    );
    set(r, pts)
}
