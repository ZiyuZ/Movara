//! Some exporters reverse an exterior reference line without migrating its
//! junction contacts. Never move an arm based on a single lane or ID signs.
use super::*;

#[derive(Clone, Copy)]
struct Connector {
    road: usize,
    at: ContactPoint,
}

struct Repair {
    connector: Connector,
    lanes: Vec<(i32, i32)>,
}

// Require every connector to coincide with one unique lane at the free end,
// and none at the declared end. The two directions must corroborate each other.
fn check(
    roads: &[RoadSpec],
    arm: &RoadSpec,
    j: &JunctionSpec,
    connections: &[Connector],
    free: ContactPoint,
) -> Result<Option<Vec<Repair>>, CoreError> {
    let mut fixes = Vec::new();
    let mut roles = [false; 2];
    for &connector in connections {
        let road = &roads[connector.road];
        let src = EndPoint {
            road,
            at: connector.at,
        };
        if src.link().unwrap().contact_point.is_none_or(|p| p == free)
            || road.junction_id.as_ref() != Some(&j.id)
        {
            return Ok(None);
        }
        let mut mappings = Vec::new();
        for lane in src.lanes() {
            let Some(old) = src.adjacent(lane) else {
                return Ok(None);
            };
            if !lane.is_travel_lane() || lane.bidirectional() {
                return Ok(None);
            }
            let entering = src.allows_entry(lane);
            let pose = src.pose(lane)?;
            let mut fits = Vec::new();
            for dst in ends(arm) {
                for candidate in dst.lanes().filter(|c| {
                    c.lane_type == lane.lane_type
                        && !c.bidirectional()
                        && dst.allows_entry(c) != entering
                }) {
                    if matching_pose(pose, dst.pose(candidate)?) {
                        fits.push((dst.at, candidate.id));
                    }
                }
            }
            let [(at, id)] = fits.as_slice() else {
                return Ok(None);
            };
            if *at != free || id.unsigned_abs() != old.unsigned_abs() {
                return Ok(None);
            }
            if entering
                && !j.connections.iter().any(|c| {
                    c.incoming_road == arm.id
                        && c.connecting_road == road.id
                        && c.contact_point == src.at
                        && c.lane_links
                            .iter()
                            .any(|l| l.to == lane.id && l.from == old)
                })
            {
                return Ok(None);
            }
            roles[usize::from(entering)] = true;
            mappings.push((lane.id, *id));
        }
        if mappings.is_empty() {
            return Ok(None);
        }
        fixes.push(Repair {
            connector,
            lanes: mappings,
        });
    }
    Ok((roles == [true, true]).then_some(fixes))
}

pub(super) fn reconcile(
    roads: &mut [RoadSpec],
    junctions: &mut [JunctionSpec],
    warnings: &mut Vec<String>,
) -> Result<(), CoreError> {
    let mut contacts = BTreeMap::<String, Vec<Connector>>::new();
    for (i, r) in roads.iter().enumerate() {
        if r.junction_id.is_none() {
            continue;
        }
        for src in ends(r) {
            if let Some(l) = src
                .link()
                .filter(|l| l.element_type == LinkElementType::Road)
            {
                contacts
                    .entry(l.element_id.clone())
                    .or_default()
                    .push(Connector {
                        road: i,
                        at: src.at,
                    });
            }
        }
    }
    for i in 0..roads.len() {
        let arm = &roads[i];
        if arm.junction_id.is_some() {
            continue;
        }
        let Some(group) = contacts.get(&arm.id).filter(|g| g.len() >= 2) else {
            continue;
        };
        let (link, free) = match (&arm.predecessor, &arm.successor) {
            (Some(l), None) => (l, End),
            (None, Some(l)) => (l, Start),
            _ => continue,
        };
        if link.element_type != LinkElementType::Junction {
            continue;
        }
        let Some(j) = junctions
            .iter_mut()
            .find(|j| j.id == link.element_id && !j.direct)
        else {
            continue;
        };
        // Ordinary valid roads need no geometric reconciliation.
        let declared = EndPoint {
            road: arm,
            at: if free == Start { End } else { Start },
        };
        if !group.iter().any(|c| {
            let src = EndPoint {
                road: &roads[c.road],
                at: c.at,
            };
            src.lanes().any(|lane| {
                lane.is_travel_lane()
                    && !src.allows_entry(lane)
                    && src
                        .adjacent(lane)
                        .and_then(|id| declared.lane(id))
                        .is_some_and(|l| l.is_travel_lane() && !declared.allows_entry(l))
            })
        }) {
            continue;
        }
        let Some(fixes) = check(roads, arm, j, group, free)? else {
            continue;
        };
        warnings.push(format!(
            "Road {}: moved junction {} to {:?} and remapped lane links using unique matching positions and tangents at all {} incoming and outgoing connectors",
            arm.id, j.id, free, fixes.len()
        ));
        let id = arm.id.clone();
        let r = &mut roads[i];
        std::mem::swap(&mut r.predecessor, &mut r.successor);
        for fix in fixes {
            let r = &mut roads[fix.connector.road];
            let start = fix.connector.at == Start;
            let (link, section) = if start {
                (&mut r.predecessor, r.lane_sections.first_mut())
            } else {
                (&mut r.successor, r.lane_sections.last_mut())
            };
            link.as_mut().unwrap().contact_point = Some(free);
            let section = section.unwrap();
            for (lane, to) in fix.lanes {
                let spec = section
                    .left
                    .iter_mut()
                    .chain(&mut section.right)
                    .find(|l| l.id == lane)
                    .unwrap();
                let ids = if start {
                    &mut spec.predecessors
                } else {
                    &mut spec.successors
                };
                ids.permanent[0] = to;
                for c in j.connections.iter_mut().filter(|c| {
                    c.incoming_road == id
                        && c.connecting_road == r.id
                        && c.contact_point == fix.connector.at
                }) {
                    for l in c.lane_links.iter_mut().filter(|l| l.to == lane) {
                        l.from = to;
                    }
                }
            }
        }
    }
    Ok(())
}
