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

    /// Route search can merge paths when no exit depends on the entry.
    pub fn next_approach(&self, current: Option<usize>, from: usize, to: usize) -> Option<usize> {
        if self.restricted_turns.is_empty() {
            return None;
        }
        self.junction_entry(current, from, to)
    }

    /// A moving vehicle keeps its entry for signalling even on unrestricted maps.
    pub(crate) fn junction_entry(
        &self,
        current: Option<usize>,
        from: usize,
        to: usize,
    ) -> Option<usize> {
        if !self.driving_lanes[to].is_junction_lane {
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

// Keep the physical graph for collision checks and editing. Legal movements
// depend on the entrance: shared connectors must not lose another entry's turns.
impl RoadNetwork {
    pub(super) fn compile_posted_access(&mut self) {
        use super::TrafficSign;
        let mut straight = BTreeSet::new();
        let mut changed = false;
        for signal in &self.view.signals {
            for (i, _) in signal.placements() {
                let lane = &self.driving_lanes[i];
                match signal.sign {
                    Some(TrafficSign::NoEntry) => {
                        self.driving_lanes[i].closed_motor = true;
                        self.driving_lanes[i].closed_cycle = true;
                        changed = true;
                    }
                    Some(TrafficSign::CyclePath) => {
                        // With no separate bike lane the sign reserves the outside strip.
                        if !lane.bicycle_only
                            && lane.right_adjacent_lane.is_none()
                            && !signal.placements().any(|(j, _)| {
                                self.driving_lanes[j].bicycle_only
                                    && self.driving_lanes[j].key.road_id == lane.key.road_id
                            })
                        {
                            self.driving_lanes[i].closed_motor = true;
                            changed = true;
                        }
                    }
                    Some(TrafficSign::StraightOnly) => {
                        let mut start = i;
                        let mut visited = BTreeSet::new();
                        while let [n] = self.driving_lanes[start].successors.as_slice() {
                            if self.driving_lanes[*n].is_junction_lane
                                || !visited.insert(start)
                                || self.driving_lanes[start].signal_junction_id.is_some()
                                || self.driving_lanes[*n].predecessors.len() != 1
                            {
                                break;
                            }
                            start = *n;
                        }
                        straight.insert(start);
                    }
                    _ => (),
                }
            }
        }
        for start in straight {
            let lanes = &self.driving_lanes;
            let source = &lanes[start];
            if source.successors.is_empty() {
                continue;
            }
            let angle = |l: &super::DirectedLane, i: usize| {
                let a = l.polyline[i];
                let b = l.polyline[i + 1];
                (b.y - a.y).atan2(b.x - a.x)
            };
            let yaw = angle(source, source.polyline.len() - 2);
            let mut stack = vec![start];
            let mut inside = BTreeSet::new();
            let mut reachable = BTreeSet::new();
            while let Some(i) = stack.pop() {
                if !inside.insert(i) {
                    continue;
                }
                for &n in &lanes[i].successors {
                    if self.restricted_turns.contains(&[start, i, n]) {
                        continue;
                    }
                    if lanes[n].is_junction_lane {
                        stack.push(n)
                    } else if (angle(&lanes[n], 0) - yaw).cos()
                        >= super::geometry::TURN_MIN_ANGLE_RAD.cos()
                        && !lanes[n].closed_motor
                    {
                        reachable.insert(n);
                    }
                }
            }
            let mut stack: Vec<_> = reachable.iter().copied().collect();
            while let Some(n) = stack.pop() {
                for &p in &lanes[n].predecessors {
                    if inside.contains(&p)
                        && !self.restricted_turns.contains(&[start, p, n])
                        && reachable.insert(p)
                    {
                        stack.push(p)
                    }
                }
            }
            for i in inside {
                for &n in &lanes[i].successors {
                    if !reachable.contains(&n) {
                        self.restricted_turns.insert([start, i, n]);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return;
        }
        // Never seed or route into a turn that terminates at a posted closure.
        let mut stack: Vec<_> = (0..self.driving_lanes.len()).collect();
        while let Some(i) = stack.pop() {
            let lanes = &self.driving_lanes;
            let lane = &lanes[i];
            if lane.successors.is_empty() || lane.merge_into.is_some() {
                continue;
            }
            let blocked = |n: usize| self.restricted_turns.contains(&[i, i, n]);
            let motor = !lane.closed_motor
                && !lane.bicycle_only
                && lane
                    .successors
                    .iter()
                    .all(|&n| blocked(n) || lanes[n].closed_motor || lanes[n].bicycle_only);
            let cycle = !lane.closed_cycle
                && lane
                    .successors
                    .iter()
                    .all(|&n| blocked(n) || lanes[n].closed_cycle);
            if motor || cycle {
                stack.extend(lane.predecessors.iter().copied());
                self.driving_lanes[i].closed_motor |= motor;
                self.driving_lanes[i].closed_cycle |= cycle;
            }
        }
    }
}
