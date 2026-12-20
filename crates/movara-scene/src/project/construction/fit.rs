//! Infer one unambiguous flat alignment. Original vertices remain in the project.
use super::*;
use serde::Serialize;

type Point = [f64; 2];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FitReport {
    pub tolerance_m: f64,
    pub max_vertex_error_m: f64,
    pub radius_m: Option<f64>,
}

fn frame(points: &[Point]) -> Result<(f64, f64, Vec<Point>), CoreError> {
    let [first, .., last] = points else {
        return Err(invalid("Expected at least two XY points"));
    };
    if !points.iter().flatten().all(|v| v.is_finite()) || points.windows(2).any(|w| w[0] == w[1]) {
        return Err(invalid("Expected finite points with nonzero segments"));
    }
    let dx = last[0] - first[0];
    let dy = last[1] - first[1];
    let chord = dx.hypot(dy);
    if !(1.0..=5000.0).contains(&chord) {
        return Err(invalid("Expected an open road with a 1 to 5000 m chord"));
    }
    let local = points
        .iter()
        .map(|p| {
            let x = p[0] - first[0];
            let y = p[1] - first[1];
            [
                (dx * x + dy * y) / chord - chord * 0.5,
                (dx * y - dy * x) / chord,
            ]
        })
        .collect::<Vec<_>>();
    if local.windows(2).any(|w| w[1][0] <= w[0][0]) {
        return Err(invalid("Non-monotone road, split the input at reversals"));
    }
    Ok((chord, dy.atan2(dx), local))
}

// The centre of an endpoint-constrained circle lies on the chord bisector.
// Least squares for x² + y² - (chord/2)² = 2 y centre_y.
fn arc(
    points: &[Point],
    local: &[Point],
    chord: f64,
    heading: f64,
) -> Result<(PlanGeometry, f64), CoreError> {
    let half = 0.5 * chord;
    let mut numerator = 0.;
    let mut denominator = 0.;
    for &[x, y] in &local[1..local.len() - 1] {
        numerator += y * (x * x + y * y - half * half);
        denominator += 2. * y * y;
    }
    let centre = numerator / denominator;
    let radius = half.hypot(centre);
    if !radius.is_finite() || centre == 0. || radius < WIDTH + 6. || radius > 1e12 {
        return Err(invalid(
            "Expected a nondegenerate arc shorter than half a circle with sufficient lane clearance",
        ));
    }
    let turn = 2. * half.atan2(centre.abs()) * centre.signum();
    let mut error: f64 = 0.;
    let mut last = None;
    for &[x, y] in local {
        let angle = x.atan2((centre - y) * centre.signum());
        if last.is_some_and(|prev| angle <= prev) || (centre - y) * centre.signum() <= 0. {
            return Err(invalid("Point order does not follow a single minor arc"));
        }
        last = Some(angle);
        error = error.max((x.hypot(y - centre) - radius).abs());
    }
    Ok((
        PlanGeometry {
            s: 0.,
            x: points[0][0],
            y: points[0][1],
            hdg: heading - turn * 0.5,
            length: turn.abs() * radius,
            kind: PlanGeometryKind::Arc {
                curvature: centre.signum() / radius,
            },
        },
        error,
    ))
}

fn road(
    id: i64,
    points: &[Point],
    g: PlanGeometry,
    crossing: bool,
) -> Result<AuthoredRoad, CoreError> {
    let mut road = straight_road(id, points[0], points[points.len() - 1], crossing)?;
    road.geometries = vec![g];
    road.length = g.length;
    Ok(road)
}

/// Authored points explicitly request an arc. A measured polyline needs additional evidence.
pub fn curved_road(
    id: i64,
    start: Point,
    through: Point,
    end: Point,
    crossing: bool,
) -> Result<AuthoredRoad, CoreError> {
    let points = [start, through, end];
    let (length, heading, local) = frame(&points)?;
    let (g, _) = arc(&points, &local, length, heading)?;
    road(id, &points, g, crossing)
}

pub(crate) fn fit_road(
    points: &[Point],
    tolerance_m: f64,
) -> Result<(AuthoredRoad, FitReport), CoreError> {
    if !tolerance_m.is_finite() || tolerance_m < 0. {
        return Err(invalid("Expected a non-negative fit tolerance in metres"));
    }
    let (length, heading, local) = frame(points)?;
    let line_error = local.iter().map(|p| p[1].abs()).fold(0., f64::max);
    let (geometry, max_vertex_error_m, radius_m) = if line_error <= tolerance_m {
        (
            PlanGeometry {
                s: 0.,
                x: points[0][0],
                y: points[0][1],
                hdg: heading,
                length,
                kind: PlanGeometryKind::Line,
            },
            line_error,
            None,
        )
    } else {
        if points.len() < 5 {
            return Err(invalid(
                "Need at least five measured vertices to infer a circular arc",
            ));
        }
        let (g, error) = arc(points, &local, length, heading)?;
        if error > tolerance_m {
            return Err(invalid(format!(
                "No single line or arc fits within {tolerance_m} m (arc error {error} m). Split the source at changes of curvature"
            )));
        }
        let PlanGeometryKind::Arc { curvature } = g.kind else {
            unreachable!()
        };
        (g, error, Some(curvature.abs().recip()))
    };
    Ok((
        road(1, points, geometry, false)?,
        FitReport {
            tolerance_m,
            max_vertex_error_m,
            radius_m,
        },
    ))
}

/// Continue the last tangent to a new endpoint with a line or a minor arc.
pub(crate) fn extend_road(road: &mut AuthoredRoad, end: Point) -> Result<(), CoreError> {
    let g = fit_extension(road, false, end)?;
    road.length += g.length;
    road.geometries.push(g);
    Ok(())
}

pub(crate) fn prepend_road(road: &mut AuthoredRoad, start: Point) -> Result<(), CoreError> {
    let head = fit_extension(road, true, start)?;
    for part in &mut road.geometries {
        part.s += head.length;
    }
    road.length += head.length;
    road.geometries.insert(0, head);
    Ok(())
}

pub(crate) fn fit_extension(
    road: &AuthoredRoad,
    front: bool,
    start: Point,
) -> Result<PlanGeometry, CoreError> {
    if !front {
        let a = road.eval_reference_line(road.length)?;
        return tangent([a.position.x, a.position.y], a.heading, start, road.length);
    }
    let first = road
        .geometries
        .first()
        .ok_or_else(|| invalid("Missing road geometry"))?;
    let mut head = tangent(
        [first.x, first.y],
        first.hdg + std::f64::consts::PI,
        start,
        0.,
    )?;
    head.x = start[0];
    head.y = start[1];
    head.hdg = first.hdg;
    if let PlanGeometryKind::Arc { curvature } = head.kind {
        head.hdg += curvature * head.length;
        head.kind = PlanGeometryKind::Arc {
            curvature: -curvature,
        };
    }
    Ok(head)
}

fn tangent(a: Point, heading: f64, end: Point, station: f64) -> Result<PlanGeometry, CoreError> {
    let dx = end[0] - a[0];
    let dy = end[1] - a[1];
    let chord = dx.hypot(dy);
    if !(1.0..=5000.0).contains(&chord) {
        return Err(invalid("Expected an extension with a 1 to 5000 m chord"));
    }
    let (s, c) = heading.sin_cos();
    let (along, across) = (dx * c + dy * s, dy * c - dx * s);
    if along <= 1e-9 {
        return Err(invalid(
            "Extend ahead of the final tangent, using arcs under 180°",
        ));
    }
    // The turn is twice the signed angle between the tangent and the chord.
    let (length, kind) = if across.abs() < 1e-9 || 2. * across.abs() < 1e-12 * chord.powi(2) {
        (chord, PlanGeometryKind::Line)
    } else {
        let curvature = 2. * across / chord.powi(2);
        if curvature.abs() > 1. / (WIDTH + 6.) {
            return Err(invalid("Extension radius must be at least 9.5 m"));
        }
        (
            2. * across.atan2(along) / curvature,
            PlanGeometryKind::Arc { curvature },
        )
    };
    Ok(PlanGeometry {
        s: station,
        x: a[0],
        y: a[1],
        hdg: heading,
        length,
        kind,
    })
}
