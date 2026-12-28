//! Validate road axes and pair the two halves of divided roads.
use super::*;
use std::collections::BTreeMap;

pub(crate) fn validate_axis(r: &AuthoredRoad) -> Result<[(f64, f64); 2], CoreError> {
    let s = &r.lane_sections[0];
    let paint = |l: &crate::model::AuthoredLane| {
        l.road_marks.first().is_some_and(|m| m.s_offset == 0.)
            && l.road_marks
                .windows(2)
                .all(|w| w[0].s_offset < w[1].s_offset && w[1].s_offset < r.length)
    };
    let standard = |lanes: &[crate::model::AuthoredLane], sign: i32| {
        let outer = lanes.len() - usize::from(section::has_walk(lanes));
        let strip = lanes[..outer]
            .last()
            .map(|l| l.lane_type.as_str())
            .filter(|kind| matches!(*kind, "biking" | "shoulder"));
        // An optional buffer can protect either a cycleway or a sidewalk
        // from long vehicles on a bend. It is never a driving lane.
        let inside = outer - usize::from(strip.is_some());
        let border = inside >= 2 && lanes[inside - 1].lane_type == "border";
        let motor = inside - usize::from(border);
        (r.roundabout || motor <= crate::MAX_DRIVING_LANES)
            && lanes.iter().enumerate().all(|(i, l)| {
                let walk = i + 1 == lanes.len() && section::has_walk(lanes);
                l.id == sign * (i as i32 + 1)
                    && l.lane_type
                        == if walk {
                            "sidewalk"
                        } else if i + 1 == outer
                            && let Some(kind) = strip
                        {
                            kind
                        } else if border && i + 1 == inside {
                            "border"
                        } else {
                            "driving"
                        }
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
        || r.signals.iter().any(|s| {
            s.dynamic
                || s.approach.is_some()
                || !matches!(s.orientation.as_str(), "+" | "-")
                || !(matches!(
                    (s.signal_type.as_str(), s.value),
                    ("274", Some(_)) | ("278", None)
                ) || (s.value.is_none()
                    && crate::model::BoardFace::decode(&s.signal_type).is_some()))
        })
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
        return Err(invalid(format!("Road {} is not a local road axis", r.id)));
    }
    for l in s.left.iter().chain(&s.right) {
        let expected = section::widths(&l.lane_type, &section::controls(&l.widths), r.length)?;
        if !expected
            .iter()
            .zip(&l.widths)
            .all(|(a, b)| b.b == 0. && (a.c - b.c).abs() < 1e-8 && (a.d - b.d).abs() < 1e-8)
        {
            return Err(invalid("Road widths must match their control stations"));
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
        crate::compile::roundabout::validate(r)?;
    }
    profile::validate(r)?;
    tapers::validate(r)?;
    let guided = !r.control_points.is_empty();
    if guided || !r.corner_radii.is_empty() || !r.tangents.is_empty() {
        let expected =
            crate::compile::editable_geometry(&r.control_points, &r.corner_radii, &r.tangents)?;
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
            return Err(invalid("Invalid local road segment"));
        }
        if let Some((px, py, ph, at)) = previous {
            let turn: f64 = g.hdg - ph;
            if (g.x - px).hypot(g.y - py) > 1e-7
                || turn.sin().atan2(turn.cos()).abs() > 1e-8
                || (g.s - at).abs() > 1e-8
            {
                return Err(invalid("Road segments must share an endpoint and tangent"));
            }
        } else if g.s != 0. {
            return Err(invalid("Road must start at station zero"));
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

pub(super) struct Axis {
    pub reverse: usize,
    pub half: f64,
    pub heading: f64,
}
pub(super) struct Hit {
    pub at: f64,
    pub median_offset: f64,
    pub station: f64,
    pub other: f64,
    pub xy: [f64; 2],
    pub heading: f64,
}

pub(super) enum Member {
    Forward(Axis),
    Reverse,
    UnpairedGeometry,
}

pub(super) fn divided_axes(
    layout: &ProjectLayout,
    roads: &[&AuthoredRoad],
) -> Result<BTreeMap<usize, Member>, CoreError> {
    let mut result = BTreeMap::new();
    let member = |id: &str| roads.iter().position(|r| r.id == id);
    for group in &layout.divided_roads {
        let (f, r) = match (member(&group.forward), member(&group.reverse)) {
            (Some(f), Some(r)) => (f, r),
            (Some(k), None) | (None, Some(k)) => {
                // An edit may make one member ineligible for intersection.
                // Never create a junction on the remaining direction alone.
                result.insert(k, Member::UnpairedGeometry);
                continue;
            }
            (None, None) => continue,
        };
        let forward = roads[f];
        if !group.median.is_finite()
            || group.median <= 0.
            || f == r
            || result.contains_key(&f)
            || result.contains_key(&r)
            || forward.auto_junctions
            || roads[r].auto_junctions
        {
            return Err(invalid("Invalid divided road membership"));
        }
        result.insert(
            f,
            Member::Forward(Axis {
                reverse: r,
                half: group.median * 0.5,
                heading: forward.geometries[0].hdg,
            }),
        );
        result.insert(r, Member::Reverse);
    }
    Ok(result)
}

impl Axis {
    pub fn median(&self, forward: &AuthoredRoad) -> AuthoredRoad {
        let mut median = forward.clone();
        let (sn, cs) = self.heading.sin_cos();
        for g in &mut median.geometries {
            g.x -= sn * self.half;
            g.y += cs * self.half;
        }
        median
    }

    pub fn reverse_station(
        &self,
        station: f64,
        median: &AuthoredRoad,
        reverse: &AuthoredRoad,
    ) -> Result<f64, CoreError> {
        let (sn, cs) = self.heading.sin_cos();
        let other = reverse.length - station;
        if station <= 0. || station >= median.length || other <= 0. || other >= reverse.length {
            return Err(invalid(
                "Move the crossing away from the end of the divided road",
            ));
        }
        let p = median.eval_reference_line(station)?;
        let q = reverse.eval_reference_line(other)?;
        if (q.position.x - p.position.x + sn * self.half)
            .hypot(q.position.y - p.position.y - cs * self.half)
            > 0.05
            || (q.position.z - p.position.z).abs() > 1e-5
            || (q.heading - p.heading).cos() > -1. + 1e-6
        {
            return Err(invalid(
                "Align both carriageways and their elevations at the crossing",
            ));
        }
        Ok(other)
    }

    pub fn crossings(
        &self,
        road: &AuthoredRoad,
        forward: &AuthoredRoad,
        roads: &[&AuthoredRoad],
    ) -> Result<Vec<Hit>, CoreError> {
        let reverse = roads[self.reverse];
        let median = self.median(forward);
        let (sn, cs) = self.heading.sin_cos();
        let mut hits = crossings(road, &median)?;
        // A branch may terminate on the near inner edge, at the median,
        // or on its far edge. Project its endpoint tangent onto the median.
        for (s, sign) in [(0., -1.), (road.length, 1.)] {
            let p = road.eval_reference_line(s)?;
            let origin = median.geometries[0];
            let (x, y) = (p.position.x - origin.x, p.position.y - origin.y);
            let lateral = y * cs - x * sn;
            let angle = p.heading - self.heading;
            if lateral.abs() > self.half + 1e-6 || angle.sin().abs() < 1e-6 {
                continue;
            }
            let delta = -lateral / angle.sin();
            let t = x * cs + y * sn + delta * angle.cos();
            if t <= 0. || t >= median.length {
                continue;
            }
            if let Some(hit) = hits
                .iter_mut()
                .find(|h| (h[0] - s).abs() <= delta.abs() + 0.05)
            {
                hit[0] = s;
            } else if delta * sign > 0. {
                hits.push([s, t]);
            }
        }
        hits.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut result = vec![];
        for [at, station] in hits {
            let approach = road.eval_reference_line(at)?;
            let heading = approach.heading;
            let angle = heading - self.heading;
            if profile::separate(road, forward, at, station, angle)? {
                continue;
            }
            if angle.sin().abs() < 45_f64.to_radians().sin() - 1e-8 {
                return Err(invalid("Cross roads at an angle of at least 45°"));
            }
            let other = self.reverse_station(station, &median, reverse)?;
            let p = median.eval_reference_line(station)?;
            // Keep the authored endpoint station for the three-way topology,
            // but measure curb setbacks from the centre of the median.
            let median_offset = (p.position.x - approach.position.x) * heading.cos()
                + (p.position.y - approach.position.y) * heading.sin();
            result.push(Hit {
                at,
                median_offset,
                station,
                other,
                heading,
                xy: [p.position.x, p.position.y],
            });
        }
        Ok(result)
    }
}

#[test]
fn an_apron_between_the_last_motor_lane_and_the_walkway_is_not_a_motor_lane() {
    let mut road = crate::straight_road(1, [0., 0.], [100., 0.], true).unwrap();
    let mut buffer = lane(-2, true);
    buffer.lane_type = "border".into();
    buffer.widths[0].a = 1.24;
    let side = &mut road.lane_sections[0].right;
    side[1].id = -3;
    side.insert(1, buffer.clone());
    validate_axis(&road).unwrap();
    assert_eq!(section::counts(&road), [1, 1]);
    let right = &road.lane_sections[0].right;
    assert_eq!(
        section::carriageway(right, 20.),
        right[0].widths[0].a + 1.24
    );
    // Neither an island by itself nor a border between motor lanes
    // is a conventional outer strip.
    let side = &mut road.lane_sections[0].right;
    side[2].id = -4;
    side.insert(2, lane(-3, true));
    assert!(validate_axis(&road).is_err());
    buffer.id = -1;
    road.lane_sections[0].right = vec![buffer];
    assert!(validate_axis(&road).is_err());
}
