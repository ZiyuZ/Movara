//! Compile local road axes without replacing the editable source roads.
mod axis;
mod connectors;
#[cfg(test)]
mod divided_tests;
mod guides;
mod identity;
mod imports;
mod intersection;
mod joins;
mod movements;
mod overlap;
mod tapers;

use crate::model::{AuthoredRoad, AuthoredSection, ProjectLayout};

pub(crate) use axis::validate_axis;
pub(crate) use identity::{JunctionDelta, JunctionIds};
pub(crate) use imports::segment;
pub use imports::{ImportedMovement, can_intersect_import, imported_movements};
pub(in crate::compile) use intersection::pose;
pub use intersection::{road_station, source_station};
pub(crate) use overlap::check_explicit;

use crate::compile::construction::{WIDTH, lane, road_crossing};
use crate::compile::{profile, section};
use crate::invalid;
use connectors::{
    Control, add_connection, branch_lanes, connection_road, connector, control, record_connection,
    tangent_path,
};
use imports::{attach, check_approach_space, clipped, trim_dividers};
use intersection::{crossings, curvature, strips};
use movara_core::CoreError;

use movara_core::road_layout::{
    ContactPoint, CubicPoly, JunctionConnection, JunctionLaneLink, JunctionSpec, LinkElementType,
    PlanGeometry, PlanGeometryKind, RoadLinkTarget, RoadObjectSpec, SignalSpec,
};
use std::borrow::Cow;
use std::f64::consts::FRAC_PI_2;

#[derive(Clone, Copy)]
struct Cut {
    visit: usize,
    at: f64,
    setback: [f64; 2],
    junction: Option<usize>,
}

struct Arm<'a> {
    center: movara_core::Vec3,
    source: &'a AuthoredRoad,
    visit: usize,
    station: f64,
    road: usize,
    inbound: i32,
    bearing: f64,
}

fn approach_layout<'a>(
    settings: Option<&'a crate::model::JunctionSettings>,
    road: &str,
    visit: usize,
    side: i32,
) -> Option<&'a crate::model::ApproachLayout> {
    settings?
        .approaches
        .iter()
        .find(|a| a.road == road && a.visit == visit && a.side == side)
}
fn closed(road: &AuthoredRoad) -> bool {
    road.roundabout
        || road.control_points.len() >= 4
            && road.control_points.first() == road.control_points.last()
}

pub(crate) fn resolve(
    layout: &ProjectLayout,
    controls: &std::collections::BTreeMap<String, crate::model::JunctionSettings>,
    ids: &JunctionIds,
) -> Result<movara_core::RoadLayout, CoreError> {
    resolve_with_spans(layout, controls, ids, &mut Default::default())
}

pub(crate) fn resolve_with_spans(
    layout: &ProjectLayout,
    controls: &std::collections::BTreeMap<String, crate::model::JunctionSettings>,
    ids: &JunctionIds,
    spans: &mut std::collections::BTreeMap<String, crate::model::RoadSpan>,
) -> Result<movara_core::RoadLayout, CoreError> {
    let mut input = Cow::Borrowed(layout);
    crate::compile::imported_widths::apply(&mut input)?;
    imports::apply(&mut input, controls)?;
    // Resolve access before generating cycle paths through intersections.
    // A profile edit may have lifted an ordinary street onto a viaduct
    // since its shoulder was drawn. Keep authored widths reversible.
    for i in 0..input.roads.len() {
        let r = &input.roads[i];
        if !r.auto_junctions
            || !r.lane_sections.iter().any(|s| {
                s.left
                    .iter()
                    .chain(&s.right)
                    .any(|l| l.automatic_shoulder())
            })
        {
            continue;
        }
        if r.shoulder_cycling() {
            continue;
        }
        for s in &mut input.to_mut().roads[i].lane_sections {
            for lane in s.left.iter_mut().chain(&mut s.right) {
                if lane.lane_type == "biking" && lane.automatic_shoulder() {
                    lane.lane_type = "shoulder".into();
                }
            }
        }
    }
    let resolved = resolve_roads(input, controls, ids, spans)?;
    Ok(resolved.into_geometry())
}

fn resolve_roads(
    input: Cow<'_, ProjectLayout>,
    controls: &std::collections::BTreeMap<String, crate::model::JunctionSettings>,
    ids: &JunctionIds,
    spans: &mut std::collections::BTreeMap<String, crate::model::RoadSpan>,
) -> Result<ProjectLayout, CoreError> {
    let layout = input.as_ref();
    for r in &layout.roads {
        if r.auto_junctions || can_intersect_import(r) {
            spans.insert(
                r.id.clone(),
                crate::model::RoadSpan::straight(r.id.clone(), 0., r.length),
            );
        }
    }
    if layout.divided_roads.len() < 2
        && !layout
            .roads
            .iter()
            .any(|r| r.auto_junctions || r.ramp_anchor.is_some())
    {
        ids.validate(0)?;
        layout.validate_controls()?;
        return Ok(input.into_owned());
    }
    layout.validate_authoring()?;
    let axes: Vec<_> = layout
        .roads
        .iter()
        .filter(|r| r.auto_junctions || can_intersect_import(r))
        .collect();
    let mut cuts = vec![Vec::new(); axes.len()];
    joins::ramp_cuts(layout, &axes, &mut cuts)?;
    let mut nodes = Vec::new();
    let mut joins = vec![];
    let mut trims = vec![[None; 2]; axes.len()];
    let mut ends = vec![[usize::MAX; 2]; axes.len()];
    for (i, a) in axes.iter().enumerate() {
        if a.auto_junctions && closed(a) {
            joins.push(joins::Join {
                a: joins::End { axis: i, side: 1 },
                b: joins::End { axis: i, side: 0 },
                trim: 0.,
            });
        }
    }
    let contacts = identity::contacts(layout, &axes)?;
    let mut entries = vec![Vec::new(); axes.len()];
    for hit in &contacts {
        for (k, s) in [(hit.i, hit.s), (hit.j, hit.t)] {
            if axes[k].roundabout {
                entries[k].push(s);
            }
        }
    }
    for hit in contacts {
        let identity::Contact {
            i,
            j,
            s,
            t,
            x,
            y,
            end_a,
            end_b,
            ..
        } = hit;
        let (a, b) = (axes[i], axes[j]);
        let ring = a.roundabout || b.roundabout;
        if ring && (a.roundabout && !end_b || b.roundabout && !end_a) {
            return Err(invalid(
                "End the approach on the roundabout instead of crossing the island",
            ));
        }
        if (end_a && closed(a)) || (end_b && closed(b)) {
            return Err(invalid("Move the junction away from the loop seam"));
        }
        if !a.auto_junctions && end_a || !b.auto_junctions && end_b {
            if end_a && end_b {
                continue;
            }
            return Err(invalid(
                "Connect a branch to the interior of the imported road",
            ));
        }
        if end_a && end_b {
            let a_end = joins::End {
                axis: i,
                side: usize::from(s > 0.),
            };
            let b_end = joins::End {
                axis: j,
                side: usize::from(t > 0.),
            };
            let join = joins::Join::new(
                a_end,
                b_end,
                x,
                y,
                section::bend_radius(a, s).max(section::bend_radius(b, t)),
            )?;
            for e in [a_end, b_end] {
                if trims[e.axis][e.side].replace(join.trim).is_some() {
                    return Err(invalid(
                        "Only two roads can meet end to end. Use a through road for a junction",
                    ));
                }
            }
            joins.push(join);
            continue;
        }
        let angle = (x - y).sin().abs().min(1.).asin();
        let corridors = [(i, s, x - y), (j, t, y - x)];
        let widths: [_; 2] = std::array::from_fn(|index| {
            let (axis, at, _) = corridors[index];
            let road = axes[axis];
            if let Some(opposite) = hit.opposite[index] {
                let span = section::clearance_span(road, at).max(section::clearance_span(
                    axes[opposite.axis],
                    opposite.station,
                ));
                [opposite.half_median + span; 2]
            } else {
                section::clearance_sides(road, at)
            }
        });
        let ordinal = ids.number(&hit.key(&axes), &hit)?;
        let suffix = if ordinal == 0 {
            String::new()
        } else {
            format!(":{ordinal}")
        };
        let id = format!("auto:{}+{}{suffix}", b.id, a.id);
        let geometry = controls
            .get(&id)
            .and_then(|c| c.geometry)
            .unwrap_or_default();
        geometry.validate()?;
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let bisector = x + (y - x).rem_euclid(PI) / 2.;
        let settings = controls.get(&id);
        let mut seen = std::collections::BTreeSet::new();
        for item in settings.into_iter().flat_map(|s| &s.approaches) {
            item.geometry.validate()?;
            if !seen.insert((&item.road, item.visit, item.side))
                || item.crossing.is_some_and(|w| !(0.5..=12.).contains(&w))
            {
                return Err(invalid(
                    "Use one layout per approach and a crosswalk width of 0.5 to 12 m",
                ));
            }
        }
        let junction = nodes.len();
        // Both carriageways share their corridor's envelope. Work in
        // the opposite travel direction for its return carriageway.
        let mut approaches = Vec::with_capacity(4);
        for (index, (axis, at, delta)) in corridors.into_iter().enumerate() {
            let visit = usize::from(index == 1 && i == j);
            approaches.push((axis, at, visit, index, delta));
            if let Some(opposite) = hit.opposite[index] {
                approaches.push((opposite.axis, opposite.station, 0, index, delta + PI));
            }
        }
        for (k, at, visit, index, delta) in approaches {
            let (own, cross) = (widths[index], widths[1 - index]);
            let r = axes[k];
            // A wider walk tapering into a narrower corner needs space for
            // its excess width along this arm as well as across the junction.
            let walks = section::sidewalks(r, at);
            let reserve = (walks[0].max(walks[1]) - 2.).max(0.);
            let mut setback = [0.; 2];
            for (index, side) in [-1, 1].into_iter().enumerate() {
                if side < 0 && at == 0. || side > 0 && at == r.length {
                    continue;
                }
                let local = approach_layout(settings, &r.id, visit, side);
                // Project each arm onto the facing edge of the intersecting road.
                // At a skew junction the nearest corner on our own cross section
                // depends on the signed headings, including on a self-crossing.
                let lateral = f64::from(side) * delta.sin();
                let facing = cross[usize::from(lateral > 0.)];
                let own_edge = own[usize::from(lateral * delta.cos() < 0.)];
                let edge = (facing + own_edge * delta.cos().abs()) / angle.sin();
                let clearance = if r.roundabout
                    && local.is_none()
                    && settings.is_none_or(|s| s.geometry.is_none())
                {
                    crate::compile::roundabout::clearance(
                        r.length,
                        &entries[k],
                        at,
                        side,
                        angle,
                        edge,
                        geometry.clearance,
                    )
                } else {
                    local.map_or(geometry.clearance, |a| a.geometry.clearance)
                };
                // Project the other road's edge onto this approach. At 90°
                // the mainline needs only the side road's width plus the return.
                let shift = if k == i { hit.median_offset } else { 0. };
                let d = edge + (clearance + reserve) / (angle / 2.).tan() + f64::from(side) * shift;
                // On a radial approach, measure the cut at the outside of the
                // circulating lanes. A tangent projection at the island edge
                // overestimates the arc needed by a wide multi-lane ring.
                let d = if r.roundabout
                    && delta.cos().abs() < 1e-7
                    && d >= r.length * angle * 0.4 / (2. * PI)
                {
                    let radius = r.length / (2. * PI);
                    let outer = radius + own[0] - (walks[0] - 2.).max(0.);
                    // Both walks occupy the same corner, so reserve their maximum.
                    let span = facing + clearance.max(reserve);
                    if span < outer {
                        radius * (span / outer).asin()
                    } else {
                        d
                    }
                } else {
                    d
                };
                setback[index] = d;
                let far = at + f64::from(side) * d;
                if clipped(r, at.min(far), at.max(far))
                    .iter()
                    .map(|g| curvature(*g).abs() * g.length)
                    .sum::<f64>()
                    >= angle * 0.4
                {
                    return Err(invalid(
                        "Bend too tight for this junction. Increase the radius or move the intersection",
                    ));
                }
            }
            let [lo, hi] = profile::range(r, at - setback[0], at + setback[1]);
            if hi - lo > 1e-6 {
                return Err(invalid(
                    "Keep the entire junction level or separate the roads vertically",
                ));
            }
            cuts[k].push(Cut {
                visit,
                at,
                setback,
                junction: Some(junction),
            });
        }
        nodes.push((
            JunctionSpec {
                central_island: None,
                context: Default::default(),
                direct: false,
                blocked_entries: Default::default(),
                signal_heading: bisector.rem_euclid(FRAC_PI_2) - FRAC_PI_4,
                id,
                name: format!("Junction {} + {}{suffix}", b.id, a.id),
                connections: vec![],
            },
            Vec::new(),
            end_a || end_b,
            ring,
            if a.auto_junctions {
                a.junction_crosswalk_width
            } else {
                b.junction_crosswalk_width
            },
        ));
    }
    ids.validate(nodes.len())?;
    let mut resolved = ProjectLayout {
        plaza_walks: layout.plaza_walks.clone(),
        divided_roads: vec![],
        context: layout.context.clone(),
        name: layout.name.clone(),
        roads: vec![],
        junctions: layout.junctions.clone(),
    };
    let mut axes_cuts = cuts.into_iter().enumerate();
    let mut imported = vec![];
    let mut seams = Vec::new();
    let mut tails = std::collections::BTreeMap::new();
    // A side track joins partner switches as one road. Splitting that road would
    // lose this relationship even if neither contact lies inside the cut.
    let mut tracks = std::collections::BTreeSet::new();
    for road in &layout.roads {
        if let Some(rail) = &road.railroad {
            for sw in &rail.switches {
                tracks.extend([&road.id, &sw.main.road, &sw.side.road]);
            }
        }
    }
    for source in &layout.roads {
        if !source.stencils.is_empty() && (!source.auto_junctions || source.roundabout) {
            return Err(invalid("Choose a drawn road for markings"));
        }
        if !source.auto_junctions && !can_intersect_import(source) {
            if source.has_reference() {
                imported.push([resolved.roads.len(); 2]);
            }
            resolved.roads.push(source.clone());
            continue;
        }
        let (axis, mut cuts) = axes_cuts.next().unwrap();
        if !source.auto_junctions && cuts.is_empty() {
            imported.push([resolved.roads.len(); 2]);
            resolved.roads.push(source.clone());
            continue;
        }
        let [lo, hi] = trims[axis].map(|d| d.unwrap_or(0.));
        if tracks.contains(&source.id) && (!cuts.is_empty() || lo > 0. || hi > 0.) {
            return Err(invalid(format!(
                "Road {} is attached to a railroad switch. Keep its track intact",
                source.id
            )));
        }
        if source.length - lo - hi < 0.1 {
            return Err(invalid(
                "Road too short for the corner. Move an endpoint farther away",
            ));
        }
        // Only constant profiles can continue across a trimmed interval.
        let mut reserved = Vec::new();
        if trims[axis][0].is_some() {
            reserved.push((0., lo));
        }
        if trims[axis][1].is_some() {
            reserved.push((source.length - hi, source.length));
        }
        for cut in &cuts {
            reserved.push((
                (cut.at - cut.setback[0]).max(0.),
                (cut.at + cut.setback[1]).min(source.length),
            ));
        }
        let s = &source.lane_sections[0];
        if !source.auto_junctions {
            imports::add_seams(source, &mut cuts, &mut reserved)?;
            imports::check_clear(source, &reserved)?;
        } else {
            for &(a, b) in &reserved {
                for l in s.left.iter().chain(&s.right) {
                    for (i, p) in l.widths.iter().enumerate() {
                        let end = l.widths.get(i + 1).map_or(source.length, |p| p.s0);
                        if end > a && p.s0 < b && (p.c != 0. || p.d != 0.) {
                            return Err(invalid(
                                "Keep width transitions outside joins and junctions",
                            ));
                        }
                    }
                }
            }
            tapers::add_cuts(source, &mut cuts, &mut reserved)?;
            movements::validate_stencils(source, &reserved)?;
            for sign in &source.signals {
                if !(0.5..=source.length - 0.5).contains(&sign.s)
                    || reserved
                        .iter()
                        .any(|&(a, b)| sign.s > a - 0.5 && sign.s < b + 0.5)
                    || source
                        .objects
                        .iter()
                        .any(|w| (sign.s - w.s).abs() < w.width / 2. + 0.5)
                {
                    return Err(invalid(
                        "Keep speed signs clear of road ends, crosswalks and junctions",
                    ));
                }
            }
            for w in &source.objects {
                let half = 0.5 * w.width + 0.5;
                if w.s < half
                    || w.s + half > source.length
                    || reserved
                        .iter()
                        .any(|&(a, b)| w.s + half > a && w.s - half < b)
                {
                    return Err(invalid(
                        "Keep manual crosswalks away from road ends and junctions",
                    ));
                }
            }
        }
        ends[axis][0] = resolved.roads.len();
        if cuts.is_empty() {
            let mut road = segment(source, 0, lo, source.length - hi)?;
            section::finish_walks(&mut road)?;
            trim_dividers(&mut road, 0);
            movements::paint_stencils(&mut road)?;
            ends[axis][1] = resolved.roads.len();
            spans.insert(
                road.id.clone(),
                crate::model::RoadSpan::straight(source.id.clone(), lo, source.length - hi),
            );
            resolved.roads.push(road);
            continue;
        }
        if cuts.iter().any(|c| {
            (c.at == 0. && trims[axis][0].is_some())
                || (c.at == source.length && trims[axis][1].is_some())
        }) {
            return Err(invalid("A joined endpoint cannot also be a junction arm"));
        }
        cuts.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut index = 0;
        for i in 0..=cuts.len() {
            let prev = i.checked_sub(1).map(|x| cuts[x]);
            let next = cuts.get(i).copied();
            if i == 0 && cuts[0].at == 0. || i == cuts.len() && cuts[i - 1].at == source.length {
                continue;
            }
            let start = prev.map_or(lo, |c| c.at + c.setback[1]);
            let end = next.map_or(source.length - hi, |c| c.at - c.setback[0]);
            let has_transition = [prev, next]
                .into_iter()
                .flatten()
                .any(|c| c.junction.is_none());
            if source.roundabout {
                // The seam joins two halves of one continuous stretch.
                // Reserve a metre per end for the circulation lane.
                let minimum = if prev.is_none() || next.is_none() {
                    1.
                } else {
                    2.
                };
                if end - start < minimum - 1e-7 {
                    return Err(invalid(
                        "Move the circular road entrances apart or increase the radius",
                    ));
                }
            } else if has_transition && (prev.is_none() || next.is_none()) {
                if end - start < 3. - 1e-7 {
                    return Err(invalid(
                        "Leave 3 m of clear road at the end of a transition",
                    ));
                }
            } else if end - start < 10. - 1e-7 {
                if has_transition {
                    return Err(invalid("Leave 10 m between transitions and junctions"));
                }
                return Err(invalid(format!(
                    "Road {} needs 10 m of clear road beyond each junction. Extend the road or move the crossing",
                    source.id
                )));
            }
            let mut part = segment(source, index, start, end)?;
            let mut span = crate::model::RoadSpan::straight(source.id.clone(), start, end);
            span.first_section = section::index_at(source, start);
            if source.auto_junctions {
                tapers::shape(&mut part, start, end, &mut span.curbs)?;
            } else {
                imports::slice(&mut part, start, end, source);
            }
            let original_objects = if source.auto_junctions {
                0
            } else {
                part.objects.len()
            };
            let original_signals = part.signals.len();
            for (cut, at_start) in [(prev, true), (next, false)] {
                let Some(cut) = cut else { continue };
                let Some(junction) = cut.junction else {
                    continue;
                };
                let (node, arms, tee, ring, width) = &mut nodes[junction];
                let branch = cut.at == 0. || cut.at == source.length;
                let automatic = if source.auto_junctions {
                    let cross = &part.lane_sections[0];
                    source.junction_crosswalk_width.filter(|_| {
                        section::has_walk(&cross.left) && section::has_walk(&cross.right)
                    })
                } else {
                    let cross = &part.lane_sections[0];
                    [&cross.left, &cross.right]
                        .iter()
                        .all(|side| side.last().is_some_and(|l| l.lane_type == "sidewalk"))
                        .then_some(*width)
                        .flatten()
                };
                let geometry = controls
                    .get(&node.id)
                    .and_then(|c| c.geometry)
                    .unwrap_or_default();
                let local = approach_layout(
                    controls.get(&node.id),
                    &source.id,
                    cut.visit,
                    if at_start { 1 } else { -1 },
                );
                let geometry = local.map_or(geometry, |a| a.geometry);
                let automatic = local.map_or(automatic, |a| a.crossing);
                if automatic.is_some()
                    && (source.roundabout
                        || [&part.lane_sections[0].left, &part.lane_sections[0].right]
                            .iter()
                            .any(|s| s.last().is_none_or(|l| l.lane_type != "sidewalk")))
                {
                    return Err(invalid(
                        "A crossing needs public sidewalks on both sides of the approach",
                    ));
                }
                if automatic.is_some_and(|width| width + geometry.crossing_offset > part.length) {
                    return Err(invalid("Leave room for the crosswalk on the approach"));
                }
                let key = movara_core::road_layout::ApproachKey {
                    junction: node.id.clone(),
                    road: source.id.clone(),
                    visit: cut.visit,
                    side: if at_start { 1 } else { -1 },
                };
                span.approaches[usize::from(!at_start)] = Some(key.clone());
                attach(
                    &mut part,
                    at_start,
                    &key,
                    automatic,
                    geometry.crossing_offset,
                );
                use crate::model::JunctionControl;
                let setting = controls.get(&node.id).and_then(|s| s.control.as_ref());
                let kind = match setting {
                    Some(JunctionControl::Yield { road }) => {
                        (road == &source.id).then_some(Control::Yield)
                    }
                    Some(JunctionControl::Uncontrolled) => None,
                    Some(JunctionControl::Approaches { signs }) => signs
                        .iter()
                        .find(|s| {
                            s.road == source.id
                                && s.visit == cut.visit
                                && s.side == if at_start { 1 } else { -1 }
                        })
                        .map(|s| match s.sign {
                            crate::model::ApproachControl::Stop => Control::Stop,
                            crate::model::ApproachControl::Yield => Control::Yield,
                        }),
                    Some(JunctionControl::AllStop) => Some(Control::Stop),
                    None if *ring => branch.then_some(Control::Yield),
                    None if *tee => branch.then_some(Control::Stop),
                    None | Some(JunctionControl::Signals) => Some(Control::Light),
                };
                if let Some(kind) = kind
                    && section::counts(&part)[usize::from(at_start)] > 0
                {
                    control(&mut part, kind, at_start);
                    let setback = automatic.map_or(0., |width| width + geometry.crossing_offset)
                        + geometry.stop_gap;
                    if part.length < setback + 0.5 {
                        return Err(invalid("Crosswalk leaves no space for the stop line"));
                    }
                    let s = if at_start {
                        setback
                    } else {
                        part.length - setback
                    };
                    part.objects.last_mut().unwrap().s = s;
                    let signal = part.spec.signals.last_mut().unwrap();
                    signal.s = s;
                    signal.approach = Some(key);
                    let line = part.spec.objects.last_mut().unwrap();
                    let cross = &part.spec.lane_sections[0];
                    let lanes = if at_start { &cross.left } else { &cross.right };
                    let side = if at_start { 1. } else { -1. };
                    line.length = section::carriageway(lanes, line.s);
                    line.t = side * line.length / 2.;
                    signal.t = side * (line.length + section::post_inset(lanes, line.s, 0.75));
                }
                arms.push(Arm {
                    center: source.eval_reference_line(cut.at)?.position,
                    source,
                    visit: cut.visit,
                    station: if at_start { start } else { end },
                    road: resolved.roads.len(),
                    inbound: if at_start { 1 } else { -1 },
                    bearing: (source.eval_reference_line(cut.at)?.heading
                        + if at_start { 0. } else { std::f64::consts::PI })
                    .rem_euclid(std::f64::consts::TAU),
                });
            }
            if source.auto_junctions {
                section::finish_walks(&mut part)?;
            } else {
                imports::finish_walks(&mut part, original_objects);
            }
            check_approach_space(&part, original_signals, original_objects)?;
            if source.auto_junctions
                && part.signals[..original_signals].iter().any(|sign| {
                    part.objects.iter().any(|w| {
                        (w.object_type == "crosswalk" && (w.s - sign.s).abs() < w.width / 2. + 0.5)
                            || (w.pavement.is_some() && (w.s - sign.s).abs() < 0.5)
                    })
                })
            {
                return Err(invalid(
                    "Keep speed signs clear of road ends, crosswalks and junctions",
                ));
            }
            trim_dividers(&mut part, original_objects);
            movements::paint_stencils(&mut part)?;
            ends[axis][1] = resolved.roads.len();
            spans.insert(part.id.clone(), span);
            resolved.roads.push(part);
            if prev.is_some_and(|c| c.junction.is_none()) {
                if source.auto_junctions {
                    tapers::link(&mut resolved.roads, ends[axis][1]);
                } else {
                    seams.push(ends[axis][1]);
                }
            }
            index += 1;
        }
        if !source.auto_junctions {
            imported.push(ends[axis]);
            tails.insert(source.id.clone(), resolved.roads[ends[axis][1]].id.clone());
        }
    }
    imports::rebind(&mut resolved, &tails)?;
    imports::rebind_crossings(&mut resolved, spans)?;
    // Connect internal seams only after external end references have moved.
    for i in seams {
        imports::link_seam(&mut resolved.roads, i);
    }
    for join in joins {
        let n = resolved.roads.len();
        join.build(&ends, &mut resolved.roads)?;
        if let Some(bend) = resolved.roads.get(n) {
            let owner = &resolved.roads[ends[join.a.axis][join.a.side]];
            let span = spans[&owner.id].corner(join.a.side == 0);
            spans.insert(bend.id.clone(), span);
        }
    }
    joins::connect_ramps(&mut resolved, spans)?;
    joins::connect_imports(&axes, &ends, &imported, &mut resolved.roads)?;
    let mut links = vec![];
    for (mut node, mut arms, _, _, _) in nodes {
        let settings = controls.get(&node.id);
        if settings
            .into_iter()
            .flat_map(|s| &s.approaches)
            .any(|item| {
                !arms.iter().any(|a| {
                    a.source.id == item.road && a.visit == item.visit && a.inbound == item.side
                })
            })
        {
            return Err(invalid("Unknown approach in junction layout"));
        }
        if let Some(crate::model::JunctionControl::Approaches { signs }) =
            settings.and_then(|s| s.control.as_ref())
        {
            let mut unique = std::collections::BTreeSet::new();
            for sign in signs {
                if !unique.insert((&sign.road, sign.visit, sign.side))
                    || !arms.iter().any(|a| {
                        a.source.id == sign.road
                            && a.visit == sign.visit
                            && a.inbound == sign.side
                            && section::counts(&resolved.roads[a.road])[usize::from(a.inbound > 0)]
                                > 0
                    })
                {
                    return Err(invalid("Choose one sign per incoming approach"));
                }
            }
        }
        if let Some(crate::model::JunctionControl::Yield { road }) =
            settings.and_then(|s| s.control.as_ref())
        {
            let has_inlet = |a: &Arm<'_>| {
                section::counts(&resolved.roads[a.road])[usize::from(a.inbound > 0)] > 0
            };
            if !arms.iter().any(|a| &a.source.id == road && has_inlet(a))
                || !arms.iter().any(|a| &a.source.id != road && has_inlet(a))
            {
                return Err(invalid(
                    "Yield requires incoming lanes from two distinct roads",
                ));
            }
        }
        movements::connect(
            &mut node,
            &mut resolved.roads,
            &mut arms,
            settings,
            &mut links,
        )?;
        resolved.junctions.push(node);
    }
    // The central island has no public sidewalk. Remove its construction
    // offset after the seam is connected, before the walking graph is built.
    for r in &mut resolved.roads {
        if axes
            .iter()
            .any(|a| a.roundabout && spans.get(&r.id).is_some_and(|p| p.road == a.id))
        {
            r.lane_sections[0].left.clear();
        }
    }
    resolved.roads.extend(links);
    Ok(resolved)
}
