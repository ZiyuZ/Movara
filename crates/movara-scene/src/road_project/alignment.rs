//! A signed sagitta keeps the editable endpoints fixed as the user bends a road.
use super::{
    CoreError, Footprint, PlanGeometry, PlanGeometryKind, Pose3, Road, WIDTH, footprints_overlap,
    invalid,
};

pub(super) struct Corridor {
    pub id: i64,
    pub parent: Option<i64>,
    pub height: f64,
    pub curved: bool,
    parts: Vec<(Footprint, Pose3)>,
}

impl Corridor {
    pub fn intersects(&self, other: &Self) -> bool {
        (self.height - other.height).abs() < 5.0
            && self.parts.iter().any(|&(shape, pose)| {
                other
                    .parts
                    .iter()
                    .any(|&(b, p)| footprints_overlap(shape, pose, b, p))
            })
    }

    pub fn at_grade(&self) -> bool {
        self.height == 0.0 && !self.curved
    }
}

pub(super) fn build(road: &Road) -> Result<(PlanGeometry, Corridor), CoreError> {
    let id = road.id;
    let [x, y] = road.start;
    let dx = road.end[0] - x;
    let dy = road.end[1] - y;
    let chord = dx.hypot(dy);
    if !(10.0..=5000.0).contains(&chord) {
        return Err(invalid(format!("Road {id} must be 10 to 5000 m long")));
    }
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
    let width = f64::from(road.forward + road.reverse) * WIDTH;
    let offset = f64::from(road.reverse - road.forward) * WIDTH * 0.5;
    let mut parts = Vec::new();
    // Cover the annular strip with tangent boxes. Bound radial deviation by
    // 5 cm and use the outside radius to cover the joins between boxes.
    if curved {
        let outer = curvature.recip().abs() + width;
        let n = (turn.abs() * (outer / 0.4).sqrt()).ceil().max(1.0) as usize;
        let half_step = turn.abs() * 0.5 / n as f64;
        let shape = Footprint::Rectangle {
            length: 2.0 * outer * half_step.sin(),
            width: width + 2.0 * outer * (1.0 - half_step.cos()),
        };
        for i in 0..n {
            let delta = turn * (i as f64 + 0.5) / n as f64;
            let r = 2.0 * (delta * 0.5).sin() / curvature;
            let heading = hdg + delta;
            let pose = Pose3::planar(
                x + r * (hdg + delta * 0.5).cos() - offset * heading.sin(),
                y + r * (hdg + delta * 0.5).sin() + offset * heading.cos(),
                heading,
            );
            parts.push((shape, pose));
        }
    } else {
        let pose = Pose3::planar(
            x + dx / 2.0 - offset * dy / chord,
            y + dy / 2.0 + offset * dx / chord,
            hdg,
        );
        parts.push((Footprint::Rectangle { length, width }, pose));
    }
    Ok((
        geometry,
        Corridor {
            id,
            parent: road.branch_of,
            height: road.elevation,
            curved,
            parts,
        },
    ))
}
