//! Resize a junction with orthogonal, tangent turns by moving its cuts.
//! Each approach loses d metres, each through link gains 2d and each
//! quarter circle gains d in radius. No source road is split or renumbered.
use super::*;
use movara_core::road_layout::{
    LinkElementType, OutlinePoint, PavementKind, PlanGeometryKind as Kind,
};

#[derive(Clone, Copy)]
enum Part {
    Approach(bool),
    Through,
    Turn,
}

fn part(r: &AuthoredRoad, id: &str) -> Option<Part> {
    if r.junction_id.as_deref() == Some(id) {
        return Some(
            if r.geometries
                .iter()
                .any(|g| matches!(g.kind, Kind::Arc { .. }))
            {
                Part::Turn
            } else {
                Part::Through
            },
        );
    }
    for (front, link) in [(true, &r.predecessor), (false, &r.successor)] {
        if link
            .as_ref()
            .is_some_and(|t| t.element_type == LinkElementType::Junction && t.element_id == id)
        {
            return Some(Part::Approach(front));
        }
    }
    None
}
impl RoadProject {
    /// Current, minimum and maximum reference radius, in metres.
    pub fn terminal_radius(&self, id: &str) -> Option<[f64; 3]> {
        limits(self.layout(), id)
    }
}
fn limits(layout: &ProjectLayout, id: &str) -> Option<[f64; 3]> {
    layout.junctions.iter().find(|j| j.id == id && !j.direct)?;
    let mut radius = f64::INFINITY;
    let mut remaining = f64::INFINITY;
    let mut min = 8.0_f64;
    let mut arms = 0;
    for r in &layout.roads {
        let Some(p) = part(r, id) else {
            continue;
        };
        if r.auto_junctions
            || (!matches!(p, Part::Approach(_)) && !r.reference_base.is_empty())
            || r.lane_sections.len() != 1
            || r.temporary_lanes.is_some()
            || !r.lane_offsets.is_empty()
            || !r.bank_angles.is_empty()
            || !r.elevations.is_empty()
            || r.types.len() > 1
            || !r.signal_references.is_empty()
            || !r.infrastructure.is_empty()
        {
            return None;
        }
        let s = &r.lane_sections[0];
        for l in s.left.iter().chain(&s.right).chain(&s.center) {
            if !l.width_controls.is_empty()
                || !l.tapers.is_empty()
                || l.seam_width.is_some()
                || !l.speeds.is_empty()
                || l.properties != Default::default()
                || l.road_marks
                    .iter()
                    .any(|m| !m.lines.is_empty() || !m.sway.is_empty())
                || (l.lane_type != "shoulder"
                    && l.widths
                        .iter()
                        .any(|w| w.s0 != 0. || w.b != 0. || w.c != 0. || w.d != 0.))
            {
                return None;
            }
        }
        match p {
            Part::Approach(front) => {
                let source = if r.reference_base.is_empty() {
                    &r.geometries
                } else {
                    &r.reference_base
                };
                let g = if front {
                    source.first()?
                } else {
                    source.last()?
                };
                if !r.reference_base.is_empty() || r.reference_controls != initial_controls(r) {
                    let free = if front {
                        r.reference_controls.first().map(|p| p.s)
                    } else {
                        r.reference_controls.last().map(|p| r.length - p.s)
                    };
                    if let Some(space) = free {
                        remaining = remaining.min(space - 1.);
                    }
                }
                if g.kind != Kind::Line
                    || source
                        .iter()
                        .any(|g| !matches!(g.kind, Kind::Line | Kind::Arc { .. }))
                    || r.junction_id.is_some()
                    || r.objects.iter().any(|o| {
                        !matches!(
                            o.pavement,
                            Some(PavementKind::Gore | PavementKind::StopLine)
                        )
                    })
                {
                    return None;
                }
                remaining = remaining.min(g.length - 4.);
                arms += 1;
            }
            Part::Through => {
                if r.geometries.len() != 1 || r.geometries[0].kind != Kind::Line {
                    return None;
                }
            }
            Part::Turn => {
                let mut turns = 0;
                for g in &r.geometries {
                    match g.kind {
                        Kind::Arc { curvature }
                            if (g.length * curvature.abs() - std::f64::consts::FRAC_PI_2).abs()
                                < 1e-6 =>
                        {
                            radius = radius.min(1. / curvature.abs());
                            turns += 1;
                        }
                        Kind::Line => {}
                        _ => return None,
                    }
                }
                if turns != 1 {
                    return None;
                }
                let width = s
                    .right
                    .iter()
                    .map(|l| l.widths.first().map_or(0., |w| w.a))
                    .sum::<f64>();
                min = min.max(width + 2.);
            }
        }
    }
    (arms >= 3
        && radius.is_finite()
        && radius + 1e-7 >= min
        && radius <= 50. + 1e-7
        && remaining >= -1e-7)
        .then_some([radius, min, (radius + remaining.max(0.)).min(50.)])
}

pub(super) fn resize(
    layout: &mut ProjectLayout,
    id: &str,
    radius: f64,
    undo: &mut Inverse,
) -> Result<(), CoreError> {
    let [current, min, max] = limits(layout, id)
        .ok_or_else(|| invalid("Select an orthogonal junction with tangent turns"))?;
    if !(min..=max).contains(&radius) {
        return Err(invalid("Turn radius exceeds the available approach length"));
    }
    let d = radius - current;
    for (i, r) in layout.roads.iter_mut().enumerate() {
        let Some(p) = part(r, id) else {
            continue;
        };
        undo.push(HistoryOp::AddRoad {
            road: Box::new(r.clone()),
            index: Some(i),
        });
        undo.push(HistoryOp::RemoveRoad { id: r.id.clone() });
        // Move the cut on the original approach, then fit the edited
        // anchors again. Their positions stay fixed in world space.
        let reshaped = !r.reference_base.is_empty();
        let anchors = if let Part::Approach(front) = p
            && (reshaped || r.reference_controls != initial_controls(r))
        {
            let mut points = r.reference_controls.clone();
            if front {
                for point in &mut points {
                    point.s -= d;
                }
            }
            if reshaped {
                r.geometries = std::mem::take(&mut r.reference_base);
            }
            Some(points)
        } else {
            None
        };
        let old = r.length;
        let mut g = r.geometries[0];
        let offset = match p {
            Part::Approach(true) => d,
            Part::Approach(false) => 0.,
            _ => -d,
        };
        let (mut x, mut y, mut h) = (
            g.x + offset * g.hdg.cos(),
            g.y + offset * g.hdg.sin(),
            g.hdg,
        );
        let approach_end = match p {
            Part::Approach(true) => 0,
            _ => r.geometries.len() - 1,
        };
        let mut station = 0.;
        for (n, part) in r.geometries.iter_mut().enumerate() {
            g = *part;
            g.s = station;
            g.x = x;
            g.y = y;
            g.hdg = h;
            match p {
                Part::Approach(_) if n == approach_end => g.length -= d,
                Part::Through => g.length += 2. * d,
                Part::Turn => {
                    if let Kind::Arc { curvature: k } = g.kind {
                        let curve = k.signum() / (1. / k.abs() + d);
                        g.length *= k / curve;
                        g.kind = Kind::Arc { curvature: curve };
                    }
                }
                _ => {}
            }
            if let Kind::Arc { curvature: k } = g.kind {
                let end = h + g.length * k;
                x += (end.sin() - h.sin()) / k;
                y += (h.cos() - end.cos()) / k;
                h = end;
            } else {
                x += g.length * h.cos();
                y += g.length * h.sin();
            }
            *part = g;
            station += g.length;
        }
        r.length = station;
        let section = &mut r.spec.lane_sections[0];
        for l in section
            .left
            .iter_mut()
            .chain(&mut section.right)
            .chain(&mut section.center)
        {
            for w in &mut l.spec.widths {
                if matches!(p, Part::Through) && w.s0 > 0. {
                    w.s0 += d;
                }
                if matches!(p, Part::Turn) {
                    // A shoulder on the straight portion stays attached to its mouth.
                    if l.spec.id > 0 && r.spec.geometries.len() > 1 {
                        if w.s0 > 0. && r.spec.geometries.last().unwrap().kind == Kind::Line {
                            w.s0 += station - old;
                        }
                        continue;
                    }
                    let factor = old / r.spec.length;
                    w.s0 /= factor;
                    w.b *= factor;
                    w.c *= factor.powi(2);
                    w.d *= factor.powi(3);
                }
            }
            for m in &mut l.road_marks {
                if m.s_offset == 0. {
                    continue;
                }
                match p {
                    Part::Approach(front) if front || m.s_offset >= old - 30. => m.s_offset -= d,
                    Part::Approach(_) => {}
                    _ => m.s_offset *= station / old,
                }
            }
        }
        if let Part::Approach(front) = p {
            for signal in &mut r.signals {
                if front || signal.s >= old - 5. {
                    signal.s -= d;
                }
            }
            for o in &mut r.objects {
                if front || o.pavement == Some(PavementKind::StopLine) {
                    o.s -= d;
                    for q in o
                        .outlines
                        .iter_mut()
                        .flat_map(|outline| &mut outline.points)
                    {
                        if let OutlinePoint::Road { s, .. } = q {
                            *s -= d;
                        }
                    }
                }
            }
        }
        r.reference_controls = initial_controls(r);
        if let Some(points) = anchors {
            if reshaped {
                reference::rebuild(r, points)?;
            } else {
                r.reference_controls = points;
            }
        }
    }
    Ok(())
}
