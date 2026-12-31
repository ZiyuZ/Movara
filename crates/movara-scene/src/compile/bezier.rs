//! Compile a cubic to tangent pairs of arcs. The editable cubic remains in
//! the project. Intersection and lane offset code use the same analytic arcs.
use super::*;
type Point = [f64; 2];
pub(super) type Cubic = [Point; 4];

fn delta(a: Point, b: Point) -> Point {
    [b[0] - a[0], b[1] - a[1]]
}
fn lerp(a: Point, b: Point, t: f64) -> Point {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn norm(a: Point) -> f64 {
    a[0].hypot(a[1])
}
fn unit(a: Point) -> Point {
    let n = norm(a);
    [a[0] / n, a[1] / n]
}

pub(super) fn split([a, b, c, d]: Cubic, t: f64) -> [Cubic; 2] {
    let x = lerp(a, b, t);
    let y = lerp(b, c, t);
    let z = lerp(c, d, t);
    let l = lerp(x, y, t);
    let r = lerp(y, z, t);
    let p = lerp(l, r, t);
    [[a, x, l, p], [p, r, z, d]]
}

pub(super) fn curves(
    a: Point,
    d: Point,
    left: Option<RoadTangent>,
    right: Option<RoadTangent>,
    start: bool,
    end: bool,
) -> Vec<Cubic> {
    let left = left.map(RoadTangent::components);
    let right = right.map(RoadTangent::components);
    let mut b = left.map_or_else(
        || lerp(a, d, 1. / 3.),
        |[_, _, s, _, h]| [a[0] + s * h.cos(), a[1] + s * h.sin()],
    );
    let mut c = right.map_or_else(
        || lerp(a, d, 2. / 3.),
        |[_, s, _, h, _]| [d[0] - s * h.cos(), d[1] - s * h.sin()],
    );
    // Natural ends avoid an unnecessary counter-bend at a free endpoint.
    if start && left.is_none() {
        b = lerp(a, c, 0.5);
    }
    if end && right.is_none() {
        c = lerp(d, b, 0.5);
    }
    let curve = [a, b, c, d];
    // Freeze the actual road tangent at the anchor. A detached guide shapes
    // only its own span. Both halves retain their shared midpoint tangent.
    let outgoing = left.filter(|t| t[0] != t[4]);
    let incoming = right.filter(|t| t[0] != t[3]);
    if outgoing.is_none() && incoming.is_none() {
        return vec![curve];
    }
    let [mut first, mut last] = split(curve, 0.5);
    if let Some([h, _, s, _, _]) = outgoing {
        first[1] = [a[0] + s * h.cos() / 2., a[1] + s * h.sin() / 2.];
    }
    if let Some([h, s, _, _, _]) = incoming {
        last[2] = [d[0] - s * h.cos() / 2., d[1] - s * h.sin() / 2.];
    }
    vec![first, last]
}

// Ordered controls make projection along the local chord monotonic.
fn at_point(curve: Cubic, target: Point) -> [Cubic; 2] {
    let (mut lo, mut hi) = (0., 1.);
    let dir = delta(curve[0], curve[3]);
    for _ in 0..48 {
        let t = (lo + hi) * 0.5;
        let p = split(curve, t)[0][3];
        if dot(delta(target, p), dir) < 0. {
            lo = t;
        } else {
            hi = t;
        }
    }
    split(curve, (lo + hi) * 0.5)
}

fn shorten(t: &mut RoadTangent, side: usize, length: f64) {
    match t {
        RoadTangent::Linked(v) => v[side] = length,
        RoadTangent::Independent(v) => {
            v[side] = length;
            v[side + 2] = v[0];
        }
    }
}

pub(crate) type SmoothPath = (Vec<Point>, Vec<Option<RoadTangent>>);
pub(crate) fn insert_smooth(r: &AuthoredRoad, s: f64) -> Result<SmoothPath, CoreError> {
    let mut points = r.control_points.clone();
    let mut tangents = r.tangents.clone();
    if points.len() < 2 || tangents.len() != points.len() {
        return Err(invalid("Expected one tangent entry per point"));
    }
    let n = points.len() - 1;
    if !(1.0..=r.length - 1.).contains(&s) || points[0] == points[n] {
        return Err(invalid("Insert within an open Bézier path"));
    }
    if tangents[1..n].iter().any(Option::is_none) {
        let (curves, _) = spans(r, Some(s))?;
        let (points, tangents) = controls(&curves);
        return Ok((points, tangents));
    }
    let target = r.eval_reference_line(s)?.position;
    let mut i = 0;
    for g in &r.geometries {
        if g.s > s || i + 1 >= n {
            break;
        }
        if norm(delta([g.x, g.y], points[i + 1])) < 1e-7 {
            i += 1;
        }
    }
    let a = points[i];
    let d = points[i + 1];
    let mut parts = curves(a, d, tangents[i], tangents[i + 1], i == 0, i + 1 == n);
    let target = [target.x, target.y];
    // Materialize the existing smooth join if present, then split exactly
    // at the requested station unless it is already at that join.
    if parts.len() == 1 || norm(delta(parts[0][3], target)) >= 1. {
        let (index, halves) = parts
            .iter()
            .enumerate()
            .map(|(j, &curve)| (j, at_point(curve, target)))
            .min_by(|a, b| {
                norm(delta(a.1[0][3], target)).total_cmp(&norm(delta(b.1[0][3], target)))
            })
            .unwrap();
        parts.splice(index..=index, halves);
    }
    if let Some(t) = &mut tangents[i] {
        shorten(t, 2, norm(delta(a, parts[0][1])));
    }
    if let Some(t) = &mut tangents[i + 1] {
        shorten(t, 1, norm(delta(parts.last().unwrap()[2], d)));
    }
    for (j, pair) in parts.windows(2).enumerate() {
        let [_, _, l, p] = pair[0];
        let q = pair[1][1];
        let dir = delta(l, q);
        points.insert(i + j + 1, p);
        tangents.insert(
            i + j + 1,
            Some(RoadTangent::Linked([
                dir[1].atan2(dir[0]),
                norm(delta(l, p)),
                norm(delta(p, q)),
            ])),
        );
    }
    Ok((points, tangents))
}

// Return the minor arc from a to b, with the specified tangent at a or b.
fn arc(a: Point, b: Point, t: Point, at_end: bool) -> Option<PlanGeometry> {
    let v = delta(a, b);
    let len = norm(v);
    let along = dot(v, t);
    if along <= 1e-8 {
        return None;
    }
    let cross = (t[0] * v[1] - t[1] * v[0]) * if at_end { -1. } else { 1. };
    let half = cross.atan2(along);
    let curvature = 2. * cross / (len * len);
    let (kind, length) = if half.abs() < 1e-11 {
        (PlanGeometryKind::Line, len)
    } else {
        (PlanGeometryKind::Arc { curvature }, 2. * half / curvature)
    };
    Some(PlanGeometry {
        s: 0.,
        x: a[0],
        y: a[1],
        hdg: v[1].atan2(v[0]) - half,
        length,
        kind,
    })
}

fn pair([a, b, c, d]: Cubic) -> Option<[PlanGeometry; 2]> {
    let u = unit(delta(a, b));
    let v = unit(delta(c, d));
    let q = delta(a, d);
    let h = dot(q, u) + dot(q, v);
    if !h.is_finite() || h <= 0. {
        return None;
    }
    // Equal tangent lengths determine the common point and tangent.
    let distance = dot(q, q) / (h + (h * h + 2. * (1. - dot(u, v)).max(0.) * dot(q, q)).sqrt());
    let join = std::array::from_fn(|i| (a[i] + d[i] + distance * (u[i] - v[i])) * 0.5);
    Some([arc(a, join, u, false)?, arc(join, d, v, true)?])
}

fn fits([a, b, c, d]: Cubic, pair: [PlanGeometry; 2]) -> bool {
    (1..16).all(|i| {
        let t = i as f64 / 16.;
        let u = 1. - t;
        let p: Point = std::array::from_fn(|i| {
            u * u * u * a[i] + 3. * t * u * u * b[i] + 3. * t * t * u * c[i] + t * t * t * d[i]
        });
        pair.iter().any(|g| {
            let s = road_station(*g, p[0], p[1]).clamp(0., g.length);
            let (x, y, _) = roads::pose(*g, s);
            (p[0] - x).hypot(p[1] - y) <= 0.002
        })
    })
}

fn append(
    curve: Cubic,
    depth: u32,
    geometry: &mut Vec<PlanGeometry>,
    station: &mut f64,
) -> Result<(), CoreError> {
    if let Some(parts) = pair(curve)
        && fits(curve, parts)
    {
        for mut g in parts {
            g.s = *station;
            *station += g.length;
            geometry.push(g);
        }
        return Ok(());
    }
    if depth >= 12 {
        return Err(invalid(
            "Reduce the tangent lengths or straighten the curve",
        ));
    }
    for half in split(curve, 0.5) {
        append(half, depth + 1, geometry, station)?;
    }
    Ok(())
}

pub(super) fn compile(
    curve: Cubic,
    geometry: &mut Vec<PlanGeometry>,
    station: &mut f64,
) -> Result<(), CoreError> {
    let dir = delta(curve[0], curve[3]);
    if curve
        .windows(2)
        .any(|p| dot(delta(p[0], p[1]), dir) <= 1e-8)
    {
        return Err(invalid("Keep the tangent handles in order along the road"));
    }
    append(curve, 0, geometry, station)
}

// Record the design spans, never the many short arcs used to compile a cubic.
// A circular subarc has the exact end tangents and is recovered by pair().
pub(super) fn record_primitive(g: PlanGeometry, record: &mut impl FnMut(f64, f64, Cubic)) {
    let k = match g.kind {
        PlanGeometryKind::Arc { curvature } => curvature,
        _ => 0.,
    };
    let n = ((g.length * k).abs() / 0.75).ceil().max(1.) as usize;
    let ds = g.length / n as f64;
    let h = if k == 0. {
        ds / 3.
    } else {
        4. / 3. * (ds * k / 4.).tan() / k
    };
    for i in 0..n {
        let s = i as f64 * ds;
        let (x, y, a) = roads::pose(g, s);
        let (u, v, b) = roads::pose(g, s + ds);
        record(
            g.s + s,
            g.s + s + ds,
            [
                [x, y],
                [x + h * a.cos(), y + h * a.sin()],
                [u - h * b.cos(), v - h * b.sin()],
                [u, v],
            ],
        );
    }
}

fn spans(r: &AuthoredRoad, cut: Option<f64>) -> Result<(Vec<Cubic>, usize), CoreError> {
    let mut curves = vec![];
    let mut index = None;
    let mut record = |start: f64, end: f64, curve: Cubic| {
        if let Some(s) = cut {
            if (s - start).abs() < 1e-7 {
                index = Some(curves.len());
            } else if s > start && s < end - 1e-7 {
                index = Some(curves.len() + 1);
            }
        }
        curves.push((start, end, curve));
    };
    path::compile_path(&r.control_points, &r.corner_radii, &r.tangents, &mut record)?;
    let mut result: Vec<_> = curves.iter().map(|c| c.2).collect();
    let Some(s) = cut else { return Ok((result, 0)) };
    let k = index.ok_or_else(|| invalid("Choose a station inside the curve"))?;
    if k == 0 {
        return Err(invalid("Choose a station inside the curve"));
    }
    if s < curves[k - 1].1 - 1e-7 {
        let p = r.eval_reference_line(s)?.position;
        let halves = at_point(result[k - 1], [p.x, p.y]);
        result.splice(k - 1..k, halves);
    }
    Ok((result, k))
}

pub(crate) fn primitive_controls(r: &AuthoredRoad) -> Result<SmoothPath, CoreError> {
    if !r.auto_junctions || r.roundabout || !r.control_points.is_empty() || r.geometries.is_empty()
    {
        return Err(invalid("Choose a drawn line or circular arc"));
    }
    let mut curves = Vec::new();
    for &geometry in &r.geometries {
        record_primitive(geometry, &mut |_, _, curve| curves.push(curve));
    }
    Ok(controls(&curves))
}

fn controls(curves: &[Cubic]) -> (Vec<Point>, Vec<Option<RoadTangent>>) {
    (0..=curves.len())
        .map(|i| {
            let before = i.checked_sub(1).map(|j| delta(curves[j][2], curves[j][3]));
            let after = curves.get(i).map(|c| delta(c[0], c[1]));
            let dir = before.or(after).unwrap();
            let p = if i == 0 {
                curves[0][0]
            } else {
                curves[i - 1][3]
            };
            (
                p,
                Some(RoadTangent::Linked([
                    dir[1].atan2(dir[0]),
                    before.map_or(1., norm),
                    after.map_or(1., norm),
                ])),
            )
        })
        .unzip()
}

fn set_spans(r: &mut AuthoredRoad, curves: &[Cubic]) -> Result<(), CoreError> {
    (r.control_points, r.tangents) = controls(curves);
    r.corner_radii.clear();
    rebuild(r)
}
fn rebuild(r: &mut AuthoredRoad) -> Result<(), CoreError> {
    r.geometries = editable_geometry(&r.control_points, &[], &r.tangents)?;
    let last = r.geometries.last().unwrap();
    r.length = last.s + last.length;
    Ok(())
}
pub(crate) fn split_smooth(
    r: &AuthoredRoad,
    s: f64,
    a: &mut AuthoredRoad,
    b: &mut AuthoredRoad,
) -> Result<(), CoreError> {
    let (curves, k) = spans(r, Some(s))?;
    set_spans(a, &curves[..k])?;
    set_spans(b, &curves[k..])
}
pub(crate) fn explicit(r: &mut AuthoredRoad) -> Result<(), CoreError> {
    set_spans(r, &spans(r, None)?.0)
}
pub(crate) fn join_smooth(
    a: &AuthoredRoad,
    b: &AuthoredRoad,
    result: &mut AuthoredRoad,
) -> Result<(), CoreError> {
    let [h, incoming, _, _, _] = a.tangents.last().unwrap().unwrap().components();
    let [j, _, outgoing, _, _] = b.tangents[0].unwrap().components();
    if (h - j).sin().atan2((h - j).cos()).abs() > 1e-6 {
        return Err(invalid("Align the tangents before merging these curves"));
    }
    result.corner_radii.clear();
    result.control_points = a.control_points.clone();
    result
        .control_points
        .extend_from_slice(&b.control_points[1..]);
    result.tangents = a.tangents.clone();
    *result.tangents.last_mut().unwrap() = Some(RoadTangent::Linked([h, incoming, outgoing]));
    result.tangents.extend_from_slice(&b.tangents[1..]);
    rebuild(result)
}
