use super::*;
pub(crate) fn validate_axis(r: &RoadSpec) -> Result<[(f64, f64); 2], CoreError> {
    let s = &r.lane_sections[0];
    let paint = |l: &movara_core::road_layout::LaneSpec| {
        l.road_marks.first().is_some_and(|m| m.s_offset == 0.)
            && l.road_marks
                .windows(2)
                .all(|w| w[0].s_offset < w[1].s_offset && w[1].s_offset < r.length)
    };
    let standard = |lanes: &[movara_core::road_layout::LaneSpec], sign: i32| {
        (r.roundabout || lanes.len() <= 4 + usize::from(section::has_walk(lanes)))
            && lanes.iter().enumerate().all(|(i, l)| {
                let walk = i + 1 == lanes.len() && section::has_walk(lanes);
                l.id == sign * (i as i32 + 1)
                    && l.lane_type == if walk { "sidewalk" } else { "driving" }
                    && l.predecessors.is_empty()
                    && l.successors.is_empty()
                    && (walk || paint(l))
            })
    };
    if r.id.parse::<i64>().is_err()
        || r.lane_sections.len() != 1
        || !s.center.as_ref().is_some_and(paint)
        || section::counts(r) == [0, 0]
        || !standard(&s.left, 1)
        || !standard(&s.right, -1)
        || !r.right_hand_traffic
        || !r.bank_angles.is_empty()
        || !r.lateral_surface.is_flat()
        || !r.lane_offsets.is_empty()
        || !r.signals.is_empty()
        || !r.signal_references.is_empty()
        || !r.infrastructure.is_empty()
        || r.junction_id.is_some()
        || r.predecessor.is_some()
        || r.successor.is_some()
        || r.junction_crosswalk_width
            .is_some_and(|w| !(0.5..=12.).contains(&w))
        || r.objects
            .iter()
            .any(|o| o.object_type != "crosswalk" || !(0.5..=12.).contains(&o.width))
    {
        return Err(invalid(format!("Road {} is not a local street axis", r.id)));
    }
    for l in s.left.iter().chain(&s.right) {
        let expected = section::widths(&section::controls(&l.widths), r.length)?;
        if !expected
            .iter()
            .zip(&l.widths)
            .all(|(a, b)| b.b == 0. && (a.c - b.c).abs() < 1e-8 && (a.d - b.d).abs() < 1e-8)
        {
            return Err(invalid("Street widths must match their control stations"));
        }
        if closed(r) && (expected[0].a - expected.last().unwrap().a).abs() > 1e-7 {
            return Err(invalid("Match both widths at the loop seam"));
        }
    }
    if (!section::has_walk(&s.left) || !section::has_walk(&s.right))
        && (!r.objects.is_empty() || r.roundabout)
    {
        return Err(invalid(
            "A crossing needs public sidewalks on both sides of the approach",
        ));
    }
    if r.roundabout {
        crate::project::roundabout::validate(r)?;
    }
    profile::validate(r)?;
    tapers::validate(r)?;
    let guided = !r.control_points.is_empty();
    if guided || !r.corner_radii.is_empty() || !r.tangents.is_empty() {
        let expected = crate::road_project::editable_geometry(
            &r.control_points,
            &r.corner_radii,
            &r.tangents,
        )?;
        // Trigonometric functions can round differently on another platform.
        if expected.len() != r.geometries.len()
            || !expected.iter().zip(&r.geometries).all(|(&a, &b)| {
                (a.x - b.x).hypot(a.y - b.y) < 1e-7
                    && (a.s - b.s).abs() < 1e-7
                    && (a.hdg - b.hdg).abs() < 1e-9
                    && (a.length - b.length).abs() < 1e-7
                    && (curvature(a) - curvature(b)).abs() < 1e-12
                    && std::mem::discriminant(&a.kind) == std::mem::discriminant(&b.kind)
            })
        {
            return Err(invalid("Road geometry does not match its control points"));
        }
    }
    let min_chord = if guided { 1e-9 } else { 1. - 1e-7 };
    let min_radius = if guided { WIDTH + 2.5 } else { WIDTH + 6. };
    let mut bounds = [(f64::INFINITY, f64::NEG_INFINITY); 2];
    let mut previous: Option<(f64, f64, f64, f64)> = None;
    for &g in &r.geometries {
        let k = curvature(g).abs();
        if k > 0. {
            let inside = if curvature(g) > 0. { &s.left } else { &s.right };
            let max_span: f64 = inside
                .iter()
                .map(|l| {
                    l.widths
                        .iter()
                        .enumerate()
                        .filter_map(|(i, w)| {
                            let start = w.s0.max(g.s);
                            let end = l
                                .widths
                                .get(i + 1)
                                .map_or(r.length, |p| p.s0)
                                .min(g.s + g.length);
                            (start <= end).then(|| w.eval(start).max(w.eval(end)))
                        })
                        .fold(0., f64::max)
                })
                .sum();
            if max_span * k >= 1. - 1e-8 {
                return Err(invalid(
                    "The inside sidewalk folds. Increase the radius or narrow the lanes",
                ));
            }
        }
        let (x, y, hdg) = intersection::pose(g, g.length);
        let valid = match g.kind {
            PlanGeometryKind::Line => true,
            PlanGeometryKind::Arc { .. } => {
                (1e-12..=1. / min_radius + 1e-12).contains(&k)
                    && k * g.length < std::f64::consts::PI
            }
            _ => false,
        };
        if !valid || !(min_chord..=5000. + 1e-7).contains(&(x - g.x).hypot(y - g.y)) {
            return Err(invalid("Invalid local street segment"));
        }
        if let Some((px, py, ph, at)) = previous {
            let turn: f64 = g.hdg - ph;
            if (g.x - px).hypot(g.y - py) > 1e-7
                || turn.sin().atan2(turn.cos()).abs() > 1e-8
                || (g.s - at).abs() > 1e-8
            {
                return Err(invalid(
                    "Street segments must share an endpoint and tangent",
                ));
            }
        } else if g.s != 0. {
            return Err(invalid("Street must start at station zero"));
        }
        previous = Some((x, y, hdg, g.s + g.length));
        let sagitta = if k == 0. {
            0.
        } else {
            2. * (k * g.length / 4.).sin().powi(2) / k
        };
        let margin = section::span(r) + sagitta;
        for ((lo, hi), (a, b)) in bounds.iter_mut().zip([(g.x, x), (g.y, y)]) {
            *lo = lo.min(a.min(b) - margin);
            *hi = hi.max(a.max(b) + margin);
        }
    }
    Ok(bounds)
}
