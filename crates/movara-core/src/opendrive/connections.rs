//! Resolve contradictory records only where an independent declaration or exact
//! physical continuity identifies one answer. Keep every repair in the report.
mod direct;
mod inverted;

use super::*;
use ContactPoint::{End, Start};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
struct EndPoint<'a> {
    road: &'a RoadSpec,
    at: ContactPoint,
}

impl<'a> EndPoint<'a> {
    fn link(self) -> Option<&'a RoadLinkTarget> {
        match self.at {
            Start => self.road.predecessor.as_ref(),
            End => self.road.successor.as_ref(),
        }
    }
    fn index(self) -> usize {
        if self.at == Start {
            0
        } else {
            self.road.lane_sections.len() - 1
        }
    }
    fn lanes(self) -> impl Iterator<Item = &'a LaneSpec> {
        let section = &self.road.lane_sections[self.index()];
        section.left.iter().chain(&section.right)
    }
    fn lane(self, id: i32) -> Option<&'a LaneSpec> {
        self.lanes().find(|l| l.id == id)
    }
    fn adjacent(self, lane: &LaneSpec) -> Option<i32> {
        match self.at {
            Start => lane.predecessors.unique(),
            End => lane.successors.unique(),
        }
    }
    fn allows_entry(self, lane: &LaneSpec) -> bool {
        lane.bidirectional() || lane.forward(self.road) == (self.at == Start)
    }
    fn pose(self, lane: &LaneSpec) -> Result<CurveSample3D, CoreError> {
        let s = if self.at == Start {
            0.
        } else {
            self.road.length
        };
        self.road.eval_lane_center(self.index(), lane.id, s)
    }
}

fn ends(road: &RoadSpec) -> [EndPoint<'_>; 2] {
    [Start, End].map(|at| EndPoint { road, at })
}

fn matching_pose(a: CurveSample3D, b: CurveSample3D) -> bool {
    let (p, q) = (a.position, b.position);
    (p.x - q.x).hypot(p.y - q.y).hypot(p.z - q.z) < 0.01
        && (a.heading - b.heading).cos() > 0.999_999
        && a.width > 0.01
        && b.width > 0.01
}

fn one<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

pub(super) fn reconcile(
    roads: &mut [RoadSpec],
    junctions: &mut [JunctionSpec],
    warnings: &mut Vec<String>,
) -> Result<usize, CoreError> {
    let by_id: BTreeMap<_, _> = roads.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut contacts = Vec::new();
    for (idx, road) in roads.iter().enumerate() {
        let junction = road.junction_id.as_ref().and_then(|id| {
            junctions
                .iter()
                .find(|j| &j.id == id && j.connections.iter().any(|c| c.connecting_road == road.id))
        });
        for src in ends(road) {
            let Some(link) = src
                .link()
                .filter(|l| l.element_type == LinkElementType::Road)
            else {
                continue;
            };
            let Some(&other) = by_id.get(link.element_id.as_str()) else {
                continue;
            };
            if link.contact_point.is_none() {
                let Some(dst) = one(ends(other).into_iter().filter(|end| {
                    end.link().is_some_and(|back| match back.element_type {
                        LinkElementType::Road => {
                            back.element_id == road.id
                                && back.contact_point.is_none_or(|p| p == src.at)
                        }
                        LinkElementType::Junction => {
                            junction.is_some_and(|j| j.id == back.element_id)
                        }
                    })
                })) else {
                    return Err(map_error(format!(
                        "road link from {} to {} lacks an unambiguous reciprocal contactPoint",
                        road.id, other.id
                    )));
                };
                contacts.push((idx, src.at, dst.at));
                warnings.push(format!(
                    "Road {} to {}: inferred contactPoint {:?} from the unique reciprocal link",
                    road.id, other.id, dst.at
                ));
            }
        }
    }
    for (i, at, target) in contacts {
        let r = &mut roads[i];
        let l = if at == Start {
            &mut r.predecessor
        } else {
            &mut r.successor
        };
        l.as_mut().unwrap().contact_point = Some(target);
    }
    inverted::reconcile(roads, junctions, warnings)?;
    direct::reconcile(roads, junctions, warnings)
}
