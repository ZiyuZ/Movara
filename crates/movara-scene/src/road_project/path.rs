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
    if points.len() < 2 {
        return Err(invalid("A road needs two control points"));
    }
    if !radii.is_empty() && radii.len() != points.len() - 2 {
        return Err(invalid(
            "Expected one radius or null per interior control point",
        ));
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
    for i in 1..edges.len() {
        let a = &edges[i - 1];
        let b = &edges[i];
        let angle = b.heading - a.heading;
        let turn = angle.sin().atan2(angle.cos());
        let radius = radii.get(i - 1).copied().flatten();
        if turn.abs() < 1e-9 {
            if radius.is_some() {
                return Err(invalid(format!("Clear the radius on straight point P{i}")));
            }
            continue;
        }
        let tangent = (0.5 * turn.abs()).tan();
        // Prefer a generous radius, sharing the segment between adjacent corners.
        let free = a.length.min(b.length) * 0.45;
        cuts[i] = match radius {
            Some(r) if r.is_finite() && r >= WIDTH + 2.5 => r * tangent,
            Some(_) => return Err(invalid(format!("Minimum radius at P{i} is 6 m"))),
            None => (25. * tangent).min(free).max((WIDTH + 2.5) * tangent),
        };
        turns[i] = turn;
    }
    let mut result = vec![];
    let mut s = 0.;
    for (i, edge) in edges.iter().enumerate() {
        let length = edge.length - cuts[i] - cuts[i + 1];
        if length < 0.05 - 1e-8 {
            for k in [i, i + 1] {
                if k > 0 && radii.get(k - 1).is_some_and(Option::is_some) {
                    let available = (edges[k - 1].length - cuts[k - 1])
                        .min(edges[k].length - cuts[k + 1])
                        - 0.05;
                    let limit = available / (turns[k].abs() * 0.5).tan();
                    if limit >= WIDTH + 2.5 {
                        let max = (limit * 100.).floor() / 100.;
                        return Err(invalid(format!(
                            "Radius at P{k} must be between 6 and {max:.2} m. Move the adjacent points apart for a wider turn"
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
        result.push(PlanGeometry {
            s,
            x,
            y,
            hdg: edge.heading,
            length,
            kind: PlanGeometryKind::Line,
        });
        s += length;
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
            s += length;
        }
    }
    Ok(result)
}
