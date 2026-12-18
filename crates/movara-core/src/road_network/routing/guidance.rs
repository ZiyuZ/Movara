//! Repeated trips share a lower bound to their exit. An entrance and a
//! mid-lane arrival have different bounds: after a lane change, some or
//! all of the target lane may already have been covered.
use super::{CHANGE_COST_S, LanePermissions, RoadNetwork};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    sync::OnceLock,
};

#[derive(Debug, Default)]
pub(in crate::road_network) struct Guidance {
    reverse: Vec<Vec<(usize, f64)>>,
    exits: BTreeMap<usize, OnceLock<Vec<f64>>>,
}

impl Guidance {
    pub(in crate::road_network) fn new(
        net: &RoadNetwork,
        permissions: &LanePermissions,
        destinations: impl Iterator<Item = usize>,
    ) -> Self {
        // Bound the dense tables even on imported networks with many exits.
        // Other destinations still use the same search with a zero heuristic.
        let n = net.driving_lanes.len();
        let capacity = (16 * 1024 * 1024) / (n.max(1) * size_of::<f64>());
        let mut exits = BTreeMap::new();
        for id in destinations {
            if exits.len() == capacity {
                break;
            }
            exits.entry(id).or_default();
        }
        if exits.is_empty() {
            return Self::default();
        }

        // Nodes [0,n) denote lane entrances, [n,2n) arbitrary positions.
        // Ignore queues, access and turn restrictions only in this relaxation.
        let mut reverse = vec![vec![]; 2 * n];
        for lane in &net.driving_lanes {
            let i = lane.index;
            let fastest = lane
                .speed_changes
                .iter()
                .fold(lane.speed_limit, |v, &(_, s)| v.max(s));
            let travel = if fastest > 0. {
                lane.length / fastest
            } else {
                0.
            };
            for &to in &lane.successors {
                reverse[to].push((i, travel));
                reverse[to].push((i + n, 0.));
            }
            for to in [lane.left_adjacent_lane, lane.right_adjacent_lane]
                .into_iter()
                .flatten()
            {
                if permissions.openings(i, to).next().is_some() {
                    reverse[to + n].push((i, CHANGE_COST_S));
                    reverse[to + n].push((i + n, CHANGE_COST_S));
                }
            }
        }
        Self { reverse, exits }
    }

    pub(super) fn to(&self, goal: usize) -> Option<&[f64]> {
        let table = self.exits.get(&goal)?;
        Some(table.get_or_init(|| {
            let n = self.reverse.len() / 2;
            let mut dist = vec![f64::INFINITY; 2 * n];
            let mut queue = BinaryHeap::new();
            // The destination may lie anywhere on its lane.
            for id in [goal, goal + n] {
                dist[id] = 0.;
                queue.push(Reverse((0_u64, id)));
            }
            while let Some(Reverse((bits, id))) = queue.pop() {
                let time = f64::from_bits(bits);
                if time > dist[id] {
                    continue;
                }
                for &(prev, dt) in &self.reverse[id] {
                    let candidate = time + dt;
                    if candidate < dist[prev] {
                        dist[prev] = candidate;
                        queue.push(Reverse((candidate.to_bits(), prev)));
                    }
                }
            }
            dist.truncate(n);
            dist.shrink_to_fit();
            dist
        }))
    }
}
