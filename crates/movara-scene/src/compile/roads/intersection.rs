//! Exact centre-line intersections for straight roads and minor arcs.
use super::*;

pub(super) fn curvature(g: PlanGeometry) -> f64 {
    match g.kind {
        PlanGeometryKind::Arc { curvature } => curvature,
        _ => 0.,
    }
}

/// Recover the source station of a point on a straight or minor-arc road.
/// Use the local frame to avoid subtracting distant circle-centre coordinates.
pub fn road_station(g: PlanGeometry, x: f64, y: f64) -> f64 {
    let (sin, cos) = g.hdg.sin_cos();
    let (dx, dy) = (x - g.x, y - g.y);
    let u = dx * cos + dy * sin;
    let v = dy * cos - dx * sin;
    let k = curvature(g);
    if k == 0. {
        u
    } else {
        (k * u).atan2(1. - k * v) / k
    }
}

// Conservative strips are used only for rejecting near misses and protecting
// imported roads. Clipping, fitting and junction construction use actual arcs.
pub(super) fn strips(road: &AuthoredRoad) -> Result<Vec<(PlanGeometry, f64)>, CoreError> {
    let mut result = Vec::new();
    for &g in &road.geometries {
        let k = curvature(g).abs();
        if k == 0. {
            result.push((g, section::span(road)));
        } else {
            result.extend(arc_strips(road, g)?);
        }
    }
    Ok(result)
}

fn arc_strips(road: &AuthoredRoad, g: PlanGeometry) -> Result<Vec<(PlanGeometry, f64)>, CoreError> {
    let k = curvature(g).abs();
    let step = (0.08 / k).sqrt().min(0.05 / k);
    let count = (g.length / step).ceil().max(1.) as usize;
    let span = g.length / count as f64;
    let mut result = Vec::with_capacity(count);
    for i in 0..count {
        let m = road.eval_reference_line(g.s + (i as f64 + 0.5) * span)?;
        // Enclose the full outer edge in the frame tangent at the strip centre.
        let half = span * 0.5 * (1. + k * (section::span(road)));
        result.push((
            PlanGeometry {
                s: g.s + (i as f64 + 0.5) * span - half,
                x: m.position.x - half * m.heading.cos(),
                y: m.position.y - half * m.heading.sin(),
                hdg: m.heading,
                length: 2. * half,
                kind: PlanGeometryKind::Line,
            },
            section::span(road) + k * span * span / 8.,
        ));
    }
    Ok(result)
}

fn overlap(&(a, wa): &(PlanGeometry, f64), &(b, wb): &(PlanGeometry, f64)) -> bool {
    let (sa, ca) = a.hdg.sin_cos();
    let (sb, cb) = b.hdg.sin_cos();
    let (sin, cos) = (b.hdg - a.hdg).sin_cos();
    let (u, v) = (a.length / 2., b.length / 2.);
    let (mx, my) = (b.x - a.x + cb * v - ca * u, b.y - a.y + sb * v - sa * u);
    for (s, c, l, r, w, t) in [(sa, ca, u, v, wa, wb), (sb, cb, v, u, wb, wa)] {
        if (mx * c + my * s).abs() > l + r * cos.abs() + t * sin.abs() + 1e-6
            || (my * c - mx * s).abs() > w + t * cos.abs() + r * sin.abs() + 1e-6
        {
            return false;
        }
    }
    true
}

fn on_road(at: f64, length: f64) -> f64 {
    if at.abs() < 0.05 {
        0.
    } else if (length - at).abs() < 0.05 {
        length
    } else {
        at
    }
}

// Solve each pair in local station coordinates. Shared endpoints of two
// consecutive primitives may produce the same road intersection twice.
fn pair(ga: PlanGeometry, gb: PlanGeometry, hits: &mut Vec<[f64; 2]>) {
    let (ka, kb) = (curvature(ga), curvature(gb));
    let (sin, cos) = ga.hdg.sin_cos();
    let (dx, dy) = (gb.x - ga.x, gb.y - ga.y);
    let (x, y) = (dx * cos + dy * sin, dy * cos - dx * sin);
    let (s, c) = (gb.hdg - ga.hdg).sin_cos();
    // Axis A satisfies F(x,y) = y - ka*(x²+y²)/2 = 0. Parameterize B
    // by q = 2*tan(kb*t/2)/kb (q=t for lines). Clearing the denominator
    // gives a quadratic, including the line/arc and line/line cases.
    let f = y - 0.5 * ka * (x * x + y * y);
    let gx = -ka * x;
    let gy = 1. - ka * y;
    let linear = gx * c + gy * s;
    let quadratic = 0.25 * kb * kb * f + 0.5 * (kb * (gy * c - gx * s) - ka);
    let disc = linear * linear - 4. * quadratic * f;
    if disc > 0. {
        let z = -0.5 * (linear + disc.sqrt().copysign(linear));
        for q in [f / z, z / quadratic] {
            if !q.is_finite() {
                continue;
            }
            let t = if kb == 0. {
                q
            } else {
                2. * (kb * q * 0.5).atan() / kb
            };
            if !(-1e-7..=gb.length + 1e-7).contains(&t) {
                continue;
            }
            let (px, py, _) = pose(gb, t);
            let at = road_station(ga, px, py);
            if (-1e-7..=ga.length + 1e-7).contains(&at) {
                hits.push([
                    ga.s + at.clamp(0., ga.length),
                    gb.s + t.clamp(0., gb.length),
                ]);
            }
        }
    }
}

pub(in crate::compile) fn pose(g: PlanGeometry, t: f64) -> (f64, f64, f64) {
    let k = curvature(g);
    let half = k * t * 0.5;
    let d = if k == 0. { t } else { 2. * half.sin() / k };
    let (s, c) = (g.hdg + half).sin_cos();
    (g.x + d * c, g.y + d * s, g.hdg + 2. * half)
}

/// Recover a cut's station on the full authored axis.
pub fn source_station(road: &AuthoredRoad, x: f64, y: f64) -> Result<f64, CoreError> {
    for &g in &road.geometries {
        let t = road_station(g, x, y).clamp(0., g.length);
        let (px, py, _) = pose(g, t);
        if (px - x).hypot(py - y) < 1e-7 {
            return Ok(g.s + t);
        }
    }
    Err(invalid("Point is not on the authored road"))
}

pub(super) fn self_crossings(road: &AuthoredRoad) -> Result<Vec<[f64; 2]>, CoreError> {
    let mut hits = vec![];
    for (i, &g) in road.geometries.iter().enumerate() {
        for &prev in &road.geometries[..i.saturating_sub(1)] {
            // The first line and final tangent arc are neighbours on a loop.
            if super::closed(road) && i + 1 == road.geometries.len() && prev.s == 0. {
                continue;
            }
            pair(prev, g, &mut hits);
        }
    }
    validated(road, road, hits)
}

pub(super) fn crossings(a: &AuthoredRoad, b: &AuthoredRoad) -> Result<Vec<[f64; 2]>, CoreError> {
    let mut hits = Vec::new();
    for &ga in &a.geometries {
        for &gb in &b.geometries {
            pair(ga, gb, &mut hits);
        }
    }
    // Collinear and tangent curves have no isolated transverse root.
    for s in [0., a.length] {
        let p = a.eval_reference_line(s)?.position;
        for t in [0., b.length] {
            let q = b.eval_reference_line(t)?.position;
            if (p.x - q.x).hypot(p.y - q.y) < 1e-6 {
                hits.push([s, t]);
            }
        }
    }
    if hits.is_empty() && a.auto_junctions && b.auto_junctions {
        let aa = strips(a)?;
        let bb = strips(b)?;
        let za = profile::range(a, 0., a.length);
        let zb = profile::range(b, 0., b.length);
        if (za[0] - zb[1]).max(zb[0] - za[1]) < profile::CLEARANCE - 1e-6
            && aa.iter().any(|x| bb.iter().any(|y| overlap(x, y)))
        {
            return Err(invalid(
                "Separate overlapping roads or snap the endpoint to the road axis for a T-junction",
            ));
        }
    }
    validated(a, b, hits)
}

fn validated(
    a: &AuthoredRoad,
    b: &AuthoredRoad,
    mut hits: Vec<[f64; 2]>,
) -> Result<Vec<[f64; 2]>, CoreError> {
    for [s, t] in &mut hits {
        *s = on_road(*s, a.length);
        *t = on_road(*t, b.length);
        if (*s == 0. || *s == a.length) && (*t == 0. || *t == b.length) {
            let p = a.eval_reference_line(*s)?.position;
            let q = b.eval_reference_line(*t)?.position;
            if (p.x - q.x).hypot(p.y - q.y) > 1e-6 {
                return Err(invalid("Snap both road endpoints together"));
            }
            continue;
        }
        let angle = a.eval_reference_line(*s)?.heading - b.eval_reference_line(*t)?.heading;
        if angle.sin().abs() < 45_f64.to_radians().sin() - 1e-8
            && !profile::separate(a, b, *s, *t, angle)?
        {
            return Err(invalid("Cross roads at an angle of at least 45°"));
        }
    }
    hits.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    hits.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    Ok(hits)
}
