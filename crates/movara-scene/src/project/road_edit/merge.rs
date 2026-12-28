//! Merge roads in the selected road's direction. Profiles are stored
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

fn road_limits(r: &AuthoredRoad) -> Vec<RoadType> {
    let mut types = r.types.clone();
    if types.first().is_none_or(|t| t.s > 0.) {
        types.insert(
            0,
            RoadType {
                country: None,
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
fn complete_limits(r: &mut AuthoredRoad) -> Result<(), CoreError> {
    use movara_core::road_layout::RoadSpeed;
    let types = road_limits(r);
    let lanes = &mut r.spec.lane_sections[0];
    for lane in lanes
        .left
        .iter_mut()
        .chain(&mut lanes.right)
        .filter(|l| l.lane_type == "driving")
    {
        let end = lane
            .spec
            .speeds
            .first()
            .map_or(r.spec.length, |v| v.s_offset);
        let mut limits = vec![];
        for t in types.iter().take_while(|t| t.s < end) {
            let mps = match t.speed {
                Some(RoadSpeed::LimitMps(v)) => v,
                None | Some(RoadSpeed::Undefined) => movara_core::network::DEFAULT_SPEED_LIMIT_MPS,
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

fn reverse(r: &mut AuthoredRoad, reverse_geometry: bool) -> Result<(), CoreError> {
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
        crate::compile::profile::set(r, pts)?;
    }
    r.control_points.reverse();
    r.tangents.reverse();
    for t in r.tangents.iter_mut().flatten() {
        let [h, a, b, _, _] = t.components();
        *t = RoadTangent::Linked([h + std::f64::consts::PI, b, a]);
    }
    r.corner_radii.reverse();
    r.types = road_limits(r);
    reverse_steps(&mut r.spec.types, r.spec.length, |t| &mut t.s);
    let length = r.length;
    for m in &mut r.stencils {
        m.station = length - m.station;
        m.lane = -m.lane;
    }
    for sign in &mut r.signals {
        sign.s = length - sign.s;
        sign.orientation = if sign.orientation == "+" { "-" } else { "+" }.into();
        sign.t = -sign.t;
        for (from, to) in &mut sign.validity {
            (*from, *to) = (-*to, -*from);
        }
    }
    r.objects.reverse();
    for cross in &mut r.objects {
        cross.s = length - cross.s;
        cross.t = -cross.t;
        for (from, to) in &mut cross.details.validity {
            (*from, *to) = (-*to, -*from);
        }
    }
    let walks = section::manual_points(r);
    section::set_crossings(r, r.junction_crosswalk_width, &walks)?;
    let section = &mut r.spec.lane_sections[0];
    for l in section
        .center
        .iter_mut()
        .chain(&mut section.left)
        .chain(&mut section.right)
    {
        reverse_steps(&mut l.spec.road_marks, r.spec.length, |m| &mut m.s_offset);
        for mark in &mut l.spec.road_marks {
            match mark.kind.as_str() {
                "broken solid" => mark.kind = "solid broken".into(),
                "solid broken" => mark.kind = "broken solid".into(),
                _ => {}
            }
            match mark.lane_change.as_str() {
                "increase" => mark.lane_change = "decrease".into(),
                "decrease" => mark.lane_change = "increase".into(),
                _ => {}
            }
        }
    }
    std::mem::swap(&mut section.left, &mut section.right);
    for lane in section.left.iter_mut().chain(&mut section.right) {
        lane.id = -lane.id;
        lane.tapers.reverse();
        for t in &mut lane.tapers {
            t.tip = r.spec.length - t.tip;
            t.wide = r.spec.length - t.wide;
        }

        reverse_steps(&mut lane.spec.speeds, r.spec.length, |v| &mut v.s_offset);
        let mut pts = section::controls(&lane.widths);
        pts.reverse();
        for p in &mut pts {
            p[0] = r.spec.length - p[0];
        }
        if pts[0][0] > 1e-7 {
            pts.insert(0, [0., pts[0][1]]);
        }
        pts[0][0] = 0.;
        lane.spec.widths = section::widths(&lane.lane_type, &pts, r.spec.length)?;
    }
    Ok(())
}

pub(in crate::project) fn merge(
    selected: &AuthoredRoad,
    other: &AuthoredRoad,
) -> Result<AuthoredRoad, CoreError> {
    if selected.id == other.id || !open(selected) || !open(other) {
        return Err(invalid("Merge two open roads at a shared endpoint"));
    }
    if [selected, other].iter().any(|road| {
        road.lane_sections.iter().any(|s| {
            s.left
                .iter()
                .chain(&s.right)
                .any(|l| !l.properties.is_empty())
        })
    }) {
        return Err(invalid(
            "Merging these roads would lose lane properties at the seam",
        ));
    }
    let automatic = guided(selected) && guided(other);
    if !automatic && (!selected.control_points.is_empty() || !other.control_points.is_empty()) {
        return Err(invalid(
            "Only merge tangent arcs with straight roads or other tangent arcs",
        ));
    }
    let auto = selected.junction_crosswalk_width;
    if auto != other.junction_crosswalk_width {
        return Err(invalid("Match automatic crosswalk settings before merging"));
    }
    let (mut a, mut b) = (selected.clone(), other.clone());
    let smooth = !a.tangents.is_empty() || !b.tangents.is_empty();
    a.control_points = vertices(&a)?;
    b.control_points = vertices(&b)?;
    let (a0, a1) = (a.control_points[0], *a.control_points.last().unwrap());
    let (b0, b1) = (b.control_points[0], *b.control_points.last().unwrap());
    let prepend = near(a0, b0) || near(a0, b1);
    if prepend == (near(a1, b0) || near(a1, b1)) {
        return Err(invalid("Choose roads sharing exactly one endpoint"));
    }
    let flip = near(a0, b0) || near(a1, b1);
    let needs_limits = |r: &AuthoredRoad| {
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
    if smooth {
        for road in [&mut a, &mut b] {
            crate::compile::bezier::explicit(road)?;
        }
    }
    if flip {
        reverse(&mut b, !automatic)?;
    }
    if section::sidewalks(&a, 0.).map(|w| w > 0.) != section::sidewalks(&b, 0.).map(|w| w > 0.) {
        return Err(invalid("Match the sidewalk sides before merging roads"));
    }
    if prepend {
        std::mem::swap(&mut a, &mut b);
    }
    if section::profile(&a, a.length).map(|s| s.len()) != section::profile(&b, 0.).map(|s| s.len())
    {
        return Err(invalid("Match lane counts before merging"));
    }
    let mut result = selected.clone();
    let trim = if smooth {
        crate::compile::bezier::join_smooth(&a, &b, &mut result)?;
        0.
    } else if automatic {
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
    let [ar, al] = section::counts(&a);
    let [br, bl] = section::counts(&b);
    let counts = [ar.max(br), al.max(bl)];
    // Match the nominal lane slots after blending the actual join. At
    // a narrow end the extra slot has zero physical width until the taper.
    for road in [&mut a, &mut b, &mut result] {
        section::resize(road, counts);
    }
    crate::compile::profile::join(&mut result, &a, &b, trim)?;
    let offset = result.length - b.length;
    result.stencils = a.stencils.clone();
    result
        .stencils
        .extend(b.stencils.iter().cloned().map(|mut m| {
            m.station += offset;
            m
        }));
    let mut boards = a.speed_boards();
    boards.extend(b.speed_boards().into_iter().map(|mut sign| {
        sign.station += offset;
        sign
    }));
    result.signals = section::speed_boards(&result, &boards)?;
    result.objects = a.objects.clone();
    result
        .objects
        .extend(b.objects.iter().cloned().map(|mut cross| {
            cross.s += offset;
            cross
        }));
    let walks = section::manual_points(&result);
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
            .dedup_by(|x, y| x.kind == y.kind && x.speed == y.speed && x.country == y.country);
    }
    let lanes = &mut result.spec.lane_sections[0];
    let all = |r: &AuthoredRoad| {
        let section = &r.lane_sections[0];
        section
            .center
            .iter()
            .chain(&section.left)
            .chain(&section.right)
            .map(|l| (l.id, l.road_marks.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let (first, second) = (all(&a), all(&b));
    for l in lanes
        .center
        .iter_mut()
        .chain(&mut lanes.left)
        .chain(&mut lanes.right)
    {
        let before = &first[&l.id];
        let after = &second[&l.id];
        l.road_marks = before
            .iter()
            .filter(|m| m.s_offset < a.length - trim)
            .cloned()
            .collect();
        let i = after
            .partition_point(|m| m.s_offset <= trim)
            .saturating_sub(1);
        l.road_marks
            .extend(after.iter().skip(i).cloned().map(|mut m| {
                m.s_offset = offset + m.s_offset.max(trim);
                m
            }));
        crate::project::paint::coalesce(&mut l.road_marks);
    }
    for dst in lanes.left.iter_mut().chain(&mut lanes.right) {
        let side = |r: &AuthoredRoad| {
            let s = &r.lane_sections[0];
            let lanes = if dst.id > 0 { &s.left } else { &s.right };
            lanes[dst.id.unsigned_abs() as usize - 1].clone()
        };
        let (x, y) = (side(&a), side(&b));
        if x.tapers.iter().any(|t| t.tip.max(t.wide) > a.length - trim)
            || y.tapers.iter().any(|t| t.tip.min(t.wide) < trim)
        {
            return Err(invalid("Keep the lane transition clear of the bend"));
        }
        dst.tapers = x.tapers;
        dst.tapers.extend(y.tapers.into_iter().map(|mut t| {
            t.tip += offset;
            t.wide += offset;
            t
        }));
        dst.speeds.clear();
        if keep.contains(&dst.id) {
            dst.speeds.extend(
                x.spec
                    .speeds
                    .into_iter()
                    .filter(|v| v.s_offset < a.length - trim),
            );
            let first = y
                .spec
                .speeds
                .partition_point(|v| v.s_offset <= trim)
                .saturating_sub(1);
            for mut v in y.spec.speeds.into_iter().skip(first) {
                v.s_offset = offset + v.s_offset.max(trim);
                dst.speeds.push(v);
            }
            dst.speeds.dedup_by(|x, y| x.mps == y.mps);
        }
        let mut widths = section::controls(&x.spec.widths);
        widths.retain(|p| p[0] <= a.length - trim);
        if trim > 0. && (widths.last().unwrap()[1] - y.spec.widths[0].a).abs() > 1e-7 {
            let end = a.length - trim;
            if end - widths.last().unwrap()[0] >= 0.1 {
                widths.push([end, widths.last().unwrap()[1]]);
            }
            widths.push([offset + trim, y.spec.widths[0].a]);
        }
        if y.spec.widths.len() > 1 {
            let at = offset + trim;
            if at - widths.last().unwrap()[0] >= 0.1 {
                widths.push([at, y.spec.widths[0].a]);
            }
            widths.extend(
                y.spec
                    .widths
                    .iter()
                    .skip(1)
                    .filter(|w| w.s0 > trim)
                    .map(|w| [offset + w.s0, w.a]),
            );
        }
        dst.widths = section::widths(&dst.lane_type, &widths, result.spec.length)?;
    }
    Ok(result)
}

fn join_controls(
    a: &AuthoredRoad,
    b: &AuthoredRoad,
    result: &mut AuthoredRoad,
) -> Result<f64, CoreError> {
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
