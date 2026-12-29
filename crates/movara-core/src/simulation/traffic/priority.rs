use super::*;

pub(super) fn overhang(length: f64) -> f64 {
    (length * 0.5 - crate::network::conflict_graph::HALF_VEHICLE_LENGTH).max(0.)
}

fn crosses_into_exit(lane: &DirectedLane, other: &DirectedLane, zone: &ConflictZone) -> bool {
    zone.kind == ConflictKind::Crossing
        && lane.successors.len() == 1
        && lane.successors == other.successors
        && zone.my_s_exit >= lane.length
        && zone.other_s_exit >= other.length
}

pub(super) fn crossing_range(speed: f64, decel: f64) -> f64 {
    // Include half a second for the brake response. A driver at 60 km/h
    // cannot stop within the fixed neighbourhood of a crossing.
    CROSS_LANE_RANGE_M.max(speed * (0.5 + speed / (2. * decel.max(0.1))))
}

// A right turn can cross the through cycle track almost immediately.
// Both approach lanes are released together. Order the conflict before
// either reference point crosses the seam, regardless of vehicle IDs.
pub(super) fn same_cycle_approach(net: &RoadNetwork, a: &DirectedLane, b: &DirectedLane) -> bool {
    a.bicycle_only != b.bicycle_only
        && a.is_junction_lane
        && b.is_junction_lane
        && a.predecessors.iter().any(|&i| {
            let left = &net.driving_lanes[i];
            b.predecessors.iter().any(|&j| {
                let right = &net.driving_lanes[j];
                left.key.road_id == right.key.road_id
                    && left.road_s_direction == right.road_s_direction
                    && left.bicycle_only != right.bicycle_only
            })
        })
}

impl World {
    // A bus crossing obliquely becomes the new leader as it straightens.
    // Allow for the shortfall in the reference envelope and reserve the
    // standstill headway before that transition, not in the final metre.
    fn tail_room(&self, car: &Vehicle, length: f64) -> f64 {
        if length <= 6. {
            return 0.;
        }
        let params = driver_parameters(self.traffic_model_params(), car.driver_profile);
        overhang(length) + params.min_gap_m
    }

    /// Both turns can have a green. A visible, moving bus with its
    /// indicator on gives advance notice before reaching the connector.
    /// Store a fixed yielding station in the observation, so a delayed
    /// response still subtracts the distance already travelled.
    pub(in crate::simulation) fn turning_merge(
        &self,
        car: &Vehicle,
        other: &Vehicle,
        length: f64,
    ) -> Result<Option<(usize, f64, u64)>, CoreError> {
        if length <= 6. || other.speed < 1. || other.left_blinker == other.right_blinker {
            return Ok(None);
        }
        let lanes = &self.network().driving_lanes;
        let lane = &lanes[car.lane_index];
        let source = &lanes[other.lane_index];
        if !lane.is_junction_lane
            || source.is_junction_lane
            || source.length - other.s_along_lane > (other.speed * 1.6).min(18.)
        {
            return Ok(None);
        }
        for zone in self.map.conflict_graph.lane_conflicts(lane.index) {
            let turn = &lanes[zone.other_lane];
            if !source.successors.contains(&turn.index) || !crosses_into_exit(lane, turn, zone) {
                continue;
            }
            let stop = zone.my_s_enter
                - CONFLICT_STOP_MARGIN
                - overhang(car.dimensions(self.config).0)
                - self.tail_room(car, length);
            if stop <= car.s_along_lane {
                continue;
            }
            let end = self.network().sample_lane_pose(turn.index, turn.length)?;
            let delta = normalize_angle(end.yaw - other.pose.yaw);
            if delta.abs() > TURN_SIGNAL_ANGLE && (delta > 0.) == other.left_blinker {
                return Ok(Some((lane.index, stop, other.id)));
            }
        }
        Ok(None)
    }

    fn crossing_lookahead(&self, vehicle: &Vehicle) -> f64 {
        if self.traffic_model() == TrafficModelPreset::MovaraNative && !vehicle.is_cyclist() {
            crossing_range(vehicle.speed, self.apparent_decel(vehicle))
        } else {
            CROSS_LANE_RANGE_M
        }
    }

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
        // A sampled rider may also accept a gap on red. Keep the exact
        // same slow approach, pedestrian, conflicting-lane and exit checks.
        if !(vehicle.rider.is_some_and(|r| r.red_gap)
            || (lane.right_turn_only && signals.allows_right_turn_on_red(id, lane)))
        {
            return false;
        }
        if signals.lane_color(id, group, lane) != SignalColor::Red {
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
                        signals.allows_right_turn_on_red(id, current)
                            && signals.lane_color(id, group, current) == SignalColor::Red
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
                let gap = s + offset - 0.5 * (length + car.dimensions(self.config).0);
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
            && remaining < self.crossing_lookahead(vehicle)
        {
            let (ahead, id) =
                self.lane_conflict_distance(vehicle, *next, 0., occupants, recovering);
            if remaining + ahead < distance {
                distance = remaining + ahead;
                blocker = id;
            }
        }
        if self.traffic_model() == TrafficModelPreset::MovaraNative && !vehicle.is_cyclist() {
            let (merge, id) = self.taper_stop(vehicle, occupants, recovering);
            if merge < distance {
                return (merge.max(0.), id);
            }
        }
        (distance.max(0.0), blocker)
    }

    /// Advance notice of priority traffic on a single continuation. Use
    /// the same station and scope for turn admission and for vehicles
    /// already entering the junction.
    pub(super) fn approaching_priority(
        &self,
        vehicle_id: u64,
        zone: &ConflictZone,
        occupants: &LaneOccupants,
    ) -> Option<u64> {
        if zone.other_s_enter >= CROSS_LANE_RANGE_M {
            return None;
        }
        let other_lane = &self.map.network.driving_lanes[zone.other_lane];
        other_lane.predecessors.iter().find_map(|&pred| {
            let upstream = &self.map.network.driving_lanes[pred];
            if upstream.successors.as_slice() != [zone.other_lane] {
                return None;
            }
            occupants[pred]
                .iter()
                .find(|&&(id, s, speed)| {
                    id != vehicle_id
                        && speed > 0.15
                        && upstream.length - s + zone.other_s_enter <= CROSS_LANE_RANGE_M
                        && !self.participant_yields(
                            id,
                            zone.other_lane,
                            zone.other_s_enter,
                            zone.other_s_exit,
                        )
                })
                .map(|row| row.0)
        })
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
        let mut lookahead = None;
        let lane = &self.map.network.driving_lanes[lane_index];
        let native =
            !vehicle.is_cyclist() && self.traffic_model() == TrafficModelPreset::MovaraNative;
        for zone in self.map.conflict_graph.lane_conflicts(lane_index) {
            let other_lane = &self.map.network.driving_lanes[zone.other_lane];
            let merging = shared_exit(lane, other_lane, zone);
            if native
                && ((merging
                    && lane.taper_lane.is_some()
                    && lane.taper_lane == other_lane.taper_lane)
                    || taper::shared_start(lane, other_lane, zone)
                    || diverge::common_entry(lane, other_lane, zone))
            {
                // Converging approaches use taper_stop. Traffic leaving
                // one common lane stays ordered by diverging_leader.
                continue;
            }
            if zone.my_s_enter - station > CROSS_LANE_RANGE_M {
                if zone.my_s_enter - station
                    > *lookahead.get_or_insert_with(|| self.crossing_lookahead(vehicle))
                {
                    break;
                }
                if zone.kind != ConflictKind::Crossing {
                    continue;
                }
            }
            if station > zone.my_s_exit {
                continue;
            }
            // The precomputed crossing envelope includes a passenger car
            // half-length. Keep a bus's front bumper behind that same edge.
            // A parallel merge has its own longitudinal headway calculation.
            let native_crossing = zone.kind == ConflictKind::Crossing
                && self.traffic_model() == TrafficModelPreset::MovaraNative;
            let extra = if native_crossing {
                overhang(vehicle.dimensions(self.config).0)
            } else {
                0.
            };
            let oblique_merge = native_crossing && crosses_into_exit(lane, other_lane, zone);
            let stop = zone.my_s_enter - CONFLICT_STOP_MARGIN - extra;
            // The desired stop includes a buffer. A driver creeping a few
            // centimetres beyond that target has not entered the conflict.
            // The front of a long vehicle with a committed turn can already
            // occupy the crossing before its centre reaches the connector.
            // Apply the same envelope as the stop target across that seam.
            let inside = if vehicle.lane_index == lane_index {
                station + extra >= zone.my_s_enter
            } else if extra > 0. && vehicle.junction_grant == Some(lane_index) {
                let arm = &self.map.network.driving_lanes[vehicle.lane_index];
                arm.successors.contains(&lane_index)
                    && vehicle.s_along_lane + extra >= arm.length + zone.my_s_enter
            } else {
                false
            };
            // The nearest approach must go before a car farther back in the
            // competing queue. Otherwise arrival order can cycle across lanes.
            let approach = |distance: f64| if merging { distance.max(0.0) } else { 0.0 };
            let cycle_crossing = zone.kind == ConflictKind::Crossing
                && self.traffic_model() == TrafficModelPreset::MovaraNative
                && same_cycle_approach(&self.map.network, lane, other_lane);
            let priority = (
                !inside,
                (cycle_crossing && other_lane.bicycle_only)
                    || self.rules_for(vehicle.is_cyclist())[lane_index]
                        .must_yield(zone.my_s_enter, zone.my_s_exit),
                !self.map.network.driving_lanes[vehicle.lane_index].is_junction_lane,
                approach(stop - station),
                vehicle.id,
            );
            let other_stop = zone.other_s_enter - CONFLICT_STOP_MARGIN;
            // A short priority arm may begin only a few metres before the
            // conflict. Look upstream across its seam when the approaching
            // traffic has a single continuation into this crossing.
            let priority_approaching = if !inside && priority.1 && !merging {
                self.approaching_priority(vehicle.id, zone, occupants)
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
                        let front = if oblique_merge {
                            self.vehicle_by_id(id)
                                .map_or(0., |v| overhang(v.dimensions(self.config).0))
                        } else {
                            0.
                        };
                        let other_priority = (
                            s + front < zone.other_s_enter,
                            (cycle_crossing && lane.bicycle_only)
                                || self.participant_yields(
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
            // A turning bus entering the *same* exit sweeps its rear
            // across the nominal waiting point. Reserve the portion of
            // that tail outside the car-sized crossing envelope. Use
            // only the fixed dimensions of the observed participant.
            let stop = if oblique_merge
                && let Some(other) = conflict.and_then(|id| self.vehicle_by_id(id))
            {
                stop - self.tail_room(vehicle, other.dimensions(self.config).0)
            } else {
                stop
            };
            if conflict.is_some() && stop - station < distance {
                distance = stop - station;
                blocker = conflict;
            }
        }
        (distance, blocker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The eastbound vehicle reaches the connector at x = 80 m. It
    // continues into cross traffic or turns across its own cycle track.
    fn crossing(x: f64, cycle_track: bool) -> (World, Vehicle) {
        let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
        for (i, start, y, h, length) in [
            (0, 0., 0., 0., 80.),
            (1, 80., 0., 0., if cycle_track { 21. } else { 50. }),
            if cycle_track {
                (2, 80., -3.5, 0., 50.)
            } else {
                (2, x - 1.75, -30., std::f64::consts::FRAC_PI_2, 50.)
            },
        ] {
            let line = if cycle_track && i == 1 {
                r#"<arc curvature="-0.075"/>"#
            } else {
                "<line/>"
            };
            xml.push_str(&format!(r#"<road id="{i}" length="{length}" junction="-1">
                <planView><geometry s="0" x="{start}" y="{y}" hdg="{h}" length="{length}">{line}</geometry></planView>
                <lanes><laneSection s="0"><right><lane id="-1" type="driving">
                <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
                </lane></right></laneSection></lanes></road>"#));
        }
        xml.push_str("</OpenDRIVE>");
        let mut road = RoadNetwork::from_xodr(&crate::parse_xodr(&xml).unwrap(), 2.).unwrap();
        road.driving_lanes[0].successors.push(1);
        road.driving_lanes[1].predecessors.push(0);
        road.driving_lanes[1].is_junction_lane = true;
        road.driving_lanes[2].is_junction_lane = true;
        if cycle_track {
            let mut bike = road.driving_lanes[0].clone();
            bike.index = 3;
            bike.key.lane_id = -2;
            for p in &mut bike.polyline {
                p.y -= 3.5;
            }
            bike.bicycle_only = true;
            bike.successors = vec![2];
            road.driving_lanes[2].bicycle_only = true;
            road.driving_lanes[2].predecessors.push(3);
            road.driving_lanes.push(bike);
        }
        let w = World::new(
            road,
            WorldConfig {
                target_vehicle_count: 1,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                traffic_model: TrafficModelPreset::MovaraNative,
                ..Default::default()
            },
            12,
        )
        .unwrap();
        let mut v = w.vehicles()[0].clone();
        v.lane_index = 0;
        v.planned_successor = Some(1);
        v.junction_grant = Some(1);
        v.speed = 60. / 3.6;
        (w, v)
    }

    #[test]
    fn right_turn_anticipates_a_moving_rider_in_the_adjacent_track() {
        let (w, mut v) = crossing(0., true);
        v.vehicle_model = Some(crate::VehicleModel::HigerA10);
        v.s_along_lane = 72.;
        v.speed = 5.;
        let mut observed = [vec![], vec![], vec![], vec![(494, 75., 3.6)]];
        assert_eq!(w.conflict_stop_distance(&v, &observed, false).1, Some(494));
        v.junction_grant = None;
        let hold = |traffic: &LaneOccupants| {
            let mut bus = v.clone();
            let holds = w.junction_admission(
                std::slice::from_mut(&mut bus),
                traffic,
                &w.signals.controller,
                0.05,
            );
            holds.get(&v.id).map(|h| (h.station, h.blocker))
        };
        let approach = hold(&observed).unwrap();
        assert_eq!(approach.1, Some(494));
        observed[3][0].2 = 0.;
        assert_eq!(w.conflict_stop_distance(&v, &observed, false).1, None);
        assert!(hold(&observed).is_none());
        observed[3].clear();
        observed[2].push((494, 0.1, 3.6));
        assert_eq!(hold(&observed), Some(approach));
    }

    #[test]
    fn see_a_far_crossing_before_the_connector_and_brake_at_speed() {
        let (w, mut v) = crossing(102., false);
        v.s_along_lane = 59.;
        let occupied = [vec![], vec![], vec![(37, 26., 3.)]];
        let (distance, other) = w.conflict_stop_distance(&v, &occupied, false);
        assert_eq!(other, Some(37));
        assert!((37.0..39.0).contains(&distance));
        v.speed = 2.;
        assert_eq!(w.conflict_stop_distance(&v, &occupied, false).1, None);
    }

    #[test]
    fn a_yielding_driver_stays_clear_of_the_tail_on_a_curved_merge() {
        let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
        for (i, x, y, hdg, len, geometry) in [
            (0, -36., 1.75, 0., 36., "<line/>"),
            (
                1,
                -12.75,
                -11.,
                std::f64::consts::FRAC_PI_2,
                12.75 * std::f64::consts::FRAC_PI_2,
                r#"<arc curvature="-0.0784313725490196"/>"#,
            ),
            (2, 0., 1.75, 0., 90., "<line/>"),
        ] {
            xml.push_str(&format!(r#"<road id="{i}" length="{len}" junction="-1">
              <planView><geometry s="0" x="{x}" y="{y}" hdg="{hdg}" length="{len}">{geometry}</geometry></planView>
              <lanes><laneSection s="0"><right><lane id="-1" type="driving">
              <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
              </lane></right></laneSection></lanes></road>"#));
        }
        xml.push_str("</OpenDRIVE>");
        let mut net = RoadNetwork::from_xodr(&crate::parse_xodr(&xml).unwrap(), 1.).unwrap();
        for i in 0..2 {
            net.driving_lanes[i].successors.push(2);
            net.driving_lanes[i].is_junction_lane = true;
            net.driving_lanes[2].predecessors.push(i);
        }
        let mut w = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 1,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                traffic_model: TrafficModelPreset::MovaraNative,
                ..Default::default()
            },
            124,
        )
        .unwrap();
        let mut car = w.vehicles()[0].clone();
        car.lane_index = 0;
        car.id += 1;
        car.s_along_lane = 19.;
        let occupied = [vec![], vec![(w.vehicles()[0].id, 10., 3.)], vec![]];
        let (short, id) = w.conflict_stop_distance(&car, &occupied, false);
        assert!(id.is_some());
        w.traffic.vehicles[0].vehicle_model = Some(crate::VehicleModel::HigerA10);
        let (long, id) = w.conflict_stop_distance(&car, &occupied, false);
        let gap = w.traffic_model_params().min_gap_m;
        assert!(
            id.is_some() && long + 2.9 + gap < short,
            "{long} vs {short}"
        );
    }

    #[test]
    fn long_vehicle_keeps_priority_only_after_its_nose_reaches_the_crossing() {
        let (w, mut v) = crossing(83.3, false);
        v.vehicle_model = Some(crate::VehicleModel::HigerA10);
        v.speed = 4.;
        let mut occupied = [vec![], vec![], vec![(37, 19., 3.8)]];
        v.s_along_lane = 74.;
        assert_eq!(w.conflict_stop_distance(&v, &occupied, false).1, Some(37));
        v.s_along_lane = 79.;
        assert_eq!(w.conflict_stop_distance(&v, &occupied, false).1, None);
        // The competing vehicle is also now physically in the crossing.
        occupied[2][0].1 = 28.;
        assert_eq!(w.conflict_stop_distance(&v, &occupied, false).1, Some(37));
    }
}
