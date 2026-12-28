//! A search state at a section entrance retains the incoming arm. The initial
//! position has its own label: a loop may return to this lane further upstream.
use super::{Delays, LanePermissions, MotorRoute, RoadNetwork, change_segment};
use crate::{CoreError, road_layout::parameter_error};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

type State = (usize, Option<usize>);

#[derive(Clone, Copy)]
struct Visit {
    lane: usize,
    station: f64,
    seconds: f64,
    distance: f64,
    // Equal-time routes keep the lane longer if there is room to prepare.
    // Negative ranks denote a short opening, infinity a longitudinal step.
    change_rank: f64,
    parent: Option<usize>,
}

impl Visit {
    fn improves(self, previous: &Self, visits: &[Self]) -> bool {
        if self.seconds != previous.seconds {
            return self.seconds < previous.seconds;
        }
        // Compare the first differing manoeuvre, even when both candidates
        // start with the same change. Resolve exact ties independently of the
        // order in which A* or the multi-exit search visits branches.
        let ranks = |v: Self| {
            let mut moves = vec![f64::INFINITY];
            for step in std::iter::successors(Some(v), |step| step.parent.map(|id| visits[id])) {
                if step.change_rank.is_finite() {
                    moves.push(step.change_rank);
                }
            }
            moves.into_iter().rev()
        };
        match ranks(self).partial_cmp(ranks(*previous)) {
            Some(std::cmp::Ordering::Equal) => {
                self.finish(visits).lanes < previous.finish(visits).lanes
            }
            order => order == Some(std::cmp::Ordering::Greater),
        }
    }

    fn finish(self, visits: &[Self]) -> MotorRoute {
        let mut lanes = vec![self.lane];
        let mut cursor = self.parent;
        while let Some(index) = cursor {
            lanes.push(visits[index].lane);
            cursor = visits[index].parent;
        }
        lanes.reverse();
        MotorRoute {
            exit: self.lane,
            lanes,
            distance: self.distance,
            seconds: self.seconds,
        }
    }
}

impl RoadNetwork {
    pub(super) fn check_position(&self, (index, s): (usize, f64)) -> Result<(), CoreError> {
        if self
            .driving_lanes
            .get(index)
            .is_none_or(|lane| lane.bicycle_only || !(0.0..=lane.length).contains(&s))
        {
            return Err(parameter_error("trip", "Invalid vehicle position"));
        }
        Ok(())
    }

    /// Find the quickest permitted path between directed positions. Seams
    /// may have multiple representations of the same physical endpoint.
    pub fn motor_route_between(
        &self,
        origins: &[(usize, f64)],
        goals: &[(usize, f64)],
    ) -> Result<Option<MotorRoute>, CoreError> {
        for &position in origins.iter().chain(goals) {
            self.check_position(position)?;
        }
        let permissions = LanePermissions::build(self)?;
        let mut best: Option<MotorRoute> = None;
        for &(lane, station) in origins {
            for &(goal, end) in goals {
                if let Some(route) = self
                    .search_routes(
                        (lane, None),
                        station,
                        &[(goal, end)],
                        &Delays::default(),
                        &permissions,
                        |_| true,
                    )
                    .pop()
                    && best.as_ref().is_none_or(|r| route.seconds < r.seconds)
                {
                    best = Some(route);
                }
            }
        }
        Ok(best)
    }

    // Only longitudinal successors go on the queue. Parallel moves in one
    // section are monotone and consume distance. A partial traversal can
    // never replace a cheaper label at this section's entrance.
    pub(super) fn search_routes(
        &self,
        origin: State,
        station: f64,
        goals: &[(usize, f64)],
        costs: &Delays,
        permissions: &LanePermissions,
        allow_first_change: impl Fn(usize) -> bool,
    ) -> Vec<MotorRoute> {
        // An empty set enumerates every exit. For a group of interchangeable
        // destinations the smallest bound is admissible. Missing any table
        // falls back to Dijkstra, just as for a single uncached destination.
        let tables = goals
            .iter()
            .map(|&(id, _)| permissions.guidance.to(id))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        let estimate = |next: usize| {
            tables
                .iter()
                .map(|h| h[next])
                .reduce(f64::min)
                .unwrap_or(0.)
        };
        let mut visits = vec![Visit {
            lane: origin.0,
            station,
            seconds: 0.,
            distance: 0.,
            change_rank: f64::INFINITY,
            parent: None,
        }];
        let mut queue = BinaryHeap::from([Reverse((0, origin, 0usize))]);
        let mut best = BTreeMap::new();
        if station == 0. {
            best.insert(origin, 0usize);
        }
        let mut routes = BTreeMap::<usize, Visit>::new();
        let mut bound = f64::INFINITY;
        let mut stack = Vec::new();
        while let Some(Reverse((bits, state @ (_, approach), entry))) = queue.pop() {
            if f64::from_bits(bits) > bound + 1e-9 {
                break;
            }
            if entry != 0 && best.get(&state) != Some(&entry) {
                continue;
            }
            stack.push((entry, None));
            while let Some((index, direction)) = stack.pop() {
                let at = visits[index];
                let lane = &self.driving_lanes[at.lane];
                let end = if goals.is_empty() {
                    permissions.is_exit(lane.index).then_some(lane.length)
                } else {
                    goals
                        .iter()
                        .find_map(|&(id, s)| (id == lane.index).then_some(s))
                };
                if let Some(end) = end
                    && at.station <= end
                    && lane.permits_motor_interval(at.station, end)
                {
                    let seconds = costs.arrival(lane, at.station, end, at.seconds);
                    let reached = Visit {
                        seconds,
                        distance: at.distance + (end - at.station),
                        ..at
                    };
                    if routes
                        .get(&at.lane)
                        .is_none_or(|r| reached.improves(r, &visits))
                    {
                        routes.insert(at.lane, reached);
                        if !goals.is_empty() {
                            bound = seconds.min(bound);
                        }
                    }
                }
                if at.seconds > bound {
                    continue;
                }
                if lane.can_traverse_from(at.station) {
                    let seconds = costs.arrival(lane, at.station, lane.length, at.seconds);
                    if seconds <= bound {
                        for next in self.motor_successors_from(lane, approach) {
                            let key = (next, self.next_approach(approach, at.lane, next));
                            let priority = seconds + estimate(next);
                            if !priority.is_finite() || priority > bound + 1e-9 {
                                continue;
                            }
                            let visit = Visit {
                                lane: next,
                                station: 0.,
                                seconds,
                                distance: at.distance + (lane.length - at.station),
                                change_rank: f64::INFINITY,
                                parent: Some(index),
                            };
                            if best
                                .get(&key)
                                .is_some_and(|&old| !visit.improves(&visits[old], &visits))
                            {
                                continue;
                            }
                            best.insert(key, visits.len());
                            queue.push(Reverse((priority.to_bits(), key, visits.len())));
                            visits.push(visit);
                        }
                    }
                }
                for (side, next) in [lane.left_adjacent_lane, lane.right_adjacent_lane]
                    .into_iter()
                    .enumerate()
                {
                    let Some(next) = next else {
                        continue;
                    };
                    if direction.is_some_and(|d| d != side)
                        || (index == 0 && !allow_first_change(next))
                    {
                        continue;
                    }
                    let Some(change) = change_segment(self, permissions, at.lane, next, at.station)
                    else {
                        continue;
                    };
                    let seconds = costs.change_arrival(
                        lane,
                        &self.driving_lanes[next],
                        at.station,
                        change,
                        at.seconds,
                    );
                    if seconds > bound {
                        continue;
                    }
                    let spare = change.preparation_slack(lane);
                    let change_rank = if spare < 0. {
                        spare
                    } else {
                        at.distance + (change.start - at.station)
                    };
                    stack.push((visits.len(), Some(side)));
                    visits.push(Visit {
                        lane: next,
                        station: change.arrival,
                        change_rank,
                        seconds,
                        distance: at.distance + (change.end - at.station),
                        parent: Some(index),
                    });
                }
            }
        }
        routes
            .into_values()
            .filter(|v| v.seconds <= bound)
            .map(|v| v.finish(&visits))
            .collect()
    }
}
