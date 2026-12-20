//! A painted line and a geometric edge have separate owners. The same physical
//! edge is shared by the strips on its two sides, including opposing traffic.
use crate::LaneInterval;
use movara_core::{LaneKey, RoadNetwork};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum BoundaryRole {
    Center,
    /// Traffic groups are separated by other strips, e.g. a median.
    CarriagewayEdge {
        group: usize,
    },
    Divider {
        group: usize,
        from_center: usize,
    },
    StripEdge {
        kind: String,
        ordinal: usize,
    },
}

/// A semantic address inside the source cross-section. A divider disappears
/// at a lane drop. The edge of that carriageway keeps its address.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BoundaryKey {
    pub road_id: String,
    pub section_index: usize,
    pub side: i32,
    pub role: BoundaryRole,
}

#[derive(Debug, Serialize)]
pub struct BoundaryInterval {
    pub key: BoundaryKey,
    pub start: f64,
    pub end: f64,
    /// Source record to edit. Not the identity of the boundary.
    pub marking: LaneKey,
    /// Incident surfaces in increasing physical road s, independent of travel direction.
    pub left: Option<LaneKey>,
    pub right: Option<LaneKey>,
}

pub(crate) fn boundaries(intervals: &[LaneInterval], net: &RoadNetwork) -> Vec<BoundaryInterval> {
    let kinds: BTreeMap<_, _> = net
        .view
        .road_surfaces
        .iter()
        .map(|s| (&s.key, s.kind.as_str()))
        .collect();
    let mut groups = BTreeMap::new();
    for i in intervals {
        let k = &i.physical;
        groups
            .entry((&k.road_id, k.section_index))
            .or_insert_with(Vec::new)
            .push(i);
    }
    let mut result = Vec::new();
    for mut lanes in groups.into_values() {
        lanes.sort_by_key(|i| i.physical.lane_id.unsigned_abs());
        let first = lanes[0];
        let mut center = first.inner.clone();
        center.lane_id = 0;
        let edge = |role, side, marking, i: &LaneInterval| BoundaryInterval {
            key: BoundaryKey {
                road_id: i.source.road_id.clone(),
                section_index: i.source.section_index,
                side,
                role,
            },
            start: i.start,
            end: i.end,
            marking,
            left: None,
            right: None,
        };
        let axis = result.len();
        result.push(edge(BoundaryRole::Center, 0, center, first));
        for sign in [-1, 1] {
            let side: Vec<_> = lanes
                .iter()
                .copied()
                .filter(|i| i.physical.lane_id.signum() == sign)
                .collect();
            let mut inner = axis;
            let mut counts = BTreeMap::new();
            let (mut group, mut rank) = (0, 0);
            let traffic = |i: &&LaneInterval| {
                kinds[&i.physical] == "taper"
                    || movara_core::LaneSpec::is_motor_lane_type(kinds[&i.physical])
            };
            for (index, i) in side.iter().enumerate() {
                let role = if traffic(i) {
                    if rank == 0 {
                        group += 1
                    }
                    rank += 1;
                    if side.get(index + 1).is_some_and(traffic) {
                        BoundaryRole::Divider {
                            group,
                            from_center: rank,
                        }
                    } else {
                        BoundaryRole::CarriagewayEdge { group }
                    }
                } else {
                    rank = 0;
                    let kind = kinds[&i.physical];
                    let count = counts.entry(kind).or_insert(0);
                    *count += 1;
                    BoundaryRole::StripEdge {
                        kind: kind.to_owned(),
                        ordinal: *count,
                    }
                };
                let mut outer = edge(role, i.source.lane_id.signum(), i.outer.clone(), i);
                if sign > 0 {
                    result[inner].left = Some(i.physical.clone());
                    outer.right = Some(i.physical.clone());
                } else {
                    result[inner].right = Some(i.physical.clone());
                    outer.left = Some(i.physical.clone());
                }
                inner = result.len();
                result.push(outer);
            }
        }
    }
    result
}
