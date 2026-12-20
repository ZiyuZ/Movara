//! Direct junctions have no connecting road. Require independent lane-level
//! evidence before replacing a contradictory incoming or linked road record.
use super::*;

pub(super) fn reconcile(
    roads: &mut [RoadSpec],
    junctions: &mut [JunctionSpec],
    warnings: &mut Vec<String>,
) -> Result<usize, CoreError> {
    let by_id: BTreeMap<_, _> = roads.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut skipped = 0;
    for j in junctions.iter_mut().filter(|j| j.direct) {
        for c in &mut j.connections {
            let (Some(&from), Some(&to)) = (
                by_id.get(c.incoming_road.as_str()),
                by_id.get(c.connecting_road.as_str()),
            ) else {
                continue;
            };
            let Some(src) = one(ends(from).into_iter().filter(|end| {
                end.link().is_some_and(|l| {
                    l.element_type == LinkElementType::Junction && l.element_id == j.id
                })
            })) else {
                continue;
            };
            let dst = EndPoint {
                road: to,
                at: c.contact_point,
            };
            let inert =
                |l: &LaneSpec| matches!(l.lane_type.as_str(), "border" | "shoulder" | "none");
            let mut kept = Vec::new();
            for mut link in std::mem::take(&mut c.lane_links) {
                let source = src.lane(link.from);
                let target = dst.lane(link.to);
                if let Some(lane) = source
                    && let Some(id) = src.adjacent(lane)
                    && id.checked_neg() == Some(link.to)
                    && let Some(candidate) = dst.lane(id)
                    && (target.is_none() || target.is_some_and(|l| !dst.allows_entry(l)))
                    && !src.allows_entry(lane)
                    && dst.allows_entry(candidate)
                    && ((LaneSpec::is_motor_lane_type(&candidate.lane_type)
                        && LaneSpec::is_motor_lane_type(&lane.lane_type))
                        || (inert(lane) && candidate.lane_type == lane.lane_type))
                    && dst.adjacent(candidate).is_none_or(|other| other == lane.id)
                    && matching_pose(src.pose(lane)?, dst.pose(candidate)?)
                {
                    warnings.push(format!(
                        "Direct junction {} road {} lane {} to road {}: corrected lane {} to {id} using the explicit lane link and matching endpoint",
                        j.id, from.id, link.from, to.id, link.to
                    ));
                    link.to = id;
                } else if link.from != 0
                    && link.to != 0
                    && link.overlap_zone.is_none()
                    && ((source.is_none() && target.is_some_and(inert))
                        || (target.is_none() && source.is_some_and(inert)))
                {
                    warnings.push(format!(
                        "Direct junction {}: retained dangling strip link {}:{} to {}:{} only in the source XML",
                        j.id, from.id, link.from, to.id, link.to
                    ));
                    skipped += 1;
                    continue;
                }
                kept.push(link);
            }
            c.lane_links = kept;
        }
    }
    let mut junction_movements = Vec::new();
    for (idx, road) in roads.iter().enumerate() {
        'contact: for dst in ends(road) {
            let Some(link) = dst
                .link()
                .filter(|l| l.element_type == LinkElementType::Junction)
            else {
                continue;
            };
            let claims = |j: &&JunctionSpec| {
                j.direct
                    && j.connections
                        .iter()
                        .any(|c| c.connecting_road == road.id && c.contact_point == dst.at)
            };
            if junctions.iter().any(|j| {
                j.id == link.element_id
                    && j.connections
                        .iter()
                        .any(|c| c.incoming_road == road.id || c.connecting_road == road.id)
            }) {
                continue;
            }
            let Some(j) = one(junctions.iter().filter(claims)) else {
                continue;
            };
            let mut incoming = std::collections::BTreeSet::new();
            for c in j
                .connections
                .iter()
                .filter(|c| c.connecting_road == road.id && c.contact_point == dst.at)
            {
                let Some(&from) = by_id.get(c.incoming_road.as_str()) else {
                    continue 'contact;
                };
                let Some(src) = one(ends(from).into_iter().filter(|end| {
                    end.link().is_some_and(|l| {
                        l.element_type == LinkElementType::Junction && l.element_id == j.id
                    })
                })) else {
                    continue 'contact;
                };
                for ll in &c.lane_links {
                    let (Some(a), Some(b)) = (src.lane(ll.from), dst.lane(ll.to)) else {
                        continue 'contact;
                    };
                    if !a.is_travel_lane() && !b.is_travel_lane() {
                        continue;
                    }
                    if !a.is_travel_lane()
                        || !b.is_travel_lane()
                        || src.allows_entry(a)
                        || !dst.allows_entry(b)
                        || !matching_pose(src.pose(a)?, dst.pose(b)?)
                    {
                        continue 'contact;
                    }
                    incoming.insert(&from.id);
                }
            }
            if incoming.len() >= 2 {
                junction_movements.push((idx, dst.at, j.id.clone()));
                warnings.push(format!(
                    "Road {} {:?}: corrected junction {} to {} using {} independently matching incoming roads",
                    road.id, dst.at, link.element_id, j.id, incoming.len()
                ));
            }
        }
    }
    for (i, at, target) in junction_movements {
        let r = &mut roads[i];
        let l = if at == Start {
            &mut r.predecessor
        } else {
            &mut r.successor
        };
        l.as_mut().unwrap().element_id = target;
    }
    Ok(skipped)
}
