//! Coordinate autonomous junction movements before the stop line.
//! Grants constrain requests to the longitudinal controller, never physical motion.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Hold {
    pub station: f64,
    pub reason: StopReason,
    pub blocker: Option<u64>,
}

impl World {
    /// Sections beyond the current one on the same unambiguous approach.
    /// Offset converts a downstream station to the current lane's coordinates.
    pub(in crate::simulation) fn approach_sections<'a>(
        &'a self,
        car: &Vehicle,
    ) -> impl Iterator<Item = (&'a DirectedLane, f64)> {
        let lanes = &self.map.network.driving_lanes;
        let horizon = (car.speed * 2. + car.speed.powi(2) / 4. + 8.).max(32.);
        let mut lane = &lanes[car.lane_index];
        let mut offset = 0.;
        let path = car.motor_trip().map(|trip| trip.remaining());
        (1..lanes.len()).map_while(move |hop| {
            offset += lane.length;
            let [next] = lane.successors.as_slice() else {
                return None;
            };
            if lane.is_junction_lane
                || lanes[*next].is_junction_lane
                || offset - car.s_along_lane >= horizon
                || path.is_some_and(|p| p.get(hop) != Some(next))
            {
                return None;
            }
            lane = &lanes[*next];
            Some((lane, offset))
        })
    }

    pub(super) fn junction_admission(
        &self,
        cars: &mut [Vehicle],
        occupied: &LaneOccupants,
        signals: &JunctionSignalController,
    ) -> BTreeMap<u64, Hold> {
        let lanes = &self.map.network.driving_lanes;
        let mut pending = Vec::new();
        let mut grants = BTreeMap::new();
        let mut holds = BTreeMap::new();
        for (i, c) in cars.iter_mut().enumerate() {
            let mut lane = &lanes[c.lane_index];
            let horizon = (c.speed * 2. + c.speed.powi(2) / 4. + 8.).max(32.);
            // A map seam may leave only a few metres on the last approach.
            // Project the stop back along the unique approach, keeping the
            // actual next lane and the eventual turn as separate choices.
            let mut offset = 0.;
            let mut hops = 0;
            let mut approach = c.approach;
            let mut front = !occupied[lane.index]
                .iter()
                .any(|&(id, s, _)| id != c.id && s > c.s_along_lane);
            for (section, start) in self.approach_sections(c) {
                offset = start;
                approach = self
                    .map
                    .network
                    .next_approach(approach, lane.index, section.index);
                lane = section;
                hops += 1;
                front &= occupied[lane.index].is_empty();
            }
            let remaining = offset + lane.length - c.s_along_lane;
            if c.is_cyclist()
                || lane.is_junction_lane
                || c.accident.is_some()
                || c.lane_change.is_some()
                || remaining > horizon
                || !lane.successors.iter().any(|&n| lanes[n].is_junction_lane)
            {
                c.junction_grant = None;
                c.request_since = None;
                continue;
            }
            let options = self.map.network.usable_successors(lane, false, approach);
            let mut turn = if hops == 0 {
                c.planned_successor
            } else {
                c.motor_trip()
                    .and_then(|t| t.remaining().get(hops + 1).copied())
            };
            if c.trip.is_none() && turn.is_none_or(|n| !options.clone().any(|j| j == n)) {
                // Background traffic also needs a stable turn before reaching a fork.
                let count = options.clone().count();
                if count > 0 {
                    let mut rng = DeterministicRng::from_seed_and_entity(
                        self.traffic.dawdle_seed ^ lane.index as u64,
                        c.id,
                    );
                    turn = options
                        .clone()
                        .nth((rng.next_u64() % count as u64) as usize);
                    if hops == 0 {
                        c.planned_successor = turn;
                    }
                }
            }
            let Some(next) =
                turn.filter(|&n| lanes[n].is_junction_lane && lane.successors.contains(&n))
            else {
                c.junction_grant = None;
                c.request_since = None;
                continue;
            };
            let length = c.dimensions(self.config).0;
            let stop = offset + self.signal_stop(lane, length);
            let distance = stop - c.s_along_lane;
            let red = red_or_yellow(lane, signals);
            let committed = distance < -0.3;
            let yields = self.signals.lane_signs[next].must_yield(0., lanes[next].length);
            // A yield approach can request a gap before the priority stream
            // comes into range. Recheck while a comfortable stop is possible.
            if committed
                || (front
                    && c.junction_grant == Some(next)
                    && (!yields || distance <= c.speed.powi(2) / (2. * self.apparent_decel(c)))
                    && !red
                    && self.junction_exit_from(c, lane.index, next, occupied) == Exit::Clear)
            {
                grants.insert(next, c.id);
                continue;
            }
            c.junction_grant = None;
            if !front {
                c.request_since = None;
                continue;
            }

            let must_stop = self.signals.lane_signs[lane.index]
                .stop(c.s_along_lane - offset, 0.5 * length, c.served_stop())
                .is_some();
            if must_stop {
                continue;
            }
            let since = *c.request_since.get_or_insert(self.scenario.event_time);
            let eta = distance.max(0.) / c.speed.max(2.);
            if eta > 3.0 && distance > 10. {
                continue;
            }
            pending.push((
                (red, yields, since.to_bits(), c.id),
                i,
                lane.index,
                next,
                stop,
            ));
        }
        pending.sort_by_key(|r| r.0);
        for ((red, _, _, id), i, arm, next, stop) in pending {
            let conflict = self
                .map
                .conflict_graph
                .lane_conflicts(next)
                .iter()
                .find_map(|zone| {
                    let other = zone.other_lane;
                    // A signed merge uses the live gap at its yield point so a
                    // circulating stream is not held by an entering vehicle.
                    // For a crossing, priority orders competing requests, but it
                    // cannot preempt a car already committed to the shared area.
                    let signed_priority = self.signals.lane_signs[next]
                        .must_yield(zone.my_s_enter, zone.my_s_exit)
                        != self.signals.lane_signs[other]
                            .must_yield(zone.other_s_enter, zone.other_s_exit);
                    // When a merge has its own approach lane the two streams
                    // can progress in parallel. Once inside, shared-exit headway
                    // controls following along the common downstream pavement.
                    if zone.kind == ConflictKind::Merging && zone.my_s_enter > CROSS_LANE_RANGE_M {
                        return None;
                    }
                    // Reserve the entrance neighborhood only. Long connectors
                    // may cross several independent queues farther downstream.
                    let approach = |index: usize| {
                        (lanes[index].speed_limit.max(5.) * 2.5).min(2. * CROSS_LANE_RANGE_M)
                    };
                    if !lanes[other].is_junction_lane
                        || (signed_priority && zone.kind != ConflictKind::Crossing)
                        || zone.my_s_enter > approach(next)
                    {
                        return None;
                    }
                    // An occupied conflict takes precedence over a pending grant.
                    occupied[other]
                        .iter()
                        .find(|&&(_, s, speed)| {
                            s <= zone.other_s_exit + 0.5
                                && (zone.other_s_enter <= approach(other)
                                    || s + speed * 2.5 + 0.5 >= zone.other_s_enter)
                        })
                        .map(|r| r.0)
                        .or_else(|| {
                            grants
                                .get(&other)
                                .copied()
                                .filter(|_| zone.other_s_enter <= approach(other))
                        })
                });
            let exit = self.junction_exit_from(&cars[i], arm, next, occupied);
            let exit_open = exit == Exit::Clear;
            if conflict.is_some() || !exit_open {
                holds.insert(
                    id,
                    Hold {
                        station: stop,
                        reason: if exit_open {
                            StopReason::JunctionQueue
                        } else {
                            StopReason::BlockedExit
                        },
                        blocker: if exit_open { conflict } else { exit.blocker() },
                    },
                );
                // At an all-way stop, opposing streams can otherwise alternate
                // indefinitely and starve the oldest conflicting request.
                // Protect its place in this pass only. Never give it permission
                // to move until the occupied conflict and its exit are clear.
                if !red
                    && exit_open
                    && cars[i].served_stop().is_some()
                    && (cars[i].s_along_lane - stop).abs() <= 0.6
                    && cars[i].speed < 0.15
                {
                    grants.insert(next, id);
                }
            } else if !red {
                grants.insert(next, id);
                cars[i].junction_grant = Some(next);
            }
        }
        holds
    }
}
