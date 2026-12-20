//! Fit in chord length to avoid stretching handles after large drags.
//! Assign each resulting cubic its original station interval so lane sections,
//! markings and signals keep their addresses.
use super::*;
use movara_core::road_layout::{PlanGeometry, PlanGeometryKind};

type XY = [f64; 2];
fn direction(h: f64) -> XY {
    [h.cos(), h.sin()]
}

// Clamped cubic spline. The two endpoint derivatives keep the approaches
// tangent and the interior equations match the second derivatives.
fn tangents(chords: &[f64], points: &[XY], first: XY, last: XY) -> Vec<XY> {
    let n = points.len();
    let mut d = vec![[0.; 2]; n];
    let mut upper = vec![0.; n];
    d[0] = first;
    d[n - 1] = last;
    for i in 1..n - 1 {
        let a = chords[i - 1];
        let b = chords[i];
        let divisor = 2. * (a + b) - b * upper[i - 1];
        upper[i] = a / divisor;
        for k in 0..2 {
            let left = (points[i][k] - points[i - 1][k]) / a;
            let right = (points[i + 1][k] - points[i][k]) / b;
            d[i][k] = (3. * (b * left + a * right) - b * d[i - 1][k]) / divisor;
        }
    }
    for i in (1..n - 1).rev() {
        let next = d[i + 1];
        for (value, slope) in d[i].iter_mut().zip(next) {
            *value -= upper[i] * slope;
        }
    }
    d
}

fn span(s: f64, length: f64, a: XY, b: XY, u: XY, v: XY) -> Result<PlanGeometry, CoreError> {
    let hdg = u[1].atan2(u[0]);
    let (sn, cs) = hdg.sin_cos();
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    let (du, dv) = (cs * x + sn * y, cs * y - sn * x);
    let bu = length * u[0].hypot(u[1]);
    let (eu, ev) = (
        length * (cs * v[0] + sn * v[1]),
        length * (cs * v[1] - sn * v[0]),
    );
    let (cu, cv) = (3. * du - 2. * bu - eu, 3. * dv - ev);
    let (tu, tv) = (bu + eu - 2. * du, ev - 2. * dv);
    // Check for cusps and reversals between knots, not just at anchors.
    let chord = du.hypot(dv);
    let (qa, qb, qc) = (3. * (tu * du + tv * dv), 2. * (cu * du + cv * dv), bu * du);
    let mut min = qc.min(qa + qb + qc);
    if qa > 0. && qb < 0. && -qb < 2. * qa {
        min = min.min(qc - qb * qb / (4. * qa));
    }
    if !min.is_finite() || min < 0.01 * chord * chord {
        return Err(invalid(
            "Keep the curve moving forward between adjacent control points",
        ));
    }
    let kind = if (du - length).abs()
        + dv.abs()
        + (bu - length).abs()
        + cu.abs()
        + cv.abs()
        + tu.abs()
        + tv.abs()
        < 1e-9
    {
        PlanGeometryKind::Line
    } else {
        PlanGeometryKind::ParamPoly3 {
            a_u: 0.,
            b_u: bu,
            c_u: cu,
            d_u: tu,
            a_v: 0.,
            b_v: 0.,
            c_v: cv,
            d_v: tv,
            arc_length_range: false,
        }
    };
    Ok(PlanGeometry {
        s,
        x: a[0],
        y: a[1],
        hdg,
        length,
        kind,
    })
}

fn original(road: &AuthoredRoad) -> AuthoredRoad {
    let mut source = road.clone();
    source.reference_controls.clear();
    if !source.reference_base.is_empty() {
        source.geometries = std::mem::take(&mut source.reference_base);
    }
    source
}

pub(super) fn insert(r: &mut AuthoredRoad, station: f64) -> Result<(), CoreError> {
    let i = r.reference_controls.partition_point(|p| p.s < station);
    let lo = if i == 0 {
        0.
    } else {
        r.reference_controls[i - 1].s
    };
    let hi = r.reference_controls.get(i).map_or(r.length, |p| p.s);
    if !station.is_finite() || station - lo < 1. - 1e-7 || hi - station < 1. - 1e-7 {
        return Err(invalid(
            "Leave at least 1 m between reference points and endpoints",
        ));
    }
    let p = r.eval_reference_line(station)?.position;
    let base = original(r).eval_reference_line(station)?.position;
    r.reference_controls.insert(
        i,
        ReferenceControl {
            s: station,
            dx: p.x - base.x,
            dy: p.y - base.y,
        },
    );
    Ok(())
}

pub(super) fn rebuild(
    r: &mut AuthoredRoad,
    controls: Vec<ReferenceControl>,
) -> Result<(), CoreError> {
    if !r.has_reference() {
        return Err(invalid("Select an imported reference point"));
    }
    let source = original(r);
    let start = source.eval_reference_line(0.)?;
    let end = source.eval_reference_line(source.length)?;
    let mut points = vec![[start.position.x, start.position.y]];
    let mut stations = vec![0.];
    for p in &controls {
        if !p.s.is_finite()
            || p.s <= *stations.last().unwrap()
            || p.s >= r.length
            || !p.dx.is_finite()
            || !p.dy.is_finite()
        {
            return Err(invalid("Select an imported reference point"));
        }
        let q = source.eval_reference_line(p.s)?.position;
        points.push([q.x + p.dx, q.y + p.dy]);
        stations.push(p.s);
    }
    stations.push(r.length);
    points.push([end.position.x, end.position.y]);
    let mut fixed = [
        direction(r.eval_reference_line(0.)?.heading),
        direction(r.eval_reference_line(r.length)?.heading),
    ];
    if controls.is_empty()
        && r.predecessor.is_none()
        && r.successor.is_none()
        && r.junction_id.is_none()
    {
        let [x, y] = points[1];
        fixed = [direction((y - points[0][1]).atan2(x - points[0][0])); 2];
    }
    let chords = points
        .windows(2)
        .map(|p| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]))
        .collect::<Vec<_>>();
    if chords.iter().any(|&c| !c.is_finite() || c < 0.01) {
        return Err(invalid("Separate adjacent control points"));
    }
    let d = tangents(&chords, &points, fixed[0], fixed[1]);
    let parts = stations
        .windows(2)
        .enumerate()
        .map(|(i, w)| {
            let length = w[1] - w[0];
            let derivative = |v: XY| v.map(|k| k * chords[i] / length);
            span(
                w[0],
                length,
                points[i],
                points[i + 1],
                derivative(d[i]),
                derivative(d[i + 1]),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let unchanged = !controls.is_empty()
        && controls.iter().all(|p| p.dx == 0. && p.dy == 0.)
        && (controls == initial_controls(&source) || parts == source.geometries);
    r.reference_controls = controls;
    if unchanged {
        r.reference_base.clear();
        r.spec.geometries = source.spec.geometries;
    } else {
        r.reference_base = source.spec.geometries;
        r.geometries = parts;
    }
    Ok(())
}
