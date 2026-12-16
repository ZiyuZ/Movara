//! Merge streets in the selected street's direction. Profiles are stored
//! in increasing reference station, even on a lane carrying reverse traffic.
use super::*;

// Each record covers the interval up to the next station. On reversal its new
// start is measured from the old interval end, not from its start.
fn reverse_steps<T>(values: &mut [T], length: f64, station: impl Fn(&mut T) -> &mut f64) {
    let mut end = length;
    for value in values.iter_mut().rev() {
        end = std::mem::replace(station(value), length - end);
    }
    values.reverse();
}

fn road_limits(r: &RoadSpec) -> Vec<RoadType> {
    let mut types = r.types.clone();
    if types.first().is_none_or(|t| t.s > 0.) {
        types.insert(
            0,
            RoadType {
                s: 0.,
                kind: "town".into(),
                speed: None,
            },
        );
    }
    types
}

// A lane override cannot revert to inheritance inside a single lane section.
// Where the old boundary disappears, preserve all effective speed changes.
fn complete_limits(r: &mut RoadSpec) -> Result<(), CoreError> {
    use movara_core::road_layout::RoadSpeed;
    let types = road_limits(r);
    let lanes = &mut r.lane_sections[0];
    for lane in lanes
        .left
        .iter_mut()
        .chain(&mut lanes.right)
        .filter(|l| l.lane_type == "driving")
    {
        let end = lane.speeds.first().map_or(r.length, |v| v.s_offset);
        let mut limits = vec![];
        for t in types.iter().take_while(|t| t.s < end) {
            let mps = match t.speed {
                Some(RoadSpeed::LimitMps(v)) => v,
                None | Some(RoadSpeed::Undefined) => {
                    movara_core::road_network::DEFAULT_SPEED_LIMIT_MPS
                }
                Some(RoadSpeed::Unlimited) => {
                    return Err(invalid("Set a finite road limit before merging"));
                }
            };
            limits.push(LaneSpeed { s_offset: t.s, mps });
        }
        lane.speeds.splice(..0, limits);
    }
    Ok(())
}

fn reverse(r: &mut RoadSpec, reverse_geometry: bool) -> Result<(), CoreError> {
    if reverse_geometry {
        let mut reversed = Vec::new();
        for &g in r.geometries.iter().rev() {
            let end = r.eval_reference_line(g.s + g.length)?;
            let mut back = g;
            back.x = end.position.x;
            back.y = end.position.y;
            back.s = (r.length - (g.s + g.length)).max(0.);
            back.hdg = end.heading + std::f64::consts::PI;
            if let PlanGeometryKind::Arc { curvature } = g.kind {
                back.kind = PlanGeometryKind::Arc {
                    curvature: -curvature,
                };
            }
            reversed.push(back);
        }
        r.geometries = reversed;
    }
    if !r.elevations.is_empty() {
        let pts = crate::vertical_profile(r)
            .into_iter()
            .rev()
            .map(|[s, z, g]| [r.length - s, z, -g])
            .collect();
        crate::road_project::profile::set(r, pts)?;
    }
    r.control_points.reverse();
    r.corner_radii.reverse();
    r.types = road_limits(r);
    reverse_steps(&mut r.types, r.length, |t| &mut t.s);
    let walks = r
        .objects
        .iter()
        .rev()
        .map(|w| [r.length - w.s, w.width])
        .collect::<Vec<_>>();
    section::set_crossings(r, r.junction_crosswalk_width, &walks)?;
    let section = &mut r.lane_sections[0];
    std::mem::swap(&mut section.left, &mut section.right);
    for lane in section.left.iter_mut().chain(&mut section.right) {
        lane.id = -lane.id;

        reverse_steps(&mut lane.speeds, r.length, |v| &mut v.s_offset);
        let mut pts = section::controls(&lane.widths);
        pts.reverse();
        for p in &mut pts {
            p[0] = r.length - p[0];
        }
        if pts[0][0] > 1e-7 {
            pts.insert(0, [0., pts[0][1]]);
        }
        pts[0][0] = 0.;
        lane.widths = section::widths(&pts, r.length)?;
    }
    Ok(())
}

pub(in crate::project) fn merge(
    selected: &RoadSpec,
    other: &RoadSpec,
) -> Result<RoadSpec, CoreError> {
    if section::has_taper(selected) || section::has_taper(other) {
        return Err(invalid("Remove the lane transition before merging streets"));
    }
    if !selected.tangents.is_empty() || !other.tangents.is_empty() {
        return Err(invalid("Convert smooth points to corners before merging"));
    }
    if selected.id == other.id || !open(selected) || !open(other) {
        return Err(invalid("Merge two open streets at a shared endpoint"));
    }
    let automatic = guided(selected) && guided(other);
    if !automatic && (!selected.control_points.is_empty() || !other.control_points.is_empty()) {
        return Err(invalid(
            "Only merge tangent arcs with straight streets or other tangent arcs",
        ));
    }
    let auto = selected.junction_crosswalk_width;
    if auto != other.junction_crosswalk_width {
        return Err(invalid("Match automatic crosswalk settings before merging"));
    }
    let (mut a, mut b) = (selected.clone(), other.clone());
    a.control_points = vertices(&a)?;
    b.control_points = vertices(&b)?;
    let (a0, a1) = (a.control_points[0], *a.control_points.last().unwrap());
    let (b0, b1) = (b.control_points[0], *b.control_points.last().unwrap());
    let prepend = near(a0, b0) || near(a0, b1);
    if prepend == (near(a1, b0) || near(a1, b1)) {
        return Err(invalid("Choose streets sharing exactly one endpoint"));
    }
    let flip = near(a0, b0) || near(a1, b1);
    let mut counts = section::counts(&b);
    if flip {
        counts.reverse();
    }
    if counts != section::counts(&a) {
        return Err(invalid("Match lane counts before merging"));
    }
    let needs_limits = |r: &RoadSpec| {
        let s = &r.lane_sections[0];
        s.left
            .iter()
            .chain(&s.right)
            .filter(|l| !l.speeds.is_empty())
            .map(|l| l.id)
            .collect::<BTreeSet<_>>()
    };
    let mut keep = needs_limits(&a);
    keep.extend(
        needs_limits(&b)
            .into_iter()
            .map(|id| if flip { -id } else { id }),
    );
    complete_limits(&mut a)?;
    complete_limits(&mut b)?;
    if flip {
        reverse(&mut b, !automatic)?;
    }
    if prepend {
        std::mem::swap(&mut a, &mut b);
    }
    fn markings(r: &RoadSpec) -> impl Iterator<Item = &[movara_core::road_layout::RoadMarkSpec]> {
        let s = &r.lane_sections[0];
        s.center
            .iter()
            .chain(&s.left)
            .chain(&s.right)
            .map(|l| l.road_marks.as_slice())
    }
    if !markings(&a).eq(markings(&b)) {
        return Err(invalid("Match boundary markings before merging streets"));
    }
    let mut result = selected.clone();
    let trim = if automatic {
        join_controls(&a, &b, &mut result)?
    } else {
        let angle = a.eval_reference_line(a.length)?.heading - b.geometries[0].hdg;
        if angle.sin().atan2(angle.cos()).abs() > 1e-8 {
            return Err(invalid("Align the tangents before merging these arcs"));
        }
        result.geometries = a.geometries.clone();
        result
            .geometries
            .extend(b.geometries.iter().copied().map(|mut g| {
                g.s += a.length;
                g
            }));
        result.length = a.length + b.length;
        0.
    };
    if trim == 0. {
        section::blend_join(&mut a, false, &mut b, true)?;
    }
    crate::road_project::profile::join(&mut result, &a, &b, trim)?;
    let offset = result.length - b.length;
    let mut walks = section::manual_points(&a);

    walks.extend(b.objects.iter().map(|w| [w.s + offset, w.width]));
    section::set_crossings(&mut result, auto, &walks)?;
    if !selected.types.is_empty() || !other.types.is_empty() {
        result.types = road_limits(&a);
        result.types.retain(|t| t.s < a.length - trim);
        let mut types = road_limits(&b);
        let first = types.partition_point(|t| t.s <= trim).saturating_sub(1);
        for mut t in types.drain(first..) {
            t.s = offset + t.s.max(trim);
            result.types.push(t);
        }
        result
            .types
            .dedup_by(|x, y| x.kind == y.kind && x.speed == y.speed);
    }
    let lanes = &mut result.lane_sections[0];
    for dst in lanes.left.iter_mut().chain(&mut lanes.right) {
        let side = |r: &RoadSpec| {
            let s = &r.lane_sections[0];
            let lanes = if dst.id > 0 { &s.left } else { &s.right };
            lanes[dst.id.unsigned_abs() as usize - 1].clone()
        };
        let (x, y) = (side(&a), side(&b));
        dst.speeds.clear();
        if keep.contains(&dst.id) {
            dst.speeds.extend(
                x.speeds
                    .into_iter()
                    .filter(|v| v.s_offset < a.length - trim),
            );
            let first = y
                .speeds
                .partition_point(|v| v.s_offset <= trim)
                .saturating_sub(1);
            for mut v in y.speeds.into_iter().skip(first) {
                v.s_offset = offset + v.s_offset.max(trim);
                dst.speeds.push(v);
            }
            dst.speeds.dedup_by(|x, y| x.mps == y.mps);
        }
        let mut widths = section::controls(&x.widths);
        widths.retain(|p| p[0] <= a.length - trim);
        if trim > 0. && (widths.last().unwrap()[1] - y.widths[0].a).abs() > 1e-7 {
            let end = a.length - trim;
            if end - widths.last().unwrap()[0] >= 0.1 {
                widths.push([end, widths.last().unwrap()[1]]);
            }
            widths.push([offset + trim, y.widths[0].a]);
        }
        if y.widths.len() > 1 {
            let at = offset + trim;
            if at - widths.last().unwrap()[0] >= 0.1 {
                widths.push([at, y.widths[0].a]);
            }
            widths.extend(
                y.widths
                    .iter()
                    .skip(1)
                    .filter(|w| w.s0 > trim)
                    .map(|w| [offset + w.s0, w.a]),
            );
        }
        dst.widths = section::widths(&widths, result.length)?;
    }
    Ok(result)
}

fn join_controls(a: &RoadSpec, b: &RoadSpec, result: &mut RoadSpec) -> Result<f64, CoreError> {
    let mut points = a.control_points.clone();
    let p = points[points.len() - 2];
    let q = *points.last().unwrap();
    let t = b.control_points[1];
    let turn = (t[1] - q[1]).atan2(t[0] - q[0]) - (q[1] - p[1]).atan2(q[0] - p[0]);
    let angle = turn.sin().atan2(turn.cos()).abs();
    let radius = (angle >= 1e-6)
        .then_some(section::bend_radius(a, a.length).max(section::bend_radius(b, 0.)));
    let trim = radius.unwrap_or(0.) * (angle / 2.).tan();
    let mut radii = a.corner_radii.clone();
    radii.resize(points.len() - 2, None);
    radii.push(radius);
    radii.extend_from_slice(&b.corner_radii);
    points.extend_from_slice(&b.control_points[1..]);
    radii.resize(points.len() - 2, None);
    set_path(result, &points, &radii)?;
    let offset = result.length - b.length;
    if (offset - (a.length - 2. * trim + radius.unwrap_or(0.) * angle)).abs() > 1e-6 {
        return Err(invalid(
            "Leave a straight section on both sides of the join",
        ));
    }
    Ok(trim)
}
