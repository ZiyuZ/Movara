use super::{CHANGE_COST_S, DirectedLane, LanePermissions, RoadNetwork, Vehicle, change_segment};
use std::collections::BTreeMap;

// Traffic costs are read from the same pre-step snapshot by all drivers.
// A red light with a short queue should not redirect an entire stream.
#[derive(Default)]
pub(in crate::simulation) struct Delays(pub(super) BTreeMap<usize, Vec<(f64, f64)>>);
impl Delays {
    pub(in crate::simulation) fn observe(cars: &[Vehicle]) -> Self {
        let mut delays = Self::default();
        for c in cars.iter().filter(|c| c.speed < 2.0) {
            let excess = (c.stopped_s.max(c.queue_time_s) - 12.).clamp(0., 48.);
            if excess > 0. {
                delays
                    .0
                    .entry(c.lane_index)
                    .or_default()
                    .push((c.s_along_lane, excess));
            }
        }
        delays
    }
    fn queue(&self, index: usize, start: f64, end: f64) -> Option<(f64, f64)> {
        let mut tail = end;
        let mut longest = 0_f64;
        let mut count = 0;
        for &(station, seconds) in self.0.get(&index)? {
            if station >= start && station <= end {
                tail = tail.min(station);
                longest = longest.max(seconds);
                count += 1;
            }
        }
        (count > 0).then(|| (tail, (longest + f64::from(count - 1) * 2.).min(120.)))
    }

    fn free_time(lane: &DirectedLane, start: f64, end: f64) -> f64 {
        let mut at = start;
        let mut speed = lane.speed_limit_at(start);
        let mut total = 0.;
        for &(station, limit) in &lane.speed_changes {
            if station < start || station >= end {
                continue;
            }
            total += (station - at) / speed;
            speed = limit;
            at = station;
        }
        total + (end - at) / speed
    }

    pub(super) fn arrival(&self, lane: &DirectedLane, start: f64, end: f64, elapsed: f64) -> f64 {
        // Omit the driver's own stationary sample at the origin. Queue
        // discharge happens during the approach, including on long lanes.
        let first = if elapsed == 0. {
            start.next_up()
        } else {
            start
        };
        let free = elapsed + Self::free_time(lane, start, end);
        let Some((tail, clear_at)) = self.queue(lane.index, first, end) else {
            return free;
        };
        // FIFO: a later entrance cannot produce an earlier absolute arrival.
        free.max(clear_at + Self::free_time(lane, tail, end))
    }

    pub(super) fn change_arrival(
        &self,
        source: &DirectedLane,
        target: &DirectedLane,
        start: f64,
        end: f64,
        arrival: f64,
        elapsed: f64,
    ) -> f64 {
        let time = self.arrival(source, start, end, elapsed);
        if !self.0.contains_key(&target.index) {
            return time + CHANGE_COST_S;
        }
        let launch = source.parallel_station(
            target,
            end - super::super::lane_permissions::MIN_CHANGE_ROOM_M,
        );
        // Both queues can advance during the same wait. The slower side
        // determines when the swept gap is available.
        let Some((tail, clear_at)) = self.queue(target.index, launch, arrival.next_down()) else {
            return time + CHANGE_COST_S;
        };
        let at = target.parallel_station(source, tail).clamp(start, end);
        time.max(clear_at + Self::free_time(source, at, end)) + CHANGE_COST_S
    }

    pub(super) fn cost(
        &self,
        net: &RoadNetwork,
        permissions: &LanePermissions,
        path: &[usize],
        mut station: f64,
    ) -> f64 {
        let mut total = 0.;
        for (i, &index) in path.iter().enumerate() {
            let lane = &net.driving_lanes[index];
            if let Some(&next) = path.get(i + 1)
                && let Some((end, arrival, _)) =
                    change_segment(net, permissions, index, next, station)
            {
                total = self.change_arrival(
                    lane,
                    &net.driving_lanes[next],
                    station,
                    end,
                    arrival,
                    total,
                );
                station = arrival;
            } else {
                total = self.arrival(lane, station, lane.length, total);
                station = 0.;
            }
        }
        total
    }
}
