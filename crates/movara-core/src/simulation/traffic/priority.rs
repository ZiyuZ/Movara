use super::*;
impl World {
    pub(super) fn right_turn_on_red_permitted(
        &self,
        vehicle: &Vehicle,
        lane: &DirectedLane,
        signals: &JunctionSignalController,
        occupants: &LaneOccupants,
        pedestrians: &[Pedestrian],
        rtor: RtorThresholds,
    ) -> bool {
        let Some((id, group)) = lane.signal_junction_id.zip(lane.signal_group) else {
            return false;
        };
        if !lane.right_turn_only || !signals.allows_right_turn_on_red(id) {
            return false;
        }
        if signals.lane_color(id, group, lane.approach_direction, lane.left_turn_only)
            != SignalColor::Red
        {
            return false;
        }
        // Require slowing near the stop line before checking cross-traffic and pedestrians.
        // Once admitted past the waiting point, keep checking conflicts, but
        // do not require the driver to slow to a stop again on every tick.
        let gap = self.signal_stop(lane, vehicle.dimensions(self.config).0) - vehicle.s_along_lane;
        if gap > 1.5 || (gap >= 0. && vehicle.speed > rtor.max_stop_speed_mps) {
            return false;
        }
        let ped_range = CROSS_LANE_RANGE_M.max(
            rtor.min_ped_gap_m
                + vehicle.dimensions(self.config).0 * 0.5
                + Pedestrian::RADIUS
                + crate::simulation::pedestrians::CROSS_LANE_MARGIN_M
                + 0.5,
        );
        if self
            .pedestrian_yield_distance_within(vehicle, pedestrians, ped_range, None)
            .0
            <= rtor.min_ped_gap_m
        {
            return false;
        }
        let mut successors =
            self.map
                .network
                .usable_successors(lane, vehicle.is_cyclist(), vehicle.approach);
        let Some(first) = successors.next() else {
            return false;
        };
        std::iter::once(first).chain(successors).all(|next| {
            self.junction_exit(vehicle, next, occupants) == Exit::Clear
                && self
                    .map
                    .conflict_graph
                    .lane_conflicts(next)
                    .iter()
                    .all(|zone| {
                        let lo = zone.other_s_enter - rtor.cross_traffic_lookback_m;
                        let hi = zone.other_s_exit;
                        let conflict_occupied = occupants[zone.other_lane]
                            .iter()
                            .any(|&(other_id, s, _)| other_id != vehicle.id && s >= lo && s <= hi);
                        let upstream_occupied = lo < 0.0
                            && self.map.network.driving_lanes[zone.other_lane]
                                .predecessors
                                .iter()
                                .any(|&pred| {
                                    let pred_len = self.map.network.driving_lanes[pred].length;
                                    occupants[pred].iter().any(|&(other_id, s, _)| {
                                        other_id != vehicle.id && pred_len - s <= -lo
                                    })
                                });
                        !conflict_occupied && !upstream_occupied
                    })
        })
    }

    pub(super) fn in_rtor_junction_turn(
        &self,
        lane: &DirectedLane,
        signals: &JunctionSignalController,
    ) -> bool {
        if !lane.is_junction_lane || lane.predecessors.is_empty() {
            return false;
        }
        lane.predecessors.iter().all(|&pred_idx| {
            let mut current = &self.map.network.driving_lanes[pred_idx];
            for _ in 0..4 {
                if !current.is_junction_lane {
                    break;
                }
                let [prev] = current.predecessors.as_slice() else {
                    return false;
                };
                current = &self.map.network.driving_lanes[*prev];
            }
            current.right_turn_only
                && current
                    .signal_junction_id
                    .zip(current.signal_group)
                    .is_some_and(|(id, group)| {
                        signals.allows_right_turn_on_red(id)
                            && signals.lane_color(
                                id,
                                group,
                                current.approach_direction,
                                current.left_turn_only,
                            ) == SignalColor::Red
                    })
        })
    }

    // Build a feasible initial stream even when a spawn point lies immediately
    // upstream of a conflict or a slower road user. Explicit cruise starts
    // deliberately bypass this initialization for controlled experiments.
    pub(super) fn native_entry_speed<'a>(
        &self,
        car: &Vehicle,
        mut speed: f64,
        occupied: &LaneOccupants,
        pedestrians: impl Iterator<Item = &'a Pedestrian>,
    ) -> f64 {
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let params = driver_parameters(self.traffic.traffic_model_params, car.driver_profile);
        let friction = self.effective_friction_at(car.pose.position);
        let mut stop = self.conflict_stop_distance(car, occupied, false).0;
        // A short entry can start inside the normal braking approach. Account
        // for active crossings and mandatory stops before inserting the car.
        let length = car.dimensions(self.config).0;
        let decel = params.comfort_decel * friction;
        let horizon = (speed * speed / (2. * decel) + length).max(CROSS_LANE_RANGE_M);
        stop = stop.min(
            self.pedestrian_yield_distance_within(car, pedestrians, horizon, None)
                .0,
        );
        for (index, s) in std::iter::once((lane.index, car.s_along_lane)).chain(
            lane.successors
                .iter()
                .map(|&i| (i, car.s_along_lane - lane.length)),
        ) {
            let approach = &self.map.network.driving_lanes[index];
            if let Some((_, distance)) = self.signals.lane_signs[index].stop(s, length * 0.5, None)
            {
                stop = stop.min(distance);
            }
            let line = self.signal_stop(approach, length);
            if red_or_yellow(approach, &self.signals.controller) && line >= s {
                stop = stop.min(line - s);
            }
        }
        if stop.is_finite() {
            speed = speed.min((2.0 * stop * params.comfort_decel * friction).sqrt());
        }
        let lanes = std::iter::once((lane.index, -car.s_along_lane)).chain(
            lane.successors
                .iter()
                .map(|&i| (i, lane.length - car.s_along_lane)),
        );
        for (index, offset) in lanes {
            for &(id, s, v) in &occupied[index] {
                if id == car.id || s + offset <= 0.0 || s + offset > 50.0 {
                    continue;
                }
                let length = self
                    .vehicle_by_id(id)
                    .map_or(self.config.vehicle_length, |v| v.dimensions(self.config).0);
                let gap = s + offset - 0.5 * (length + self.config.vehicle_length);
                speed = speed.min(
                    (2. * params.comfort_decel * friction * (gap - params.min_gap_m).max(0.)
                        + v * v)
                        .sqrt(),
                );
            }
        }
        speed
    }

    pub(super) fn conflict_stop_distance(
        &self,
        vehicle: &Vehicle,
        occupants: &LaneOccupants,
        recovering: bool,
    ) -> (f64, Option<u64>) {
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        let (mut distance, mut blocker) = self.lane_conflict_distance(
            vehicle,
            lane.index,
            vehicle.s_along_lane,
            occupants,
            recovering,
        );
        let remaining = lane.length - vehicle.s_along_lane;
        if let Some(next) = vehicle
            .planned_successor
            .as_ref()
            .filter(|i| lane.successors.contains(i))
            .or(match lane.successors.as_slice() {
                [n] => Some(n),
                _ => None,
            })
            && remaining < CROSS_LANE_RANGE_M
        {
            let (ahead, id) =
                self.lane_conflict_distance(vehicle, *next, 0., occupants, recovering);
            if remaining + ahead < distance {
                distance = remaining + ahead;
                blocker = id;
            }
        }
        (distance.max(0.0), blocker)
    }

    pub(super) fn lane_conflict_distance(
        &self,
        vehicle: &Vehicle,
        lane_index: usize,
        station: f64,
        occupants: &LaneOccupants,
        recovering: bool,
    ) -> (f64, Option<u64>) {
        let mut distance = f64::INFINITY;
        let mut blocker = None;
        for zone in self.map.conflict_graph.lane_conflicts(lane_index) {
            if zone.my_s_enter - station > CROSS_LANE_RANGE_M {
                break;
            }
            if station > zone.my_s_exit {
                continue;
            }
            let stop = zone.my_s_enter - CONFLICT_STOP_MARGIN;
            // The desired stop includes a buffer. A driver creeping a few
            // centimetres beyond that target has not entered the conflict.
            let inside = vehicle.lane_index == lane_index && station >= zone.my_s_enter;
            let lane = &self.map.network.driving_lanes[lane_index];
            let other_lane = &self.map.network.driving_lanes[zone.other_lane];
            // The nearest approach must go before a car farther back in the
            // competing queue. Otherwise arrival order can cycle across lanes.
            let merging = shared_exit(lane, other_lane, zone);
            let approach = |distance: f64| if merging { distance.max(0.0) } else { 0.0 };
            let priority = (
                !inside,
                self.rules_for(vehicle.is_cyclist())[lane_index]
                    .must_yield(zone.my_s_enter, zone.my_s_exit),
                !self.map.network.driving_lanes[vehicle.lane_index].is_junction_lane,
                approach(stop - station),
                vehicle.id,
            );
            let other_stop = zone.other_s_enter - CONFLICT_STOP_MARGIN;
            // A short priority arm may begin only a few metres before the
            // conflict. Look upstream across its seam when the approaching
            // traffic has a single continuation into this crossing.
            let priority_approaching =
                if !inside && priority.1 && !merging && zone.other_s_enter < CROSS_LANE_RANGE_M {
                    other_lane.predecessors.iter().find_map(|&pred| {
                        let upstream = &self.map.network.driving_lanes[pred];
                        if upstream.successors.as_slice() != [zone.other_lane] {
                            return None;
                        }
                        occupants[pred]
                            .iter()
                            .find(|&&(id, s, speed)| {
                                id != vehicle.id
                                    && speed > 0.15
                                    && upstream.length - s + zone.other_s_enter
                                        <= CROSS_LANE_RANGE_M
                                    && !self.participant_yields(
                                        id,
                                        zone.other_lane,
                                        zone.other_s_enter,
                                        zone.other_s_exit,
                                    )
                            })
                            .map(|row| row.0)
                    })
                } else {
                    None
                };
            let conflict = priority_approaching.or_else(|| {
                occupants[zone.other_lane]
                    .iter()
                    .find(|&&(id, s, speed)| {
                        if id == vehicle.id
                            || (vehicle.clearance_from == Some(id) && speed < 0.15)
                            || s < zone.other_s_enter - CROSS_LANE_RANGE_M
                            || s > zone.other_s_exit
                            || (recovering && speed < 0.15 && s < other_stop)
                        {
                            return false;
                        }
                        let other_priority = (
                            s < zone.other_s_enter,
                            self.participant_yields(
                                id,
                                zone.other_lane,
                                zone.other_s_enter,
                                zone.other_s_exit,
                            ),
                            !other_lane.is_junction_lane,
                            approach(other_stop - s),
                            id,
                        );
                        if other_priority >= priority {
                            return false;
                        }
                        if zone.kind != ConflictKind::Merging {
                            return true;
                        }
                        // Only the current lane has merge leaders in the following model.
                        // Keep conflict checks for a prospective target or successor.
                        if vehicle.lane_index == lane_index
                            && merged_headway(lane, station, other_lane, s, zone).is_some()
                        {
                            return false;
                        }
                        // A long merge can remain occupied far downstream.
                        let nearby = |pose: Pose3| {
                            let dx = pose.position.x - vehicle.pose.position.x;
                            let dy = pose.position.y - vehicle.pose.position.y;
                            dx.hypot(dy) <= CROSS_LANE_RANGE_M + 0.5 * speed
                        };
                        if self.traffic_model() == TrafficModelPreset::MovaraNative
                            && !vehicle.is_cyclist()
                        {
                            self.map
                                .network
                                .sample_lane_pose(zone.other_lane, s)
                                .is_ok_and(nearby)
                        } else {
                            self.vehicle_by_id(id)
                                .is_none_or(|other| nearby(other.pose))
                        }
                    })
                    .map(|row| row.0)
            });
            if conflict.is_some() && stop - station < distance {
                distance = stop - station;
                blocker = conflict;
            }
        }
        (distance, blocker)
    }
}
