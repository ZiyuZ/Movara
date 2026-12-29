//! Coordinate autonomous junction movements before the stop line.
//! Grants constrain requests to the longitudinal controller, never physical motion.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Hold {
    pub station: f64,
    pub reason: StopReason,
    pub blocker: Option<u64>,
}

/// Followers can read an occupied crossing before leading the queue. They
/// only observe the result of arbitration and never acquire a reservation.
struct Approach {
    index: usize,
    arm: usize,
    turn: usize,
    stop: f64,
    red: bool,
    yields: bool,
    since: f64,
    preview: bool,
}

fn committed_to_cross(
    distance: f64,
    overhang: f64,
    speed: f64,
    dt: f64,
    color: Option<SignalColor>,
    granted: bool,
) -> bool {
    // A vehicle placed just beyond its braking aim on a fresh green
    // still has to give way to the previous phase. A car already
    // admitted on green retains its reservation as it crosses the line.
    if color == Some(SignalColor::Green) && !granted {
        return false;
    }
    // Reserve conflicts for vehicles rolling beyond the braking aim and for
    // anyone already in the intersection. A car stopped on its own red at
    // the stripe must not consume the entire opposing protected phase.
    distance < -0.3
        && (speed > 0.15
            || color.is_none_or(|c| c == SignalColor::Green)
            || past_signal_line(overhang, speed * dt, color))
}

impl World {
    /// A cycle is evidence of competing reservations, not clearance to move.
    /// Release just one edge, only while its blocker stays stopped. The ordinary
    /// longitudinal, pedestrian, signal and swept-contact checks remain active.
    pub(super) fn resolve_standoffs(
        &self,
        cars: &mut [Vehicle],
        signals: &JunctionSignalController,
        holds: &mut BTreeMap<u64, Hold>,
    ) -> Result<(), CoreError> {
        use crate::simulation::WaitCause;
        let lanes = &self.map.network.driving_lanes;
        let mut seen = BTreeSet::new();
        let mut releases = BTreeMap::new();
        for c in cars.iter() {
            if let Some(id) = c.clearance_from {
                if self.vehicle_by_id(id).is_some_and(|b| b.speed < 0.15)
                    && (lanes[c.lane_index].is_junction_lane
                        || holds.get(&c.id).is_some_and(|h| h.blocker == Some(id)))
                {
                    releases.insert(c.id, id);
                }
                continue;
            }
            if c.stopped_s < YIELD_RECOVERY_DELAY
                || seen.contains(&c.id)
                || !matches!(
                    c.longitudinal_step.as_ref().and_then(|s| s.stop_reason),
                    Some(StopReason::Conflict | StopReason::JunctionQueue)
                )
            {
                continue;
            }
            let trace = self.wait_trace(c.id)?;
            seen.extend(trace.vehicles.iter().map(|v| v.vehicle));
            let Some(start) = trace.cycle_start else {
                continue;
            };
            let cycle = &trace.vehicles[start..];
            if cycle.iter().any(|v| {
                v.stopped_s < YIELD_RECOVERY_DELAY || red_or_yellow(&lanes[v.lane], signals)
            }) {
                continue;
            }
            let mut choices = Vec::new();
            for v in cycle {
                if let WaitCause::Constraint {
                    reason: StopReason::Conflict | StopReason::JunctionQueue,
                    target: Some(other),
                    ..
                } = v.cause
                    && let Some(car) = self.vehicle_by_id(v.vehicle)
                    && car.lane_change.is_none()
                    && !car.is_cyclist()
                    && car.accident.is_none()
                    && self.ego.external_id() != Some(v.vehicle)
                {
                    let lane = &lanes[v.lane];
                    let yields = self.signals.lane_signs[v.lane].must_yield(0., lane.length);
                    choices.push((!lane.is_junction_lane, yields, car.id, other));
                }
            }
            choices.sort_unstable();
            for (_, _, id, other) in choices {
                let car = self.vehicle_by_id(id).unwrap();
                if self.creep_clear(car, 4.)? {
                    releases.insert(id, other);
                    break;
                }
            }
        }
        for c in cars {
            c.clearance_from = None;
            if let Some(&other) = releases.get(&c.id)
                && !red_or_yellow(&lanes[c.lane_index], signals)
                && self.creep_clear(c, 1.)?
            {
                c.clearance_from = Some(other);
                if holds.get(&c.id).is_some_and(|h| {
                    h.reason == StopReason::JunctionQueue && h.blocker == Some(other)
                }) {
                    holds.remove(&c.id);
                }
            }
        }
        Ok(())
    }

    fn creep_clear(&self, c: &Vehicle, distance: f64) -> Result<bool, CoreError> {
        let lane = &self.map.network.driving_lanes[c.lane_index];
        let (length, width, height) = c.dimensions(self.config);
        let filter = SweptObbSafetyFilter {
            scenery: Some(&self.map.scenery),
            footprint: Footprint::Rectangle { length, width },
            clearance: Footprint::Rectangle {
                length: length + 0.2,
                width: width + 0.2,
            },
            height,
            vehicles: &self
                .road_users()
                .filter(|v| v.id != c.id)
                .map(|v| (v.id, body(v, self.config)))
                .collect(),
            external_ego: self.ego.external_id(),
            pedestrians: &self.pedestrians.walkers,
            hazards: &self.environment.hazards,
        };
        let end = c.s_along_lane + distance;
        let mut path = vec![(lane.index, c.s_along_lane, end.min(lane.length))];
        if end > lane.length {
            let Some(next) = c.planned_successor.or(match lane.successors.as_slice() {
                [n] => Some(*n),
                _ => None,
            }) else {
                return Ok(false);
            };
            path.push((
                next,
                0.,
                (end - lane.length).min(self.map.network.driving_lanes[next].length),
            ));
        }
        Ok(filter.clip(&self.map.network, c, &path)?.is_none())
    }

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
            // Two consecutive junctions may leave less than a bus length
            // between their connectors. A driver already on the first
            // connector can see the departure lane ahead and must start
            // braking there. Never look through a second connector.
            if lanes[*next].is_junction_lane
                || (lane.is_junction_lane
                    && self.traffic_model() != TrafficModelPreset::MovaraNative)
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
        dt: f64,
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
                || (self.traffic_model() != TrafficModelPreset::MovaraNative
                    && lane.signal_junction_id.is_some())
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
            let color = aspect(lane, signals);
            let red = color.is_some_and(|c| c != SignalColor::Green);
            let overhang = c.s_along_lane - offset - self.signal_line(lane, length);
            let committed = committed_to_cross(
                distance,
                overhang,
                c.speed,
                dt,
                color,
                c.junction_grant == Some(next),
            );
            // A braking vehicle can overrun its waiting point. An overrun
            // must not cancel a prior refusal, otherwise it accelerates into
            // the very stream it was braking for. Retry the same request
            // until the crossing and its exit actually clear.
            let waiting = c.junction_grant.is_none()
                && c.longitudinal_step.as_ref().is_some_and(|step| {
                    matches!(
                        step.stop_reason,
                        Some(StopReason::JunctionQueue | StopReason::BlockedExit)
                    )
                });
            let yields = self.signals.lane_signs[next].must_yield(0., lanes[next].length);
            // A yield approach can request a gap before the priority stream
            // comes into range. Recheck while a comfortable stop is possible.
            if (committed && !waiting)
                || (front
                    && c.junction_grant == Some(next)
                    && (!yields || distance <= c.speed.powi(2) / (2. * self.apparent_decel(c)))
                    && !red
                    && self.admission_exit(c, lane.index, next, occupied) == Exit::Clear)
            {
                grants.insert(next, c.id);
                continue;
            }
            c.junction_grant = None;
            if !front {
                c.request_since = None;
            }
            let must_stop = self.signals.lane_signs[lane.index]
                .stop(c.s_along_lane - offset, 0.5 * length, c.served_stop())
                .is_some();
            if must_stop {
                continue;
            }
            let now = self.scenario.event_time;
            let since = if front {
                *c.request_since.get_or_insert(now)
            } else {
                now
            };
            let eta = distance.max(0.) / c.speed.max(2.);
            let preview = !front || (eta > 3.0 && distance > 10.);
            if preview && (red || self.traffic_model() != TrafficModelPreset::MovaraNative) {
                continue;
            }
            pending.push(Approach {
                index: i,
                arm: lane.index,
                turn: next,
                stop,
                preview,
                yields,
                since,
                red: red && !past_signal_line(overhang, c.speed * dt, color),
            });
        }
        // Resolve leading vehicles first. Read the resulting reservations
        // for those still behind a leader or outside the grant interval.
        pending.sort_by_key(|r| {
            (
                r.preview,
                r.red,
                r.yields,
                r.since.to_bits(),
                cars[r.index].id,
            )
        });
        for Approach {
            index: i,
            arm,
            turn: next,
            stop,
            red,
            preview,
            ..
        } in pending
        {
            let id = cars[i].id;
            let conflict = self
                .map
                .conflict_graph
                .lane_conflicts(next)
                .iter()
                .find_map(|zone| {
                    let other = zone.other_lane;
                    if self.traffic_model() == TrafficModelPreset::MovaraNative
                        && diverge::common_entry(&lanes[next], &lanes[other], zone)
                    {
                        return None;
                    }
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
                    // At a wide signalized junction the previous stream can
                    // still be clearing a crossing in the far half when the
                    // next receives green. Reserve that crossing even if it
                    // lies beyond both drivers' current braking distances.
                    // Do not serialize unrelated downstream junctions or
                    // parallel traffic on the same approach.
                    let same_box = zone.kind == ConflictKind::Crossing
                        && self.traffic_model() == TrafficModelPreset::MovaraNative
                        && !lanes[other].bicycle_only
                        && lanes[arm].signal_junction_id.is_some_and(|id| {
                            lanes[next].junction_id == Some(id)
                                && lanes[other].junction_id == Some(id)
                        });
                    let approach = |index: usize| {
                        let speed = lanes[index].speed_limit.max(5.);
                        let distance = (speed * 2.5).min(2. * CROSS_LANE_RANGE_M);
                        if zone.kind == ConflictKind::Crossing
                            && self.traffic_model() == TrafficModelPreset::MovaraNative
                        {
                            // Include the far lanes of a wide junction when
                            // a fast approach requires more than 25 m to brake.
                            distance.max(super::priority::crossing_range(speed, 3.5))
                        } else {
                            distance
                        }
                    };
                    if !lanes[other].is_junction_lane
                        || (signed_priority && zone.kind != ConflictKind::Crossing)
                        || (!same_box && zone.my_s_enter > approach(next))
                    {
                        return None;
                    }
                    // A turning driver has to leave the parallel cycle track
                    // clear. Use the same waiting point while a rider crosses
                    // the lane boundary, not a new stop at the last instant.
                    let crossing_track = lanes[other].bicycle_only
                        && self.traffic_model() == TrafficModelPreset::MovaraNative
                        && zone.kind == ConflictKind::Crossing
                        && priority::same_cycle_approach(
                            self.network(),
                            &lanes[next],
                            &lanes[other],
                        );
                    // An occupied conflict takes precedence over a pending grant.
                    occupied[other]
                        .iter()
                        .find(|&&(_, s, speed)| {
                            s <= zone.other_s_exit + 0.5
                                && (same_box
                                    || zone.other_s_enter <= approach(other)
                                    || s + speed * 2.5 + 0.5 >= zone.other_s_enter)
                        })
                        .map(|r| r.0)
                        .or_else(|| {
                            if crossing_track {
                                self.approaching_priority(id, zone, occupied)
                            } else {
                                None
                            }
                        })
                        .or_else(|| {
                            grants
                                .get(&other)
                                .copied()
                                .filter(|_| same_box || zone.other_s_enter <= approach(other))
                        })
                })
                .or_else(|| self.adjacent_turn_blocker(&cars[i], &lanes[next], occupied, &grants));
            let exit = self.admission_exit(&cars[i], arm, next, occupied);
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
                if !preview
                    && !red
                    && exit_open
                    && cars[i].served_stop().is_some()
                    && (cars[i].s_along_lane - stop).abs() <= 0.6
                    && cars[i].speed < 0.15
                {
                    grants.insert(next, id);
                }
            } else if !preview && !red {
                grants.insert(next, id);
                cars[i].junction_grant = Some(next);
            }
        }
        holds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_on_a_connector_can_prepare_for_the_next_stop_line() {
        use crate::simulation::population::{Location, PlacedVehicle, Population};
        use crate::{RoadNetwork, VehicleModel, WorldConfig, parse_xodr};
        // Two junction connectors separated by less than one bus length.
        let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
        for (i, x, len) in [(0, 0., 30.), (1, 30., 26.), (2, 56., 10.2), (3, 66.2, 20.)] {
            xml.push_str(&format!(r#"<road id="{i}" length="{len}" junction="-1">
                <planView><geometry s="0" x="{x}" y="0" hdg="0" length="{len}"><line/></geometry></planView>
                <lanes><laneSection s="0"><right><lane id="-1" type="driving">
                <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
                </lane></right></laneSection></lanes></road>"#));
        }
        xml.push_str("</OpenDRIVE>");
        let mut road = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 2.).unwrap();
        for (i, lane) in road.driving_lanes.iter_mut().enumerate() {
            lane.is_junction_lane = i % 2 == 1;
            if i < 3 {
                lane.successors.push(i + 1);
            }
            if i > 0 {
                lane.predecessors.push(i - 1);
            }
        }
        let mut population = Population::default();
        population.vehicles.push(PlacedVehicle {
            model: Some(VehicleModel::HigerA10),
            headsign: None,
            name: "Bus".into(),
            start: Location {
                key: road.driving_lanes[0].key.clone(),
                x: 18.,
                y: -1.75,
            },
            speed_mps: 10.,
            exit: None,
            stops: None,
            curb_stop: None,
        });
        let config = WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            traffic_model: TrafficModelPreset::MovaraNative,
            ..Default::default()
        };
        let mut world =
            World::new_with_population(road, config, 42, vec![], &population, (vec![], 20))
                .unwrap();
        assert_eq!(world.approach_sections(&world.vehicles()[0]).count(), 0);
        for _ in 0..100 {
            world.step(0.05).unwrap();
            if world.vehicles()[0].lane_index == 1 {
                break;
            }
        }
        assert_eq!(world.vehicles()[0].lane_index, 1);
        let sections = world
            .approach_sections(&world.vehicles()[0])
            .map(|(lane, s)| (lane.index, s))
            .collect::<Vec<_>>();
        assert_eq!(sections, vec![(2, 26.)]);
    }

    #[test]
    fn a_stopped_red_approach_cannot_hold_the_protected_crossing() {
        use SignalColor::*;
        // A 0.5 m stand-off. The car stopped 0.4 m beyond the driver's aim.
        assert!(!committed_to_cross(-0.4, -0.1, 0., 0.05, Some(Red), false));
        assert!(!committed_to_cross(-0.5, 0., 0., 0.05, Some(Yellow), false));
        assert!(!committed_to_cross(
            -1.4,
            0.9,
            1.5,
            0.05,
            Some(Green),
            false
        ));
        assert!(committed_to_cross(-0.4, -0.1, 0., 0.05, Some(Green), true));
        assert!(committed_to_cross(-0.4, -0.1, 0., 0.05, None, false));
        // Retain protection for an overshoot or a moving straddler.
        assert!(committed_to_cross(-0.9, 0.4, 0., 0.05, Some(Red), false));
        assert!(committed_to_cross(-0.4, -0.1, 7., 0.05, Some(Red), false));
        assert!(past_signal_line(0.1, 0.36, Some(Yellow)));
        assert!(!past_signal_line(0.1, 0., Some(Yellow)));
    }
}
