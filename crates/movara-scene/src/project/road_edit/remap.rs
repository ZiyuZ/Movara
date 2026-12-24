//! Remap source contacts when a road is split, joined or renamed.
use super::*;
// Identify movements by their two physical contacts, including self-crossings.
pub(in crate::project) struct Movement {
    pub(in crate::project) link: MovementRule,
    pub(in crate::project) junction: String,
    pub(in crate::project) id: String,
    from: Point,
    to: Point,
}
fn movements(layout: &ProjectLayout, ids: &JunctionIds) -> Result<Vec<Movement>, CoreError> {
    automatic_movements(layout, &BTreeMap::new(), ids)
}

pub(in crate::project) fn automatic_movements(
    layout: &ProjectLayout,
    settings: &BTreeMap<String, JunctionSettings>,
    ids: &JunctionIds,
) -> Result<Vec<Movement>, CoreError> {
    // Keep the actual junction geometry, including per-approach clearances.
    let mut automatic = settings.clone();
    for s in automatic.values_mut() {
        s.links.clear();
        s.curves.clear();
        s.prohibited.clear();
    }
    let mut spans = BTreeMap::new();
    let resolved = crate::compile::resolve_with_spans(layout, &automatic, ids, &mut spans)?;
    collect_movements(layout, &resolved, &spans)
}

pub(in crate::project) fn collect_movements(
    layout: &ProjectLayout,
    resolved: &movara_core::RoadLayout,
    spans: &BTreeMap<String, RoadSpan>,
) -> Result<Vec<Movement>, CoreError> {
    let roads: BTreeMap<_, _> = resolved.roads.iter().map(|r| (&r.id, r)).collect();
    let mut result = vec![];
    for j in &resolved.junctions[layout.junctions.len()..] {
        if j.direct {
            continue;
        }
        for c in &j.connections {
            let r = roads[&c.connecting_road];
            let lane = &r.lane_sections[0].right[0];
            let axis = |id: &str| spans[id].road.clone();
            result.push(Movement {
                link: MovementRule {
                    visits: c.visits,
                    from: axis(&c.incoming_road),
                    lane: lane.predecessors.unique().unwrap(),
                    to: axis(&r.successor.as_ref().unwrap().element_id),
                    target: lane.successors.unique().unwrap(),
                },
                junction: j.id.clone(),
                id: c.id.clone(),
                from: point(r, 0.)?,
                to: point(r, r.length)?,
            });
        }
    }
    Ok(result)
}

pub(in crate::project) fn replace<const N: usize>(
    layout: &mut ProjectLayout,
    controls: &mut BTreeMap<String, JunctionSettings>,
    undo: &mut Inverse,
    junction_ids: &mut JunctionIds,
    indices: &[usize],
    roads: [AuthoredRoad; N],
) -> Result<(), CoreError> {
    junction_ids.refresh(layout, false)?;
    let before = if controls.is_empty() {
        vec![]
    } else {
        movements(layout, junction_ids)?
    };
    let at = indices[0] - indices.iter().filter(|&&i| i < indices[0]).count();
    let ids: Vec<_> = indices
        .iter()
        .map(|&i| layout.roads[i].id.clone())
        .collect();
    for id in ids {
        HistoryOp::RemoveRoad { id }.apply(layout, controls, undo, junction_ids)?;
    }
    for (n, r) in roads.into_iter().enumerate() {
        HistoryOp::AddRoad {
            road: Box::new(r),
            index: Some(at + n),
        }
        .apply(layout, controls, undo, junction_ids)?;
    }
    junction_ids.refresh(layout, true)?;
    if controls.is_empty() {
        return Ok(());
    }
    let after = movements(layout, junction_ids)?;
    let mut mapped = BTreeMap::new();
    let conflict = || invalid("Cannot preserve junction settings here. Choose a different point");
    for (key, settings) in controls.iter() {
        if layout.junctions.iter().any(|j| &j.id == key) {
            mapped.insert(key.clone(), settings.clone());
            continue;
        }
        let mut target = None;
        let mut prohibited = BTreeSet::new();
        // A hand-drawn link can have a different path from every automatic
        // movement. Remap its two lane ends independently across a split.
        let mut links = BTreeSet::new();
        let mut endpoints = BTreeMap::new();
        let mut yielding_road = None;
        let mut inlets = BTreeMap::new();
        for old in before.iter().filter(|m| &m.junction == key) {
            let new = after
                .iter()
                .find(|m| near(m.from, old.from) && near(m.to, old.to))
                .ok_or_else(conflict)?;
            if target
                .replace(&new.junction)
                .is_some_and(|j| j != &new.junction)
            {
                return Err(conflict());
            }
            inlets.insert(
                (&old.link.from, old.link.visits[0], old.link.lane.signum()),
                (&new.link.from, new.link.visits[0], new.link.lane.signum()),
            );
            if let Some(JunctionControl::Yield { road }) = &settings.control
                && &old.link.from == road
                && yielding_road
                    .replace(&new.link.from)
                    .is_some_and(|r| r != &new.link.from)
            {
                return Err(conflict());
            }
            if !settings.links.is_empty() || !settings.curves.is_empty() {
                for (src, i, dst, j, end) in [
                    (
                        &old.link.from,
                        old.link.lane,
                        &new.link.from,
                        new.link.lane,
                        0,
                    ),
                    (
                        &old.link.to,
                        old.link.target,
                        &new.link.to,
                        new.link.target,
                        1,
                    ),
                ] {
                    endpoints.insert(
                        (src, i, end, old.link.visits[end]),
                        (dst, j, new.link.visits[end]),
                    );
                }
            }
            if settings.prohibited.contains(&old.id) {
                prohibited.insert(new.id.clone());
            }
        }
        let remap = |l: &MovementRule| -> Result<MovementRule, CoreError> {
            let &(from, lane, a) = endpoints
                .get(&(&l.from, l.lane, 0, l.visits[0]))
                .ok_or_else(conflict)?;
            let &(to, target, b) = endpoints
                .get(&(&l.to, l.target, 1, l.visits[1]))
                .ok_or_else(conflict)?;
            Ok(MovementRule {
                visits: [a, b],
                from: from.clone(),
                lane,
                to: to.clone(),
                target,
            })
        };
        for l in &settings.links {
            links.insert(remap(l)?);
        }
        let curves = settings
            .curves
            .iter()
            .map(|c| {
                Ok(MovementCurve {
                    link: remap(&c.link)?,
                    handles: c.handles,
                })
            })
            .collect::<Result<_, CoreError>>()?;
        let id = target.ok_or_else(conflict)?.clone();
        if prohibited.len() != settings.prohibited.len()
            || mapped
                .insert(
                    id,
                    JunctionSettings {
                        control: match &settings.control {
                            Some(JunctionControl::Yield { .. }) => Some(JunctionControl::Yield {
                                road: yielding_road.ok_or_else(conflict)?.clone(),
                            }),
                            Some(JunctionControl::Approaches { signs }) => {
                                Some(JunctionControl::Approaches {
                                    signs: signs
                                        .iter()
                                        .map(|s| {
                                            let &(road, visit, side) = inlets
                                                .get(&(&s.road, s.visit, s.side))
                                                .ok_or_else(conflict)?;
                                            Ok(ApproachSign {
                                                road: road.clone(),
                                                visit,
                                                side,
                                                sign: s.sign.clone(),
                                            })
                                        })
                                        .collect::<Result<_, CoreError>>()?,
                                })
                            }
                            other => other.clone(),
                        },
                        approaches: settings
                            .approaches
                            .iter()
                            .map(|arm| {
                                let &(road, visit, side) = inlets
                                    .get(&(&arm.road, arm.visit, arm.side))
                                    .ok_or_else(conflict)?;
                                Ok(ApproachLayout {
                                    road: road.clone(),
                                    visit,
                                    side,
                                    ..arm.clone()
                                })
                            })
                            .collect::<Result<_, CoreError>>()?,
                        curves,
                        geometry: settings.geometry,
                        prohibited,
                        links,
                    },
                )
                .is_some()
        {
            return Err(conflict());
        }
    }
    let keys = controls
        .keys()
        .chain(mapped.keys())
        .cloned()
        .collect::<BTreeSet<_>>();
    for id in keys {
        let old = controls.get(&id).cloned().unwrap_or_default();
        let next = mapped.remove(&id).unwrap_or_default();
        if old.control != next.control {
            LayoutEdit::JunctionControl {
                id: id.clone(),
                control: next.control,
            }
            .apply(layout, controls, undo, junction_ids)?;
        }
        if old.approaches != next.approaches {
            LayoutEdit::JunctionApproaches {
                id: id.clone(),
                approaches: next.approaches,
            }
            .apply(layout, controls, undo, junction_ids)?;
        }
        if old.curves != next.curves {
            LayoutEdit::JunctionCurves {
                id: id.clone(),
                curves: next.curves,
            }
            .apply(layout, controls, undo, junction_ids)?;
        }
        if old.geometry != next.geometry {
            LayoutEdit::JunctionGeometry {
                id: id.clone(),
                geometry: next.geometry,
            }
            .apply(layout, controls, undo, junction_ids)?;
        }
        if old.links != next.links {
            LayoutEdit::JunctionMovements {
                id: id.clone(),
                links: next.links,
            }
            .apply(layout, controls, undo, junction_ids)?;
        }
        if old.prohibited != next.prohibited {
            LayoutEdit::JunctionTurns {
                id,
                prohibited: next.prohibited,
            }
            .apply(layout, controls, undo, junction_ids)?;
        }
    }
    Ok(())
}
