//! Resolve physical lane links into directed edges before applying movement permissions.
use super::*;

pub(crate) fn lane_edges(
    map: &RoadLayout,
    roads: &BTreeMap<&str, &RoadSpec>,
    lanes: &[DirectedLane],
    indices: &BTreeMap<LaneKey, usize>,
) -> Result<Vec<(usize, usize)>, CoreError> {
    let mut edges = Vec::new();
    let mut shared_tips = Vec::new();
    let index = |road: &RoadSpec, section_index, spec: &LaneSpec, forward: bool| {
        indices
            .get(&LaneKey {
                opposite: spec.forward(road) != forward,
                road_id: road.id.clone(),
                section_index,
                lane_id: spec.id,
            })
            .copied()
    };
    for lane in lanes {
        let road = roads[lane.key.road_id.as_str()];
        let section = lane.key.section_index;
        let spec = lane_at(road, section, lane.key.lane_id)?;
        let forward = lane.road_s_direction > 0.;
        // Read both ends to honor declarations present on only one side of a connection.
        for (at_end, link_id, road_link) in [
            (false, &spec.predecessors.permanent, &road.predecessor),
            (true, &spec.successors.permanent, &road.successor),
        ]
        .into_iter()
        .flat_map(|(end, ids, road)| ids.iter().map(move |&id| (end, id, road)))
        {
            let is_exit = at_end == forward;
            let Some((target, target_section, target_contact)) =
                linked_section(roads, road, section, at_end, road_link.as_ref())?
            else {
                continue;
            };
            let other = lane_at(target, target_section, link_id)?;
            if !other.is_travel_lane() {
                continue;
            }
            let enters_forward = target_contact == ContactPoint::Start;
            let Some(other_index) = index(target, target_section, other, enters_forward == is_exit)
            else {
                // A one-way neighbor can only meet one of the two traversals.
                if spec.bidirectional() {
                    continue;
                }
                return Err(map_error(format!(
                    "road {} lane {} has an incompatible travel direction to road {} lane {link_id}",
                    road.id, spec.id, target.id
                )));
            };
            let (a, b, entry) = if is_exit {
                (lane.index, other_index, other)
            } else {
                (other_index, lane.index, spec)
            };
            // At bidirectional connector entrances, only junction connections
            // authorize travel. A lane link at the far end also serves as an
            // exit and must not create a reverse turn on its own.
            if !(entry.bidirectional() && lanes[b].is_junction_lane && !lanes[a].is_junction_lane) {
                edges.push((a, b));
            }
        }
    }

    for junction in &map.junctions {
        for connection in &junction.connections {
            let incoming = roads
                .get(connection.incoming_road.as_str())
                .copied()
                .ok_or_else(|| {
                    map_error(format!(
                        "junction {} references unknown incoming road {}",
                        junction.id, connection.incoming_road
                    ))
                })?;
            let connecting = roads
                .get(connection.connecting_road.as_str())
                .copied()
                .ok_or_else(|| {
                    map_error(format!(
                        "junction {} references unknown connecting road {}",
                        junction.id, connection.connecting_road
                    ))
                })?;
            let touches = |road: &RoadSpec, contact: ContactPoint| {
                let link = match contact {
                    ContactPoint::Start => &road.predecessor,
                    ContactPoint::End => &road.successor,
                };
                link.as_ref().is_some_and(|l| {
                    l.element_type == LinkElementType::Junction && l.element_id == junction.id
                })
            };
            if junction.direct && !touches(connecting, connection.contact_point) {
                return Err(map_error(format!(
                    "linked road {} does not meet direct junction {} at its declared contact",
                    connecting.id, junction.id
                )));
            }
            let entry = section_at(connecting, connection.contact_point);
            for link in &connection.lane_links {
                if link.from == 0 || link.to == 0 {
                    continue;
                }
                let target = lane_at(connecting, entry, link.to)?;
                if !target.is_travel_lane() {
                    continue;
                }
                let start = connection.contact_point == ContactPoint::Start;
                let back = if start {
                    &connecting.predecessor
                } else {
                    &connecting.successor
                };
                let contact = back
                    .as_ref()
                    .filter(|l| {
                        l.element_type == LinkElementType::Road && l.element_id == incoming.id
                    })
                    .and_then(|l| l.contact_point);
                let linked =
                    touches(incoming, ContactPoint::Start) || touches(incoming, ContactPoint::End);
                let mut candidates = [ContactPoint::Start, ContactPoint::End]
                    .into_iter()
                    .filter(|&end| {
                        contact.is_none_or(|at| at == end)
                            && (!(linked || junction.direct) || touches(incoming, end))
                    })
                    .filter_map(|end| {
                        let exit = section_at(incoming, end);
                        let source = lane_at(incoming, exit, link.from).ok()?;
                        let forward = end == ContactPoint::End;
                        (!source.is_travel_lane()
                            || source.bidirectional()
                            || source.forward(incoming) == forward)
                            .then_some((exit, source, forward))
                    });
                let Some((exit, source, forward)) = candidates.next() else {
                    return Err(map_error(format!(
                        "incoming road {} lane {} does not lead to {}junction {}",
                        incoming.id,
                        link.from,
                        if junction.direct { "direct " } else { "" },
                        junction.id
                    )));
                };
                if candidates.next().is_some() {
                    return Err(map_error(format!(
                        "ambiguous incoming road {} lane {} at junction {}",
                        incoming.id, link.from, junction.id
                    )));
                }
                if !source.is_travel_lane() {
                    continue;
                }
                let Some(to) = index(connecting, entry, target, start) else {
                    return Err(map_error(format!(
                        "junction {} connects to the exit of road {} lane {}",
                        junction.id, connecting.id, link.to
                    )));
                };
                let from =
                    index(incoming, exit, source, forward).expect("driving lane was sampled");
                edges.push((from, to));
                if junction.direct {
                    // A laneLink describes a physical contact and cannot
                    // name a zero-width end. At a shared tip two paths
                    // use that same contact. Expand only the narrow end,
                    // and only after applying the physical link's bans.
                    let shared = |road: &RoadSpec, i: usize, start: bool| {
                        let lane = &lanes[i];
                        let id = lane.taper_lane?;
                        if id != lane.key.lane_id + lane.key.lane_id.signum() {
                            return None;
                        }
                        let outer = lane_at(road, lane.key.section_index, id).ok()?;
                        let taper = outer.taper?;
                        if taper.mode != crate::road_layout::TaperMode::Shared
                            || (taper.tip == 0.) != start
                        {
                            return None;
                        }
                        index(
                            road,
                            lane.key.section_index,
                            outer,
                            lane.road_s_direction > 0.,
                        )
                    };
                    let a = shared(incoming, from, !forward);
                    let b = shared(connecting, to, start);
                    if a.is_some() || b.is_some() {
                        shared_tips.push(((from, to), a, b));
                    }
                }
            }
        }
    }
    // Both the road links and the junction can declare the same edge.
    // Apply permissions after collecting all declarations, without removing
    // the connector surface or disconnecting other approaches to that lane.
    let mut blocked = BTreeSet::new();
    for j in &map.junctions {
        for [from, via] in &j.blocked_entries {
            let bad = || {
                map_error(format!(
                    "Junction {} has an invalid blocked entry from {from:?} to {via:?}",
                    j.id
                ))
            };
            let a = *indices.get(from).ok_or_else(bad)?;
            let b = *indices.get(via).ok_or_else(bad)?;
            if j.direct {
                if !j.connections.iter().any(|c| {
                    c.incoming_road == from.road_id
                        && c.connecting_road == via.road_id
                        && c.lane_links
                            .iter()
                            .any(|l| l.from == from.lane_id && l.to == via.lane_id)
                }) || !edges.contains(&(a, b))
                {
                    return Err(bad());
                }
                blocked.insert((a, b));
                continue;
            }
            // Exterior pairs are resolved after the entire graph is connected.
            if !lanes[a].is_junction_lane && !lanes[b].is_junction_lane {
                continue;
            }
            let connector = |id: &str| {
                roads[id].junction_id.as_ref() == Some(&j.id)
                    && j.connections.iter().any(|c| c.connecting_road == id)
            };
            let entry = !lanes[a].is_junction_lane
                && connector(&via.road_id)
                && j.connections
                    .iter()
                    .any(|c| c.incoming_road == from.road_id && c.connecting_road == via.road_id);
            let fork =
                connector(&from.road_id) && (!lanes[b].is_junction_lane || connector(&via.road_id));
            if !(entry || fork) || !edges.contains(&(a, b)) {
                return Err(bad());
            }
            blocked.insert((a, b));
        }
    }
    if !blocked.is_empty() {
        edges.retain(|e| !blocked.contains(e));
        for &(from, _) in &blocked {
            if !edges.iter().any(|&(a, _)| a == from) {
                return Err(map_error("Keep at least one exit open per approach"));
            }
        }
    }
    for ((from, to), a, b) in shared_tips {
        if blocked.contains(&(from, to)) {
            continue;
        }
        if let Some(i) = a {
            edges.push((i, to));
        }
        if let Some(j) = b {
            edges.push((from, j));
        }
        if let (Some(i), Some(j)) = (a, b) {
            edges.push((i, j));
        }
    }
    Ok(edges)
}
