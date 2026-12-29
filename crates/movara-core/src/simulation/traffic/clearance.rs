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

// A sensor query uses only the frame seen by that driver. Arbitration
// has the actual occupancy snapshot and can reserve discharge space for
// the back of a queue while it is still decelerating.
#[derive(Clone, Copy, PartialEq)]
enum Check {
    Observed,
    Reservation,
}

fn queue_rear(rear: f64, speed: f64, braking: Option<f64>) -> Option<f64> {
    if speed < 1.5 {
        return Some(rear);
    }
    // Free-moving traffic does not form a queue solely by being nearby.
    // Estimate the rear position if the current braking rate continues.
    braking
        .filter(|b| *b > 0.)
        .map(|b| rear + speed.powi(2) / (2. * b))
}

impl World {
    pub(super) fn junction_exit(
        &self,
        car: &Vehicle,
        entrance: usize,
        occupants: &LaneOccupants,
    ) -> Exit {
        self.check_exit(car, car.lane_index, entrance, occupants, Check::Observed)
    }

    pub(super) fn admission_exit(
        &self,
        car: &Vehicle,
        approach_lane: usize,
        entrance: usize,
        occupants: &LaneOccupants,
    ) -> Exit {
        self.check_exit(car, approach_lane, entrance, occupants, Check::Reservation)
    }

    fn check_exit(
        &self,
        car: &Vehicle,
        approach_lane: usize,
        entrance: usize,
        occupants: &LaneOccupants,
        check: Check,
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
        let forecast =
            check == Check::Reservation && self.traffic_model() == TrafficModelPreset::MovaraNative;
        let blocked = |index: usize, offset: f64, required: f64| {
            occupants[index]
                .iter()
                .filter(|&&(id, _, v)| id != car.id && (forecast || v < 1.5))
                .filter_map(|&(id, s, speed)| {
                    let other = self.vehicle_by_id(id);
                    let length =
                        other.map_or(self.config.vehicle_length, |v| v.dimensions(self.config).0);
                    let rear = offset + s - 0.5 * length;
                    if rear >= required {
                        return None;
                    }
                    let braking = other
                        .filter(|v| forecast && v.brake_light && !v.is_cyclist())
                        .map(|v| {
                            let (sin, cos) = v.pose.yaw.sin_cos();
                            let a = v.realized_acceleration;
                            // A light tap of the brakes need not form a queue.
                            // Use longitudinal slowing, not lateral acceleration
                            // while turning or the driver's maximum deceleration.
                            (-a.x * cos - a.y * sin).min(self.apparent_decel(v))
                        });
                    let end = queue_rear(rear, speed, braking)?;
                    (end < required).then_some((id, end))
                })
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

#[cfg(test)]
mod tests {
    use super::queue_rear;

    #[test]
    fn a_slowing_tail_can_already_fill_the_exit() {
        // The rear is 5 m past the exit. Two vehicles require 13 m.
        assert_eq!(queue_rear(5., 4., Some(2.)), Some(9.));
        assert!(queue_rear(5., 4., Some(0.25)).unwrap() > 13.);
        assert!(queue_rear(5., 4., None).is_none());
        assert!(queue_rear(5., 4., Some(-1.)).is_none());
        assert_eq!(queue_rear(5., 1., None), Some(5.));
    }
}
