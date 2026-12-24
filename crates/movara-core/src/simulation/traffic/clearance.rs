//! Space beyond a junction belongs to the chosen movement. A shared
//! connector may also serve other, completely independent exit queues.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Exit {
    Clear,
    Blocked(u64),
    Closed,
}

impl Exit {
    pub(super) fn blocker(self) -> Option<u64> {
        if let Self::Blocked(id) = self {
            Some(id)
        } else {
            None
        }
    }
}

impl World {
    pub(super) fn junction_exit(
        &self,
        car: &Vehicle,
        entrance: usize,
        occupants: &LaneOccupants,
    ) -> Exit {
        self.junction_exit_from(car, car.lane_index, entrance, occupants)
    }

    pub(super) fn junction_exit_from(
        &self,
        car: &Vehicle,
        approach_lane: usize,
        entrance: usize,
        occupants: &LaneOccupants,
    ) -> Exit {
        let net = &self.map.network;
        let lanes = &net.driving_lanes;
        if !lanes[entrance].is_junction_lane {
            return Exit::Clear;
        }
        // A cycle crossing can hold two abreast. If the last platoon hasn't
        // cleared the far crossing, a new green must not fill the intervening
        // space and seal off all four exits. Already committed riders clear first.
        if car.is_cyclist()
            && lanes[approach_lane].signal_junction_id.is_some()
            && car.s_along_lane
                <= self.signal_line(&lanes[approach_lane], car.dimensions(self.config).0)
        {
            for zone in self.map.conflict_graph.lane_conflicts(entrance) {
                if zone.kind == ConflictKind::Crossing
                    && lanes[zone.other_lane].is_junction_lane
                    && let Some(&(id, _, _)) =
                        occupants[zone.other_lane].iter().find(|&&(id, s, _)| {
                            s <= zone.other_s_exit + crate::entity::CYCLIST_LENGTH * 0.5
                                && self.vehicle_by_id(id).is_some_and(Vehicle::is_cyclist)
                        })
                {
                    return Exit::Blocked(id);
                }
            }
        }
        // Stations are measured at body centres. To clear the connector
        // the whole arriving car and its standstill gap must fit before
        // the rear bumper of the queue, even across short section seams.
        let gap = self.traffic.traffic_model_params.min_gap_m;
        let needed = car.dimensions(self.config).0 + gap;
        let blocked = |index: usize, offset: f64, required: f64| {
            occupants[index]
                .iter()
                .filter(|&&(id, _, v)| id != car.id && v < 1.5)
                .map(|&(id, s, _)| {
                    let length = self
                        .vehicle_by_id(id)
                        .map_or(self.config.vehicle_length, |v| v.dimensions(self.config).0);
                    (id, offset + s - 0.5 * length)
                })
                .filter(|&(_, rear)| rear < required)
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                .map(|(id, _)| Exit::Blocked(id))
        };
        if let Some(path) = car.motor_trip().map(|t| t.remaining())
            && let Some(i) = path
                .windows(2)
                .position(|pair| pair == [approach_lane, entrance])
        {
            let mut downstream = path[i + 1..]
                .iter()
                .copied()
                .skip_while(|&i| lanes[i].is_junction_lane)
                .peekable();
            let Some(&exit) = downstream.peek() else {
                return Exit::Clear;
            };
            let required = needed + self.committed_space(exit, occupants);
            let mut offset = 0.;
            let mut previous = None;
            for index in downstream {
                if lanes[index].is_junction_lane
                    || previous.is_some_and(|i: usize| !lanes[i].successors.contains(&index))
                {
                    break;
                }
                if let Some(reason) = blocked(index, offset, required) {
                    return reason;
                }
                offset += lanes[index].length;
                if offset >= required + 0.5 * self.config.vehicle_length {
                    break;
                }
                previous = Some(index);
            }
            return Exit::Clear;
        }

        // Without a full itinerary, consider only continuations allowed
        // from this approach. A closed cycle has no usable exit.
        let approach = net.next_approach(car.approach, approach_lane, entrance);
        let mut pending = vec![(entrance, approach)];
        let mut seen = BTreeSet::new();
        let mut reason = Exit::Closed;
        while let Some((i, from)) = pending.pop() {
            if !seen.insert((i, from)) {
                continue;
            }
            let lane = &lanes[i];
            if lane.is_junction_lane {
                if lane.successors.is_empty() {
                    return Exit::Clear;
                }
                pending.extend(
                    net.usable_successors(lane, car.is_cyclist(), from)
                        .map(|to| (to, net.next_approach(from, i, to))),
                );
            } else if let Some(stop) = blocked(i, 0., needed + self.committed_space(i, occupants)) {
                reason = stop;
            } else {
                return Exit::Clear;
            }
        }
        reason
    }

    // A gap ahead of the queue can already belong to drivers crossing
    // the junction. Count each arriving vehicle once on the final
    // connector. Shared connectors need positive evidence of the exit.
    fn committed_space(&self, exit: usize, occupants: &LaneOccupants) -> f64 {
        let lanes = &self.map.network.driving_lanes;
        let mut reserved = 0.;
        for &i in &lanes[exit].predecessors {
            if !lanes[i].is_junction_lane {
                continue;
            }
            for &(id, _, _) in &occupants[i] {
                let Some(other) = self.vehicle_by_id(id) else {
                    continue;
                };
                if other.lane_index != i {
                    continue;
                }
                if lanes[i].successors.as_slice() == [exit] || other.planned_successor == Some(exit)
                {
                    reserved += other.dimensions(self.config).0
                        + self.traffic.traffic_model_params.min_gap_m;
                }
            }
        }
        reserved
    }
}
