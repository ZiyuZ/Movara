//! A signed sagitta keeps the editable endpoints fixed as the user bends a road.
use super::{
    CoreError, CubicPoly, Footprint, PlanGeometry, PlanGeometryKind, Pose3, Road, WIDTH,
    footprints_overlap, invalid,
};

pub(super) struct Corridor {
    pub id: i64,
    pub parent: Option<i64>,
    pub elevations: Vec<CubicPoly>,
    pub curved: bool,
    parts: Vec<Part>,
}

struct Part {
    shape: Footprint,
    pose: Pose3,
    low: f64,
    high: f64,
}

impl Corridor {
    pub fn intersects(&self, other: &Self) -> bool {
        self.parts.iter().any(|a| {
            other.parts.iter().any(|b| {
                a.low - b.high < 5.0
                    && b.low - a.high < 5.0
                    && footprints_overlap(a.shape, a.pose, b.shape, b.pose)
            })
        })
    }

    pub fn at_grade(&self) -> bool {
        self.elevations.is_empty() && !self.curved
    }
}

// Structural limits apply even when a draft is not yet runnable.
pub(super) fn chord_length(road: &Road) -> Result<f64, CoreError> {
    let id = road.id;
    if id <= 0 {
        return Err(invalid(format!("Road ID {id} must be positive")));
    }
    if !(1..=4).contains(&road.forward) || !(1..=4).contains(&road.reverse) {
        return Err(invalid(format!(
            "Road {id} needs 1 to 4 lanes per direction"
        )));
    }
    let [x, y] = road.start;
    let dx = road.end[0] - x;
    let dy = road.end[1] - y;
    let chord = dx.hypot(dy);
    if !(10.0..=5000.0).contains(&chord) {
        return Err(invalid(format!("Road {id} must be 10 to 5000 m long")));
    }
    Ok(chord)
}

pub(super) fn reference(road: &Road) -> Result<(PlanGeometry, Vec<CubicPoly>), CoreError> {
    let chord = chord_length(road)?;
    let id = road.id;
    let [x, y] = road.start;
    let dx = road.end[0] - x;
    let dy = road.end[1] - y;
    if road.elevation != 0.0 && !(5.0..=50.0).contains(&road.elevation) {
        return Err(invalid(format!(
            "Road {id} needs a deck height of 5 to 50 m"
        )));
    }
    let bend = road.bend;
    if bend.abs() > chord * 0.35 {
        return Err(invalid(format!("Road {id} bend exceeds 35% of its chord")));
    }
    let turn = -4.0 * (2.0 * bend / chord).atan();
    let hdg = dy.atan2(dx) - 0.5 * turn;
    let curvature = -8.0 * bend / (chord * chord + 4.0 * bend * bend);
    let curved = curvature.abs() >= 1e-12;
    let (kind, length) = if curved {
        let inside = if curvature > 0.0 {
            road.reverse
        } else {
            road.forward
        };
        if curvature.recip().abs() < f64::from(inside) * WIDTH + 6.0 {
            return Err(invalid(format!(
                "Road {id} curve too tight for its inside lanes"
            )));
        }
        (PlanGeometryKind::Arc { curvature }, turn / curvature)
    } else {
        (PlanGeometryKind::Line, chord)
    };
    let geometry = PlanGeometry {
        s: 0.0,
        x,
        y,
        hdg,
        length,
        kind,
    };
    Ok((geometry, profile(road, length)?))
}

pub(super) fn build(road: &Road) -> Result<(PlanGeometry, Corridor), CoreError> {
    let (geometry, elevations) = reference(road)?;
    let id = road.id;
    let PlanGeometry {
        x,
        y,
        hdg,
        length,
        kind,
        ..
    } = geometry;
    let curvature = match kind {
        PlanGeometryKind::Arc { curvature } => curvature,
        _ => 0.0,
    };
    let curved = curvature != 0.0;
    let width = f64::from(road.forward + road.reverse) * WIDTH;
    let offset = f64::from(road.reverse - road.forward) * WIDTH * 0.5;
    let mut parts = Vec::new();
    // Each polynomial is monotone. Bound the entire road width and height
    // over each interval, including the edges of skew crossings.
    let ground = [constant(0.0, 0.0)];
    let sections = if elevations.is_empty() {
        &ground[..]
    } else {
        &elevations
    };
    for (index, poly) in sections.iter().enumerate() {
        let end = sections.get(index + 1).map_or(length, |next| next.s0);
        let span = end - poly.s0;
        // Limit each ramp box's vertical range to 10 cm (peak grade is
        // 1.5 times the average). Keep arc deviation below 5 cm.
        let mut count = (15.0 * (poly.eval(end) - poly.a).abs()).ceil().max(1.0);
        if curved {
            let outer = curvature.recip().abs() + width;
            count = count.max((span * curvature.abs() * (outer / 0.4).sqrt()).ceil());
        }
        for i in 0..count as usize {
            let start = poly.s0 + span * i as f64 / count;
            let stop = poly.s0 + span * (i + 1) as f64 / count;
            let mid = (start + stop) * 0.5;
            let delta = if curved { curvature * mid } else { 0.0 };
            let heading = hdg + delta;
            let (r, shape) = if curved {
                let outer = curvature.recip().abs() + width;
                let half_step = curvature.abs() * (stop - start) * 0.5;
                (
                    2.0 * (delta * 0.5).sin() / curvature,
                    Footprint::Rectangle {
                        length: 2.0 * outer * half_step.sin(),
                        width: width + 2.0 * outer * (1.0 - half_step.cos()),
                    },
                )
            } else {
                (
                    mid,
                    Footprint::Rectangle {
                        length: stop - start,
                        width,
                    },
                )
            };
            let pose = Pose3::planar(
                x + r * (hdg + delta * 0.5).cos() - offset * heading.sin(),
                y + r * (hdg + delta * 0.5).sin() + offset * heading.cos(),
                heading,
            );
            let a = poly.eval(start);
            let b = poly.eval(stop);
            parts.push(Part {
                shape,
                pose,
                low: a.min(b),
                high: a.max(b),
            });
        }
    }
    Ok((
        geometry,
        Corridor {
            id,
            parent: road.branch_of,
            elevations,
            curved,
            parts,
        },
    ))
}

fn constant(s0: f64, a: f64) -> CubicPoly {
    CubicPoly {
        s0,
        a,
        b: 0.0,
        c: 0.0,
        d: 0.0,
    }
}

fn profile(road: &Road, length: f64) -> Result<Vec<CubicPoly>, CoreError> {
    let h = road.elevation;
    let ramp = road.ramp_length;
    if ramp == 0.0 {
        return Ok(if h == 0.0 {
            vec![]
        } else {
            vec![constant(0.0, h)]
        });
    }
    // z = h (3t² - 2t³) joins both flats with zero slope. Peak slope
    // occurs at t = 1/2 and must stay at or below 10%.
    if h == 0.0 {
        return Err(invalid(format!(
            "Road {} needs a raised deck for ramps",
            road.id
        )));
    }
    if ramp < 15.0 * h {
        return Err(invalid(format!(
            "Road {} needs at least {:.2} m per ramp for a maximum grade of 10%",
            road.id,
            15.0 * h
        )));
    }
    if 2.0 * ramp > length {
        return Err(invalid(format!(
            "Road {} must be at least {:.2} m long to fit both ramps",
            road.id,
            2.0 * ramp
        )));
    }
    let c = 3.0 * h / ramp.powi(2);
    let d = -2.0 * h / ramp.powi(3);
    let mut sections = vec![CubicPoly {
        c,
        d,
        ..constant(0.0, 0.0)
    }];
    if 2.0 * ramp < length {
        sections.push(constant(ramp, h));
    }
    sections.push(CubicPoly {
        c: -c,
        d: -d,
        ..constant(length - ramp, h)
    });
    Ok(sections)
}
