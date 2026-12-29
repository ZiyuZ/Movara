//! Route distance for longitudinal perception, steering and advance speed
//! planning. A planned lane change is a valid forecast of the later road,
//! never a longitudinal shortcut for a sensor ray or a physical vehicle.
use super::{DirectedLane, RoadNetwork, Vehicle, World};
use crate::network::lane_permissions::MergeWindow;

#[derive(Clone, Copy, PartialEq)]
enum Forecast {
    Connected,
    Speed,
}

impl RoadNetwork {
    /// Never replace a selected but prohibited turn with a different one.
    /// At an unplanned fork the observer cannot know which exit to follow.
    pub(super) fn preview_successor(
        &self,
        lane: &DirectedLane,
        approach: Option<usize>,
        selected: Option<usize>,
    ) -> Option<usize> {
        let mut options = self.motor_successors_from(lane, approach);
        match selected {
            Some(next) => options.find(|&candidate| candidate == next),
            None => options.next().filter(|_| options.next().is_none()),
        }
    }
}

impl World {
    /// Lane, first station used, and distance from the car to that station.
    pub(super) fn driving_sections<'a>(
        &'a self,
        car: &'a Vehicle,
        horizon: f64,
    ) -> impl Iterator<Item = (&'a DirectedLane, f64, f64)> + 'a {
        self.preview_sections(car, horizon, Forecast::Connected)
    }

    pub(super) fn speed_sections<'a>(
        &'a self,
        car: &'a Vehicle,
        horizon: f64,
    ) -> impl Iterator<Item = (&'a DirectedLane, f64, f64)> + 'a {
        self.preview_sections(car, horizon, Forecast::Speed)
    }

    fn preview_sections<'a>(
        &'a self,
        car: &'a Vehicle,
        horizon: f64,
        forecast: Forecast,
    ) -> impl Iterator<Item = (&'a DirectedLane, f64, f64)> + 'a {
        let net = self.network();
        let path = car.motor_trip().map(|t| t.remaining()).unwrap_or_default();
        let mut lane = &net.driving_lanes[car.lane_index];
        let mut from = car.s_along_lane;
        let mut approach = car.approach;
        let mut offset = 0.;
        // Use the physical horizon across imported short links. Limit a
        // degenerate or cyclic chain to one network traversal or the trip.
        (0..net.driving_lanes.len().max(path.len()))
            .map_while(move |hop| {
                if hop == 0 {
                    return Some((lane, from, offset));
                }
                let selected = if path.get(hop - 1) == Some(&lane.index) {
                    path.get(hop).copied()
                } else if hop == 1 {
                    car.planned_successor
                } else {
                    None
                };
                if let Some(target) = selected
                    && (lane.left_adjacent_lane == Some(target)
                        || lane.right_adjacent_lane == Some(target))
                {
                    if forecast != Forecast::Speed
                        || car.merge_target().is_some_and(|(at, _)| at == lane.index)
                    {
                        return None;
                    }
                    // Project a committed sweep, or reserve the minimum legal
                    // opening on the planned route. A missed solid-line opening
                    // is not a reason to brake for an unreachable exit.
                    let (travel, arrival) =
                        if let Some(change) = car.lane_change.filter(|_| hop == 1) {
                            if change.target_lane != target {
                                return None;
                            }
                            let travel = change.sweep() * (1. - change.progress);
                            (travel, change.target_station(net, from + travel))
                        } else {
                            let window = self
                                .map
                                .lane_permissions
                                .openings(lane.index, target)
                                .find(|w| from <= w.last_start)?;
                            let travel =
                                (window.first_start - from).max(0.) + MergeWindow::MIN_TRAVEL_M;
                            (travel, window.arrival(net, lane.index, from)?)
                        };
                    offset += travel;
                    lane = &net.driving_lanes[target];
                    from = arrival;
                    if from > lane.length + 1e-6 {
                        return None;
                    }
                } else {
                    offset += (lane.length - from).max(0.);
                    if offset >= horizon {
                        return None;
                    }
                    let next = net.preview_successor(lane, approach, selected)?;
                    approach = net.next_approach(approach, lane.index, next);
                    lane = &net.driving_lanes[next];
                    from = 0.;
                }
                (offset < horizon).then_some((lane, from, offset))
            })
            .fuse()
    }
}
