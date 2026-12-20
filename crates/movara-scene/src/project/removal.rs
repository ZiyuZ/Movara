//! User-facing deletion differs from replacing a record during a split or undo.
//! Edit the final set of contacts once, independent of selection order.
use super::*;
use movara_core::road_layout::{LinkElementType, RoadLinkTarget};
use std::borrow::BorrowMut;

fn clear_lane_links<L: BorrowMut<movara_core::LaneSpec>>(
    sections: &mut [movara_core::LaneSection<L>],
    length: f64,
    start: bool,
) {
    let last = sections.len().saturating_sub(1);
    let Some(section) = sections.get_mut(if start { 0 } else { last }) else {
        return;
    };
    // A temporary section may stop in the middle of the road. Its links still
    // serve the transition back to the permanent layer.
    if start && section.s > 1e-7
        || !start
            && section
                .length
                .is_some_and(|n| section.s + n < length - 1e-7)
    {
        return;
    }
    for l in section
        .left
        .iter_mut()
        .chain(&mut section.right)
        .chain(&mut section.center)
    {
        if start {
            l.borrow_mut().predecessors = Default::default();
        } else {
            l.borrow_mut().successors = Default::default();
        }
    }
}

fn disconnect(road: &mut AuthoredRoad, start: bool) {
    if start {
        road.predecessor = None;
    } else {
        road.successor = None;
    }
    clear_lane_links(&mut road.spec.lane_sections, road.spec.length, start);
    if let Some(layer) = &mut road.spec.temporary_lanes {
        clear_lane_links(&mut layer.lane_sections, road.spec.length, start);
    }
}

pub(super) fn delete(
    layout: &mut ProjectLayout,
    ids: &BTreeSet<String>,
    undo: &mut Inverse,
) -> Result<(), CoreError> {
    if ids.is_empty() {
        return Err(invalid("Select roads to delete"));
    }
    let found = layout.roads.iter().filter(|r| ids.contains(&r.id)).count();
    if found != ids.len() {
        return Err(invalid("Unknown road in selection"));
    }
    // Station-anchored ramps depend on the host. Other roads linked at a
    // direct junction have independent lifetimes.
    let mut ids = ids.clone();
    ids.extend(
        layout
            .roads
            .iter()
            .filter(|r| {
                r.ramp_anchor
                    .as_ref()
                    .is_some_and(|a| ids.contains(&a.road))
            })
            .map(|r| r.id.clone())
            .collect::<Vec<_>>(),
    );
    let by_id = layout
        .roads
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect::<BTreeMap<_, _>>();
    let mut connectors = BTreeSet::new();
    for j in layout.junctions.iter().filter(|j| !j.direct) {
        for c in &j.connections {
            let Some(road) = by_id.get(c.connecting_road.as_str()) else {
                continue;
            };
            if road.junction_id.as_ref() != Some(&j.id) {
                continue;
            }
            if ids.contains(&c.incoming_road)
                || road
                    .predecessor
                    .iter()
                    .chain(&road.successor)
                    .any(|l| l.element_type == LinkElementType::Road && ids.contains(&l.element_id))
            {
                connectors.insert(road.id.clone());
            }
        }
    }
    ids.extend(connectors);
    let mut changed = BTreeMap::new();
    for i in (0..layout.junctions.len()).rev() {
        let j = &mut layout.junctions[i];
        let touches = |c: &movara_core::road_layout::JunctionConnection| {
            ids.contains(&c.incoming_road) || ids.contains(&c.connecting_road)
        };
        if !j.connections.iter().any(touches) {
            continue;
        }
        if j.context.span.is_some() || !j.context.paths.is_empty() {
            return Err(invalid(format!(
                "Junction {} has virtual road contacts or crossing paths that require explicit reassignment",
                j.id
            )));
        }
        undo.push(HistoryOp::JunctionRecord {
            id: j.id.clone(),
            index: i,
            record: Some(Box::new(j.clone())),
        });
        j.connections.retain(|c| !touches(c));
        j.blocked_entries
            .retain(|pair| pair.iter().all(|k| !ids.contains(&k.road_id)));
        j.context
            .priorities
            .retain(|pair| pair.iter().all(|r| !ids.contains(r)));
        let mut members: BTreeSet<_> = j
            .connections
            .iter()
            .flat_map(|c| [c.incoming_road.clone(), c.connecting_road.clone()])
            .collect();
        if !j.direct {
            for connection in &j.connections {
                if let Some(r) = by_id.get(connection.connecting_road.as_str()) {
                    members.extend(
                        r.predecessor
                            .iter()
                            .chain(&r.successor)
                            .filter(|l| l.element_type == LinkElementType::Road)
                            .map(|l| l.element_id.clone()),
                    );
                }
            }
        }
        changed.insert(j.id.clone(), members);
        if j.connections.is_empty() {
            layout.junctions.remove(i);
        }
    }
    for (i, r) in layout.roads.iter_mut().enumerate() {
        if ids.contains(&r.id) {
            continue;
        }
        let lost = |link: &RoadLinkTarget| match link.element_type {
            LinkElementType::Road => ids.contains(&link.element_id),
            LinkElementType::Junction => changed
                .get(&link.element_id)
                .is_some_and(|roads| !roads.contains(&r.id)),
        };
        let start = r.predecessor.as_ref().is_some_and(lost);
        let end = r.successor.as_ref().is_some_and(lost);
        if !start && !end {
            continue;
        }
        if let Some(j) = &r.junction_id {
            return Err(invalid(format!(
                "Connecting road {} in junction {j} must keep both endpoints",
                r.id
            )));
        }
        // Inverse operations are replayed in reverse order, once the deleted
        // roads have already been restored to their original slots.
        undo.push(HistoryOp::AddRoad {
            road: Box::new(r.clone()),
            index: Some(i),
        });
        undo.push(HistoryOp::RemoveRoad { id: r.id.clone() });
        if start {
            disconnect(r, true);
        }
        if end {
            disconnect(r, false);
        }
    }
    for i in (0..layout.roads.len()).rev() {
        if ids.contains(&layout.roads[i].id) {
            undo.push(HistoryOp::AddRoad {
                road: Box::new(layout.roads.remove(i)),
                index: Some(i),
            });
        }
    }
    // Empty projects skip network compilation but may still contain references.
    if layout.roads.is_empty() {
        layout.validate_authoring()?;
    }
    Ok(())
}
