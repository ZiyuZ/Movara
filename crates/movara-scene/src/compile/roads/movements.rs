//! Compile vehicle movements and continuous pedestrian corners at a road junction.
use super::*;

// Offset the original primitives for the through lane, including any
// curvature changes inside the intersection. Reverse positive-ID lanes.
fn through(a: &Arm, b: &Arm, offset: f64) -> Vec<PlanGeometry> {
    let mut path = clipped(a.source, a.station.min(b.station), a.station.max(b.station));
    let reverse = a.inbound > 0;
    if reverse {
        path.reverse();
    }
    let offset = f64::from(a.inbound) * offset;
    let mut at = 0.;
    for g in &mut path {
        let k = curvature(*g);
        let factor = 1. - offset * k;
        let (x, y, h) = intersection::pose(*g, if reverse { g.length } else { 0. });
        g.x = x - offset * h.sin();
        g.y = y + offset * h.cos();
        g.hdg = h + if reverse { std::f64::consts::PI } else { 0. };
        g.s = at;
        g.length *= factor;
        if k != 0. {
            g.kind = PlanGeometryKind::Arc {
                curvature: if reverse { -k } else { k } / factor,
            };
        }
        at += g.length;
    }
    path
}

// Search upstream from the stop line. A short approach or crosswalk
// can leave too little room to paint an arrow without obscuring other marks.
fn direction_arrow(
    road: &mut AuthoredRoad,
    inbound: i32,
    allowed: [bool; 3],
) -> Result<(), CoreError> {
    use movara_core::road_layout::PavementKind::*;
    let kind = match allowed {
        [true, false, false] => ArrowLeft,
        [false, true, false] => ArrowThrough,
        [false, false, true] => ArrowRight,
        [true, true, false] => ArrowLeftThrough,
        [false, true, true] => ArrowThroughRight,
        [true, false, true] => ArrowLeftRight,
        [true, true, true] => ArrowLeftThroughRight,
        [false, false, false] => return Err(invalid("Keep at least one exit open per approach")),
    };
    let start = inbound > 0;
    let station = |distance| {
        if start {
            distance
        } else {
            road.length - distance
        }
    };
    let line = road.objects.iter().find(|o| {
        matches!(o.pavement, Some(StopLine | YieldLine)) && o.t * f64::from(inbound) > 0.
    });
    let edge = line.map_or(0., |o| station(o.s) + o.width / 2.);
    let section = &road.lane_sections[0];
    let lane = section
        .left
        .iter()
        .chain(&section.right)
        .find(|lane| lane.id == inbound)
        .ok_or_else(|| invalid("Missing inbound lane for direction arrow"))?;
    let at = station(edge);
    let length =
        lane.guide_arrow_length(at - section.s, road.types.iter().rev().find(|t| t.s <= at));
    let gap = if line.is_some() && edge + length + 3.5 <= road.length {
        3.
    } else {
        1.
    };
    for i in 0..=24 {
        let d = edge + gap + length / 2. + f64::from(i) * 0.5;
        if d + length / 2. + 0.5 > road.length {
            break;
        }
        let s = station(d);
        if road.objects.iter().any(|w| {
            w.object_type == "crosswalk" && (s - w.s).abs() < (length + w.width) / 2. + 0.5
        }) || road
            .stencils
            .iter()
            .any(|m| m.lane == inbound && (s - m.station).abs() < (length + m.length) / 2. + 0.5)
        {
            continue;
        }
        let center = road.eval_lane_center(0, inbound, s)?;
        if center.width < 2.8 || center.curvature.abs() > 0.08 {
            continue;
        }
        let reference = road.eval_reference_line(s)?;
        road.spec.objects.push(RoadObjectSpec {
            temporary: false,
            invalidated: false,
            radius: None,
            crossing_owner: None,
            id: format!("guide:{}:{inbound}", road.spec.id),
            name: "Direction arrow".into(),
            outlines: vec![],
            details: Default::default(),
            object_type: "roadMark".into(),
            pavement: Some(kind),
            s,
            t: (center.position.y - reference.position.y) * reference.heading.cos()
                - (center.position.x - reference.position.x) * reference.heading.sin(),
            z_offset: 0.,
            hdg: center.heading - reference.heading,
            length,
            width: length / 3.
                * match allowed {
                    [false, true, false] => 0.45,
                    [true, _, true] => 1.35,
                    [true, true, false] | [false, true, true] => 0.90,
                    _ => 0.75,
                },
            height: 0.,
        });
        break;
    }
    Ok(())
}

// The connector reference follows the centre of each path. Interpolate the
// pavement width with zero end slopes and keep that path centred.
pub(super) fn connector_width(
    link: &mut AuthoredRoad,
    from: f64,
    to: f64,
) -> Result<(), CoreError> {
    let widths = section::blend_width(
        &link.lane_sections[0].right[0].lane_type,
        from,
        to,
        [0., link.length],
        link.length,
    )?;
    link.lane_offsets = widths
        .iter()
        .map(|p| CubicPoly {
            s0: p.s0,
            a: p.a / 2.,
            b: p.b / 2.,
            c: p.c / 2.,
            d: p.d / 2.,
        })
        .collect();
    link.lane_sections[0].right[0].widths = widths;
    Ok(())
}

// Preserve intervening shoulders when following the through sidewalk.
fn offset(road: &AuthoredRoad, id: i32, inbound: i32) -> f64 {
    let at = if inbound > 0 { 0. } else { road.length };
    let cross = &road.lane_sections[0];
    let side = if id > 0 { &cross.left } else { &cross.right };
    let i = id.unsigned_abs() as usize - 1;
    side[..i]
        .iter()
        .map(|l| section::nominal_width(l, at))
        .sum::<f64>()
        + section::nominal_width(&side[i], at) * 0.5
}

fn curb(road: &AuthoredRoad, sign: i32) -> Option<&crate::model::AuthoredLane> {
    let cross = &road.lane_sections[0];
    if sign > 0 { &cross.left } else { &cross.right }
        .last()
        .filter(|l| l.lane_type == "sidewalk")
}

fn straight_path(
    a: &Arm,
    b: &Arm,
    from: &AuthoredRoad,
    src: i32,
    to: &AuthoredRoad,
    dst: i32,
) -> Result<Vec<PlanGeometry>, CoreError> {
    // A turn pocket on only one arm shifts the curbside cycle path.
    // Fit a tangent continuation between the actual two strip centres.
    if src != dst || (offset(from, src, a.inbound) - offset(to, dst, b.inbound)).abs() > 1e-6 {
        return shifted(from, src, to, dst);
    }
    if !a.source.auto_junctions {
        let varying = |side: &[crate::model::AuthoredLane]| {
            side.iter().take(src.unsigned_abs() as usize).any(|l| {
                l.widths.len() > 1 || l.widths.iter().any(|w| w.b != 0. || w.c != 0. || w.d != 0.)
            })
        };
        let section = &a.source.lane_sections[section::index_at(a.source, a.station)];
        if varying(if src > 0 {
            &section.left
        } else {
            &section.right
        }) {
            return shifted(from, src, to, dst);
        }
    }
    Ok(through(a, b, offset(from, src, a.inbound)))
}

// A through movement that changes lateral position needs a path tangent
// to both lane centres. Reuse the same cubic-to-arc fit as the road editor.
fn shifted(
    from: &AuthoredRoad,
    src: i32,
    to: &AuthoredRoad,
    dst: i32,
) -> Result<Vec<PlanGeometry>, CoreError> {
    let a = from.eval_lane_center(0, src, if src < 0 { from.length } else { 0. })?;
    let b = to.eval_lane_center(0, dst, if dst < 0 { 0. } else { to.length })?;
    tangent_curve(a, b)
}

pub(super) fn tangent_curve(
    a: movara_core::CurveSample3D,
    b: movara_core::CurveSample3D,
) -> Result<Vec<PlanGeometry>, CoreError> {
    curve_with_handles(a, b, 1. / 3., 1. / 3.)
}

fn curve_with_handles(
    a: movara_core::CurveSample3D,
    b: movara_core::CurveSample3D,
    first: f64,
    last: f64,
) -> Result<Vec<PlanGeometry>, CoreError> {
    let d = (a.position.x - b.position.x).hypot(a.position.y - b.position.y);
    let at = |p: &movara_core::CurveSample3D, k: f64| {
        [
            p.position.x + k * p.heading.cos(),
            p.position.y + k * p.heading.sin(),
        ]
    };
    let mut geometry = vec![];
    crate::compile::bezier::compile(
        [at(&a, 0.), at(&a, d * first), at(&b, -d * last), at(&b, 0.)],
        &mut geometry,
        &mut 0.,
    )?;
    if geometry
        .iter()
        .any(|g| curvature(*g).abs() * a.width.max(b.width) * 0.5 >= 1.)
    {
        return Err(invalid(
            "Increase the junction clearance for this lane connection",
        ));
    }
    Ok(geometry)
}

// A signalized square has one controller. Through traffic skirts the centre
// on its right. Left turns continue counterclockwise to the exit tangent.
fn around_island(
    bay_width: f64,
    center: movara_core::Vec3,
    radius: f64,
    from: &AuthoredRoad,
    src: i32,
    to: &AuthoredRoad,
    dst: i32,
) -> Result<Vec<PlanGeometry>, CoreError> {
    let a = from.eval_lane_center(0, src, if src < 0 { from.length } else { 0. })?;
    let b = to.eval_lane_center(0, dst, if dst < 0 { 0. } else { to.length })?;
    let bike = from.lane_sections[0]
        .left
        .iter()
        .chain(&from.lane_sections[0].right)
        .any(|l| l.id == src && l.lane_type == "biking");
    let lateral = |p: movara_core::CurveSample3D| {
        let (s, c) = p.heading.sin_cos();
        (p.position.x - center.x) * s - (p.position.y - center.y) * c
    };
    let tangent = |mut p: movara_core::CurveSample3D| {
        let (s, c) = p.heading.sin_cos();
        // Dedicated near-side turn bays end before the through lanes flare.
        let offset = if bay_width > 0. {
            (lateral(p) - bay_width).max(p.width / 2.)
        } else if bike {
            lateral(p).min(lateral(b) + b.width * 0.5)
        } else {
            lateral(p)
        };
        let r = radius + offset + 0.5;
        p.position.x = center.x + r * s;
        p.position.y = center.y - r * c;
        p
    };
    let entry = tangent(a);
    let turn = (a.heading - b.heading).sin();
    if turn > 1e-6 {
        return Err(invalid(
            "Island connections require through or left movements",
        ));
    }
    // Keep parallel lanes side by side up to the island. A through
    // movement absorbs an offset between lane ranks on its receiving half.
    let exit = if turn.abs() <= 1e-6 {
        entry
    } else {
        tangent(b)
    };
    let mut path = Vec::new();
    let mut start = a;
    if bike {
        // The bike lane shares the kerb at the cut. Keep the first half
        // lane width straight so the crossing only bends after the kerb opens.
        let length = a.width * 0.5;
        path.push(PlanGeometry {
            s: 0.,
            x: a.position.x,
            y: a.position.y,
            hdg: a.heading,
            length,
            kind: PlanGeometryKind::Line,
        });
        start.position.x += length * a.heading.cos();
        start.position.y += length * a.heading.sin();
    }
    // Delay the flare until the right turn has peeled away. Keep the
    // same bend for parallel motor and cycle traffic on each side.
    path.extend(curve_with_handles(start, entry, 0.5, 0.24)?);
    if turn.abs() > 1e-6 {
        path.extend(tangent_path("island", entry, exit)?);
    }
    path.extend(curve_with_handles(exit, b, 0.24, 0.5)?);
    let mut station = 0.;
    for g in &mut path {
        g.s = station;
        station += g.length;
    }
    Ok(path)
}

pub(super) fn connect(
    junction: &mut JunctionSpec,
    roads: &mut [AuthoredRoad],
    arms: &mut [Arm],
    settings: Option<&crate::model::JunctionSettings>,
    out: &mut Vec<AuthoredRoad>,
) -> Result<(), CoreError> {
    // Bearings point away from the node. In right-hand traffic the next arm
    // counterclockwise shares the curb with the inbound lane of this arm.
    arms.sort_by(|a, b| a.bearing.total_cmp(&b.bearing));
    let island = settings.and_then(|s| s.geometry?.island_radius);
    if let Some(radius) = island
        && (!(1.0..=30.).contains(&radius)
            || arms.len() != 4
            || arms.iter().any(|a| {
                arms.iter()
                    .filter(|b| b.source.id == a.source.id && b.visit == a.visit)
                    .count()
                    != 2
            })
            || arms.iter().any(|a| {
                let p = roads[a.road].eval_reference_line(if a.inbound < 0 {
                    roads[a.road].length
                } else {
                    0.
                });
                !p.is_ok_and(|p| {
                    (p.position.x - a.center.x).hypot(p.position.y - a.center.y) > radius * 2.
                })
            })
            || !matches!(
                settings.and_then(|s| s.control.as_ref()),
                Some(crate::model::JunctionControl::Signals)
            )
            || arms
                .iter()
                .any(|a| (2. * (a.bearing - arms[0].bearing)).sin().abs() > 1e-5))
    {
        return Err(invalid(
            "Use a 1–30 m island at a perpendicular signalized crossroads",
        ));
    }
    junction.central_island = island.map(|r| (arms[0].center, r));
    let mut prohibited = settings.map(|s| s.prohibited.clone()).unwrap_or_default();
    let mut links = settings.map(|s| s.links.clone()).unwrap_or_default();
    let mut curves = std::collections::BTreeMap::new();
    for c in settings.into_iter().flat_map(|s| &s.curves) {
        if curves.insert(&c.link, c).is_some() {
            return Err(invalid("Use one curve per lane connection"));
        }
    }
    let movement = |a: &Arm, lane, b: &Arm, target| crate::model::MovementRule {
        visits: [a.visit, b.visit],
        from: a.source.id.clone(),
        lane,
        to: b.source.id.clone(),
        target,
    };
    let same_axis = |a: &Arm, b: &Arm| a.source.id == b.source.id && a.visit == b.visit;
    let branch = |a: &Arm| arms.iter().filter(|b| same_axis(a, b)).count() == 1;
    // Each pair of adjacent arms shares a pedestrian corner, even if the
    // traffic on either arm runs the other way. A walk-only link belongs to
    // the sidewalk graph and must never create a vehicle movement.
    let facing = |a: &Arm, b: &Arm| (b.bearing - a.bearing).cos() > 1. - 1e-6;
    for (i, a) in arms.iter().enumerate() {
        // Opposing one-way carriageways of a divided street have the same
        // outward bearing. Their inner curbs are refuge landings, not a
        // corner making a U-turn between the two carriageways. Resolve the
        // two outer curbs independently of road order and the 0/2π seam.
        if a.inbound > 0 && arms.iter().any(|b| b.inbound < 0 && facing(a, b)) {
            continue;
        }
        let Some(adjacent) = arms
            .iter()
            .cycle()
            .skip(i + 1)
            .take(arms.len() - 1)
            .find(|b| !facing(a, b))
        else {
            continue;
        };
        let b = arms
            .iter()
            .find(|b| b.inbound > 0 && facing(adjacent, b))
            .unwrap_or(adjacent);
        let from = &roads[a.road];
        let to = &roads[b.road];
        if a.source.roundabout && a.inbound > 0 || b.source.roundabout && b.inbound < 0 {
            continue;
        }
        let (Some(src), Some(dst)) = (curb(from, a.inbound), curb(to, -b.inbound)) else {
            continue;
        };
        let mut link = if same_axis(a, b) {
            connection_road(
                &junction.id,
                from,
                src.id,
                to,
                dst.id,
                straight_path(a, b, from, src.id, to, dst.id)?,
            )
        } else if let Some(curve) = curves.remove(&movement(a, src.id, b, dst.id)) {
            // The corner walk and the adjacent turn need independent radii
            // when a planted verge occupies the space between them.
            connection_road(
                &junction.id,
                from,
                src.id,
                to,
                dst.id,
                connectors::guided_path(from, src.id, to, dst.id, curve)?,
            )
        } else {
            connector(&junction.id, from, src.id, to, dst.id)?
        };
        let z = profile::sample(a.source, a.station)[1];
        link.elevations = profile::blend(link.length, z, z, 0., 0.);
        link.name = "Sidewalk corner".into();
        link.lane_sections[0].right[0].lane_type = "sidewalk".into();
        connector_width(
            &mut link,
            section::width_at(src, if a.inbound > 0 { 0. } else { from.length }),
            section::width_at(dst, if b.inbound > 0 { 0. } else { to.length }),
        )?;
        out.push(link);
    }
    for (i, a) in arms.iter().enumerate() {
        // Near-side left-turn bays leave the through stream before the
        // island. Reclaim their width only once the turn is connected.
        let mut bay_width = 0.;
        let mut direct_left = Vec::new();
        let mut turns = guides::Turns::default();
        let mut through = Vec::new();
        let incoming = section::counts(&roads[a.road])[usize::from(a.inbound > 0)];
        for rank in 1..=incoming as i32 {
            let src = a.inbound * rank;
            let mut allowed = [false; 3];
            for (j, b) in arms.iter().enumerate() {
                // Distinct physical carriageways may face the same arm.
                // Returning on the opposite carriageway is not a normal turn.
                if i == j || facing(a, b) {
                    continue;
                }
                let from = &roads[a.road];
                let to = &roads[b.road];
                let outgoing = section::counts(to)[usize::from(b.inbound < 0)];
                if outgoing == 0 {
                    continue;
                }
                let straight = same_axis(a, b);
                let left = (b.bearing - a.bearing).sin() < 0.;
                let (direction, slot) = if straight {
                    ("Through", 1)
                } else if left {
                    ("Left", 0)
                } else {
                    ("Right", 2)
                };
                // Keep through traffic in its lane. At a T, divide the branch
                // from the median outward between the two turning directions.
                let automatic = if straight {
                    rank..=rank
                } else if a.source.roundabout || b.source.roundabout {
                    // Pair lanes from the curb inwards. A single approach may
                    // fan out. Surplus circulating lanes continue around the island.
                    let (n, m) = (incoming as i32, outgoing as i32);
                    if n == 1 {
                        1..=m
                    } else if n <= m {
                        let first = if rank == 1 { 1 } else { m - n + rank };
                        first..=m - n + rank
                    } else if a.source.roundabout && rank <= n - m {
                        0..=0
                    } else {
                        let target = (rank - (n - m)).max(1);
                        target..=target
                    }
                } else {
                    let eligible = if branch(a) {
                        section::counts(to).contains(&0)
                            || branch_lanes(incoming, left).contains(&rank)
                    } else if left {
                        rank == 1
                    } else {
                        rank == incoming as i32
                    };
                    if !eligible {
                        0..=0
                    } else if branch(b) && section::counts(from).contains(&0) {
                        1..=outgoing as i32
                    } else if branch(b) {
                        branch_lanes(outgoing, left)
                    } else {
                        let depth = if left {
                            rank
                        } else {
                            incoming as i32 - rank + 1
                        };
                        let d = depth.min(outgoing as i32);
                        let n = if left { d } else { outgoing as i32 - d + 1 };
                        n..=n
                    }
                };
                for target in 1..=outgoing as i32 {
                    let dst = -b.inbound * target;
                    let key =
                        (!links.is_empty() || !curves.is_empty()).then(|| movement(a, src, b, dst));
                    let custom = key.as_ref().is_some_and(|k| links.remove(k));
                    if !custom && !automatic.contains(&target) {
                        continue;
                    }
                    if custom && automatic.contains(&target) {
                        return Err(invalid(
                            "This lane connection is already generated automatically",
                        ));
                    }
                    let direct = left
                        && island.is_some()
                        && key.as_ref().is_some_and(|k| curves.contains_key(k));
                    if let Some((center, r)) = junction
                        .central_island
                        .filter(|_| straight || (left && !direct))
                    {
                        let path = around_island(
                            if straight { bay_width } else { 0. },
                            center,
                            r,
                            from,
                            src,
                            to,
                            dst,
                        )?;
                        let link = connection_road(&junction.id, from, src, to, dst, path);
                        record_connection(junction, out, from, src, link);
                    } else if let Some(curve) = key.as_ref().and_then(|k| curves.remove(k)) {
                        let geometry = connectors::guided_path(from, src, to, dst, curve)?;
                        if let Some((center, r)) = junction.central_island {
                            let half = from
                                .eval_lane_center(0, src, if src > 0 { 0. } else { from.length })?
                                .width
                                .max(
                                    to.eval_lane_center(
                                        0,
                                        dst,
                                        if dst > 0 { to.length } else { 0. },
                                    )?
                                    .width,
                                )
                                * 0.5;
                            for g in &geometry {
                                let closest =
                                    road_station(*g, center.x, center.y).clamp(0., g.length);
                                for at in [0., closest, g.length] {
                                    let (x, y, _) = intersection::pose(*g, at);
                                    if (x - center.x).hypot(y - center.y) < r + half + 0.15 {
                                        return Err(invalid(
                                            "Turn curve intersects the centre island",
                                        ));
                                    }
                                }
                            }
                        }
                        let link = connection_road(&junction.id, from, src, to, dst, geometry);
                        record_connection(junction, out, from, src, link);
                    } else if straight {
                        let connector = connection_road(
                            &junction.id,
                            from,
                            src,
                            to,
                            dst,
                            if custom {
                                shifted(from, src, to, dst)?
                            } else {
                                straight_path(a, b, from, src, to, dst)?
                            },
                        );
                        record_connection(junction, out, from, src, connector);
                    } else {
                        add_connection(junction, out, from, src, to, dst)?;
                    }
                    let index = out.len() - 1;
                    let link = &mut out[index];
                    let z = profile::sample(a.source, a.station)[1];
                    link.elevations = profile::blend(link.length, z, z, 0., 0.);
                    let width = |arm: &Arm, id: i32| {
                        let cross =
                            &arm.source.lane_sections[section::index_at(arm.source, arm.station)];
                        let side = if id > 0 { &cross.left } else { &cross.right };
                        section::width_at(
                            &side[id.unsigned_abs() as usize - 1],
                            arm.station - cross.s,
                        )
                    };
                    connector_width(link, width(a, src), width(b, dst))?;
                    let connection = junction.connections.last_mut().unwrap();
                    connection.visits = [a.visit, b.visit];
                    let extra = if custom {
                        format!(":manual{dst}")
                    } else if branch(b) && target != if left { 1 } else { outgoing as i32 } {
                        format!(":to{target}")
                    } else {
                        String::new()
                    };
                    connection.id = format!("{}:{}:{src}{extra}:{direction}", a.source.id, a.visit);
                    if !custom && prohibited.remove(&connection.id) {
                        connection.lane_links.clear();
                        link.lane_sections[0].right[0].lane_type = "restricted".into();
                    } else {
                        allowed[slot] = true;
                        if direct {
                            direct_left.push((rank, target, index));
                        } else if straight && island.is_some() {
                            through.push((rank, target, index));
                        } else if island.is_none()
                            && !straight
                            && left
                            && !a.source.roundabout
                            && !b.source.roundabout
                        {
                            turns.add(from, to, b.road, src, dst, link);
                        }
                    }
                    if straight {
                        let section = &from.lane_sections[0];
                        let lane = if src > 0 {
                            &section.left
                        } else {
                            &section.right
                        };
                        let at = if src > 0 { 0. } else { from.length };
                        if let Some(t) = from.types.iter().rev().find(|t| t.s <= at) {
                            link.types
                                .push(movara_core::road_layout::RoadType { s: 0., ..t.clone() });
                        }
                        if let Some(v) = lane[rank as usize - 1]
                            .speeds
                            .iter()
                            .rev()
                            .find(|v| v.s_offset <= at)
                        {
                            link.lane_sections[0].right[0].speeds.push(
                                movara_core::road_layout::LaneSpeed {
                                    s_offset: 0.,
                                    mps: v.mps,
                                },
                            );
                        }
                    }
                }
            }
            if allowed == [true, false, false]
                && direct_left.last().is_some_and(|p| p.0 == rank)
                && through.is_empty()
            {
                let road = &roads[a.road];
                bay_width += road
                    .eval_lane_center(0, src, if src > 0 { 0. } else { road.length })?
                    .width;
            }
            direction_arrow(&mut roads[a.road], src, allowed)?;
        }
        // Explicit cycle movements replace the automatic straight crossing
        // for this approach only. Resolve the set before consuming curves.
        let cycle = |road: usize, sign: i32| {
            let cross = &roads[road].lane_sections[0];
            let side = if sign > 0 { &cross.left } else { &cross.right };
            side.iter().find(|l| l.lane_type == "biking").map(|l| l.id)
        };
        if let Some(src) = cycle(a.road, a.inbound) {
            let explicit = curves
                .keys()
                .any(|k| k.from == a.source.id && k.visits[0] == a.visit && k.lane == src);
            for b in arms.iter().filter(|b| b.road != a.road) {
                let Some(dst) = cycle(b.road, -b.inbound) else {
                    continue;
                };
                let (from, to) = (&roads[a.road], &roads[b.road]);
                let start =
                    from.eval_lane_center(0, src, if src > 0 { 0. } else { from.length })?;
                let end = to.eval_lane_center(0, dst, if dst > 0 { to.length } else { 0. })?;
                let mut divider = false;
                let path = if explicit {
                    let Some(curve) = curves.remove(&movement(a, src, b, dst)) else {
                        continue;
                    };
                    divider = curve.cycle_divider;
                    connectors::guided_path(from, src, to, dst, curve)?
                } else if same_axis(a, b) {
                    if let Some((center, r)) = junction.central_island {
                        around_island(0., center, r, from, src, to, dst)?
                    } else {
                        straight_path(a, b, from, src, to, dst)?
                    }
                } else {
                    continue;
                };
                let mut link = connection_road(&junction.id, from, src, to, dst, path);
                let z = profile::sample(a.source, a.station)[1];
                link.elevations = profile::blend(link.length, z, z, 0., 0.);
                link.lane_sections[0].right[0].lane_type = "biking".into();
                connector_width(&mut link, start.width, end.width)?;
                if divider
                    && start.width >= 3.
                    && (start.width - end.width).abs() < 1e-5
                    && link.length > 10.
                {
                    guides::cycle_divider(&mut link, start.width);
                } else if island.is_none() && same_axis(a, b) {
                    guides::bicycle(from, src, &mut link);
                }
                record_connection(junction, out, from, src, link);
            }
        }
        // Waiting bays carry their own outer guide.
        if let Some(end) = approach_layout(settings, &a.source.id, a.visit, a.inbound)
            .and_then(|arm| arm.geometry.left_wait_m)
        {
            for (i, &(_, _, index)) in direct_left.iter().enumerate() {
                let road = &mut out[index];
                if end > road.length * 0.35 {
                    return Err(invalid("Shorten the left-turn waiting area"));
                }
                guides::waiting_area(road, end, i + 1 == direct_left.len())?;
            }
        } else {
            for pair in direct_left.windows(2) {
                if pair[0].0 + 1 == pair[1].0 && pair[0].1 + 1 == pair[1].1 {
                    guides::edge(&mut out[pair[1].2], true, "white");
                }
            }
        }
        // One guide between the outermost adjacent through lanes. Never
        // follow a prohibited link or paint the entire conflict graph.
        let guide = approach_layout(settings, &a.source.id, a.visit, a.inbound)
            .and_then(|arm| arm.geometry.through_guide)
            .or_else(|| settings?.geometry?.through_guide);
        if guide != Some(false)
            && let Some(pair) = through
                .windows(2)
                .rev()
                .find(|p| p[0].0 + 1 == p[1].0 && p[0].1 + 1 == p[1].1)
        {
            guides::edge(&mut out[pair[1].2], true, "white");
        }
    }
    if !curves.is_empty() {
        return Err(invalid(
            "Reset the edited connector before removing its lane",
        ));
    }
    if let Some(link) = links.first() {
        return Err(invalid(format!(
            "Review connection {} ({}) → {} ({}) at junction {} before changing lanes",
            link.from, link.lane, link.to, link.target, junction.id
        )));
    }
    if let Some(key) = prohibited.first() {
        return Err(invalid(format!(
            "Review restricted movement {key} at junction {} before changing lanes",
            junction.id
        )));
    }
    Ok(())
}

pub(super) fn validate_stencils(
    road: &AuthoredRoad,
    reserved: &[(f64, f64)],
) -> Result<(), CoreError> {
    use movara_core::road_layout::PavementKind::*;
    let mut order = road.stencils.iter().collect::<Vec<_>>();
    order.sort_by(|a, b| {
        a.lane
            .cmp(&b.lane)
            .then_with(|| a.station.total_cmp(&b.station))
    });
    for m in &order {
        let half = m.length * 0.5 + 0.25;
        if !(1.0..=9.).contains(&m.length)
            || matches!(m.kind, Gore | StopLine | YieldLine)
            || !road.lane_sections[0]
                .left
                .iter()
                .chain(&road.lane_sections[0].right)
                .any(|l| l.id == m.lane && l.lane_type == "driving")
            || (m.kind == OtherStencil
                && (m.text.trim().is_empty()
                    || m.text.chars().count() > 12
                    || m.text.chars().any(char::is_control)))
            || (m.kind != OtherStencil && !m.text.is_empty())
        {
            return Err(invalid("Check the lane, symbol, length and text"));
        }
        if !(half..=road.length - half).contains(&m.station)
            || reserved
                .iter()
                .any(|(a, b)| m.station > a - half && m.station < b + half)
        {
            return Err(invalid("Move the marking clear of junctions and road ends"));
        }
    }
    if order.windows(2).any(|p| {
        p[0].lane == p[1].lane
            && p[1].station - p[0].station < (p[0].length + p[1].length) * 0.5 + 0.25
    }) {
        return Err(invalid("Separate overlapping lane markings"));
    }
    Ok(())
}
pub(super) fn paint_stencils(road: &mut AuthoredRoad) -> Result<(), CoreError> {
    use movara_core::road_layout::PavementKind::*;
    for (i, m) in road.stencils.iter().enumerate() {
        let s = m.station;
        let center = road.eval_lane_center(0, m.lane, s)?;
        let reference = road.eval_reference_line(s)?;
        let width = match m.kind {
            ArrowThrough => m.length * 0.15,
            ArrowLeftRight | ArrowLeftThroughRight => m.length * 0.45,
            ArrowLeftThrough | ArrowThroughRight | ArrowLeftUturn | ArrowThroughUturn
            | ArrowUturn => m.length * 0.35,
            OtherStencil | StopText => (center.width * 0.72).min(2.8),
            _ => m.length * 0.25,
        };
        if width + 0.15 > center.width
            || center.curvature.abs() * m.length > 0.38
            || road.objects.iter().any(|o| {
                (o.object_type == "crosswalk" || matches!(o.pavement, Some(StopLine | YieldLine)))
                    && (s - o.s).abs() < (m.length + o.width) / 2. + 0.25
            })
        {
            return Err(invalid(
                "Use a shorter marking away from bends, crossings and stop lines",
            ));
        }
        let t = (center.position.y - reference.position.y) * reference.heading.cos()
            - (center.position.x - reference.position.x) * reference.heading.sin();
        road.spec.objects.push(RoadObjectSpec {
            temporary: false,
            invalidated: false,
            radius: None,
            crossing_owner: None,
            id: format!("stencil:{}:{i}", road.spec.id),
            name: match m.kind {
                StopText => "STOP".into(),
                OtherStencil => m.text.clone(),
                _ => "Direction arrow".into(),
            },
            outlines: vec![],
            details: Default::default(),
            object_type: "roadMark".into(),
            pavement: Some(m.kind),
            s,
            t,
            z_offset: 0.,
            hdg: center.heading - reference.heading,
            length: m.length,
            width,
            height: 0.,
        });
    }
    Ok(())
}
