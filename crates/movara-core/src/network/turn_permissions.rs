//! Permissions on an entrance and an exit that share interior lanes with
//! other movements. Propagate the forbidden choice back to the last fork.
use super::{LaneKey, RoadNetwork};
use crate::{CoreError, RoadLayout, road_layout::map_error};
use std::collections::{BTreeMap, BTreeSet};

impl RoadNetwork {
    pub(crate) fn compile_turn_permissions(
        &mut self,
        map: &RoadLayout,
        indices: &BTreeMap<LaneKey, usize>,
    ) -> Result<(), CoreError> {
        let lanes = &self.driving_lanes;
        for j in map
            .junctions
            .iter()
            .filter(|j| !j.direct && !j.blocked_entries.is_empty())
        {
            let mut rules = BTreeMap::<usize, BTreeSet<usize>>::new();
            for [a, b] in &j.blocked_entries {
                // Both endpoints were checked when collecting the direct edges.
                let (a, b) = (indices[a], indices[b]);
                if !lanes[a].is_junction_lane && !lanes[b].is_junction_lane {
                    rules.entry(a).or_default().insert(b);
                }
            }
            let links = j
                .connections
                .iter()
                .map(|c| &c.connecting_road)
                .collect::<BTreeSet<_>>();
            for (start, blocked) in rules {
                let mut pending = vec![start];
                let mut inside = BTreeSet::new();
                let mut exits = BTreeSet::new();
                while let Some(i) = pending.pop() {
                    if !inside.insert(i) {
                        continue;
                    }
                    for &n in &lanes[i].successors {
                        if links.contains(&lanes[n].key.road_id) {
                            pending.push(n);
                        } else if i != start && !lanes[n].is_junction_lane {
                            exits.insert(n);
                        }
                    }
                }
                if !blocked.is_subset(&exits) {
                    return Err(map_error(format!(
                        "Unknown approach-to-exit movement at junction {}",
                        j.id
                    )));
                }
                let mut pending = exits.difference(&blocked).copied().collect::<Vec<_>>();
                let mut reachable = BTreeSet::new();
                while let Some(i) = pending.pop() {
                    if reachable.insert(i) && i != start {
                        pending.extend(lanes[i].predecessors.iter().filter(|p| inside.contains(p)));
                    }
                }
                if !reachable.contains(&start) {
                    return Err(map_error("Keep at least one exit open per approach"));
                }
                for &i in inside.intersection(&reachable) {
                    for &n in &lanes[i].successors {
                        if (inside.contains(&n) || exits.contains(&n)) && !reachable.contains(&n) {
                            self.restricted_turns.insert([start, i, n]);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Carry the original incoming lane through the junction without copying lanes.
    pub fn next_approach(&self, current: Option<usize>, from: usize, to: usize) -> Option<usize> {
        if self.restricted_turns.is_empty() || !self.driving_lanes[to].is_junction_lane {
            None
        } else if self.driving_lanes[from].is_junction_lane {
            current
        } else {
            Some(from)
        }
    }

    /// The physical successors filtered by the entry used to reach a shared fork.
    pub fn motor_successors_from<'a>(
        &'a self,
        lane: &'a super::DirectedLane,
        approach: Option<usize>,
    ) -> impl Iterator<Item = usize> + 'a {
        self.usable_successors(lane, false, approach)
    }
}
