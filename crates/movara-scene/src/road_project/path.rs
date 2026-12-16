//! Tangent intersections are editable controls. The compiler consumes only lines and arcs.
use super::*;
type Point = [f64; 2];

struct Edge {
    a: Point,
    length: f64,
    heading: f64,
}

impl Edge {
    fn at(&self, d: f64) -> Point {
        [
            self.a[0] + d * self.heading.cos(),
            self.a[1] + d * self.heading.sin(),
        ]
    }
}

pub(crate) fn path_geometry(
    points: &[Point],
    radii: &[Option<f64>],
) -> Result<Vec<PlanGeometry>, CoreError> {
    editable_geometry(points, radii, &[])
}

pub(crate) fn editable_geometry(
    points: &[Point],
    radii: &[Option<f64>],
    tangents: &[Option<RoadTangent>],
) -> Result<Vec<PlanGeometry>, CoreError> {
    compile_path(points, radii, tangents, |_, _, _| {})
}

pub(super) fn compile_path(
    points: &[Point],
    radii: &[Option<f64>],
    tangents: &[Option<RoadTangent>],
    mut record: impl FnMut(f64, f64, bezier::Cubic),
) -> Result<Vec<PlanGeometry>, CoreError> {
    if points.len() < 2 {
        return Err(invalid("A road needs two control points"));
    }
    let closed = points.first() == points.last();
    if closed && points.len() < 4 {
        return Err(invalid("A loop needs at least three corners"));
    }
    let first = usize::from(!closed);
    if !radii.is_empty() && radii.len() != points.len() - 1 - first {
        return Err(invalid("Expected one radius or null per corner"));
    }
    if !tangents.is_empty()
        && (tangents.len() != points.len()
            || closed && (tangents[0].is_some() || tangents[points.len() - 1].is_some()))
    {
        return Err(invalid(
            "Use one tangent entry per point and leave the loop seam empty",
        ));
    }
    let tangent = |i: usize| tangents.get(i).copied().flatten();
    for t in tangents.iter().flatten() {
        let [h, a, b, i, o] = t.components();
        if ![h, i, o].iter().all(|v| v.is_finite())
            || ![a, b].iter().all(|v| (0.05..=5000.).contains(v))
        {
            return Err(invalid(
                "Use two positive tangent lengths and clear the corner radius",
            ));
        }
    }
    let mut edges = Vec::new();
    for pair in points.windows(2) {
        let dx = pair[1][0] - pair[0][0];
        let dy = pair[1][1] - pair[0][1];
        let length = dx.hypot(dy);
        if !(1. - 1e-8..=5000. + 1e-8).contains(&length) {
            return Err(invalid("Space control points 1 to 5000 m apart"));
        }
        edges.push(Edge {
            a: pair[0],
            length,
            heading: dy.atan2(dx),
        });
    }
    let mut cuts = vec![0.; points.len()];
    let mut turns = vec![0.; points.len()];
    let n = edges.len();
    for i in first..n {
        let a = &edges[(i + n - 1) % n];
        let b = &edges[i];
        let angle = b.heading - a.heading;
        let turn = angle.sin().atan2(angle.cos());
        let label = i + 1 - first;
        let radius = radii.get(i - first).copied().flatten();
        if tangent(i).is_some() {
            if radius.is_some() {
                return Err(invalid(
                    "Use two positive tangent lengths and clear the corner radius",
                ));
            }
            continue;
        }
        if turn.abs() < 1e-9 {
            if radius.is_some() {
                return Err(invalid(format!(
                    "Clear the radius on straight point P{label}"
                )));
            }
            continue;
        }
        let tangent = (0.5 * turn.abs()).tan();
        // Prefer a generous radius, sharing the segment between adjacent corners.
        let free = a.length.min(b.length) * 0.45;
        cuts[i] = match radius {
            Some(r) if r.is_finite() && r >= WIDTH + 2.5 => r * tangent,
            Some(_) => return Err(invalid(format!("Minimum radius at P{label} is 6 m"))),
            None => (25. * tangent).min(free).max((WIDTH + 2.5) * tangent),
        };
        turns[i] = turn;
    }
    // The last arc returns to the tangent point on the first edge.
    cuts[n] = cuts[0];
    turns[n] = turns[0];
    let mut result = vec![];
    let mut s = 0.;
    for (i, edge) in edges.iter().enumerate() {
        let length = edge.length - cuts[i] - cuts[i + 1];
        if length < 0.05 - 1e-8 {
            for k in [i, i + 1] {
                let k = k % n;
                if k >= first && radii.get(k - first).is_some_and(Option::is_some) {
                    let prev = (k + n - 1) % n;
                    let label = k + 1 - first;
                    let available =
                        (edges[prev].length - cuts[prev]).min(edges[k].length - cuts[k + 1]) - 0.05;
                    let limit = available / (turns[k].abs() * 0.5).tan();
                    if limit >= WIDTH + 2.5 {
                        let max = (limit * 100.).floor() / 100.;
                        return Err(invalid(format!(
                            "Radius at P{label} must be between 6 and {max:.2} m. Move the adjacent points apart for a wider turn"
                        )));
                    }
                }
            }
            return Err(invalid(format!(
                "Not enough space for the bend near point {}. Move the points apart or reduce the turn",
                i + 1
            )));
        }
        let [x, y] = edge.at(cuts[i]);
        if tangent(i).is_some() || tangent(i + 1).is_some() {
            let end = edge.at(edge.length - cuts[i + 1]);
            let curves = bezier::curves(
                [x, y],
                end,
                tangent(i),
                tangent(i + 1),
                !closed && i == 0,
                !closed && i + 1 == n,
            );
            for curve in curves {
                let start = s;
                bezier::compile(curve, &mut result, &mut s)?;
                record(start, s, curve);
            }
        } else {
            result.push(PlanGeometry {
                s,
                x,
                y,
                hdg: edge.heading,
                length,
                kind: PlanGeometryKind::Line,
            });
            bezier::record_primitive(*result.last().unwrap(), &mut record);
            s += length;
        }
        let turn = turns[i + 1];
        if turn != 0. {
            let curvature = (turn * 0.5).tan() / cuts[i + 1];
            let [x, y] = edge.at(edge.length - cuts[i + 1]);
            let length = turn / curvature;
            result.push(PlanGeometry {
                s,
                x,
                y,
                hdg: edge.heading,
                length,
                kind: PlanGeometryKind::Arc { curvature },
            });
            bezier::record_primitive(*result.last().unwrap(), &mut record);
            s += length;
        }
    }
    Ok(result)
}
