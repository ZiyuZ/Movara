//! Gaps in the target lane frame. Project only observed vehicles from
//! connected sections and keep the observation age in closing-distance tests.
use super::*;
impl Neighbors {
    // A follower midway through a merge can already be queued behind us
    // in *both* lanes. Its current leader is unchanged by our departure.
    // Requiring a second acceleration buffer in that case locks both cars
    // at their standstill spacing forever. Keep the actual bumper gap,
    // allowing for slightly different stationing on parallel curves.
    pub(super) fn shared_queue(
        &self,
        source: &Self,
        frame: &crate::simulation::native::Frame,
        car: &Vehicle,
        (lane, target): (&DirectedLane, &DirectedLane),
        length: f64,
        gap: f64,
    ) -> bool {
        let (Some((id, pos, v)), Some((other, here, _))) = (self.behind, source.behind) else {
            return false;
        };
        if id != other
            || car.stopped_s < 1.
            || v > 0.01
            || car.speed > 0.01
            || frame.remembered.contains_key(&id)
        {
            return false;
        }
        let Some(follower) = frame.observed_length(id) else {
            return false;
        };
        let body = 0.5 * (length + follower);
        let s = car.s_along_lane;
        s - here >= body + gap - 0.01
            && lane.parallel_station(target, s) - pos >= shared_spacing(lane, target, s, body, gap)
    }

    pub(super) fn observed_gap_safe(
        &self,
        target: &DirectedLane,
        vehicle: &Vehicle,
        frame: &crate::simulation::native::Frame,
        world: &World,
        horizon: f64,
        queued: bool,
    ) -> bool {
        let Some(time) = frame.time else {
            return false;
        };
        let age = world.scenario.event_time - time;
        if age > MAX_VIEW_AGE_S + 1e-9 {
            return false;
        }
        let length = vehicle.dimensions(world.config).0;
        let Some(view) = frame.lane_views.iter().find(|v| v.lane == target.index) else {
            return false;
        };
        let s = world.map.network.driving_lanes[vehicle.lane_index]
            .parallel_station(target, vehicle.s_along_lane);
        let speed = vehicle.speed;
        // Outside the observed interval assume a stopped leader and a follower
        // at the lane limit. A detected neighbor can itself end the sightline.
        let params = driver_parameters(world.traffic_model_params(), vehicle.driver_profile);
        let margin = length + params.min_gap_m;
        let mut front = s + margin + speed * horizon;
        let mut rear = s
            - margin
            - rear_lookback(
                target.speed_limit_at(s),
                speed,
                age,
                horizon,
                params.time_headway_s,
            );
        // Gaps use the projected positions now. Visibility was measured at
        // frame.time, so clip its required interval to each sampled bumper.
        // Using a projected bumper would require seeing through the leader
        // and would skip blind space in front of an approaching follower.
        let spacing = |id| {
            let half = 0.5 * frame.observed_length(id).unwrap_or(length);
            (half + 0.5 * length + params.min_gap_m, half + PROBE_STEP_M)
        };
        if let Some((id, position, v)) = self.ahead {
            let (margin, edge) = spacing(id);
            let dv = (9.81 * age).min(v);
            if frame.remembered.contains_key(&id)
                || position - s < margin + dv * age + (speed - v + dv).max(0.) * horizon
                // Do not start a shift into the tail of a stopped queue if
                // there is no room for the car to straighten. A diagonal
                // body here obscures both rear-view mirrors of the leader.
                || (v < 0.5 && position - s < margin + MIN_SWEEP_M)
            {
                return false;
            }
            let sampled_station = position - v * age;
            front = front.min(sampled_station - edge);
        }
        if let Some((id, position, v)) = self.behind {
            let (margin, edge) = spacing(id);
            let dv = params.max_accel * age;
            if frame.remembered.contains_key(&id)
                || (!queued
                    && s - position < margin + 0.5 * dv * age + (v + dv - speed).max(0.) * horizon)
            {
                return false;
            }
            let sampled_station = position - v * age;
            rear = rear.max(sampled_station + edge);
        }
        if target.predecessors.is_empty() {
            rear = rear.max(0.);
        }
        if vehicle.planned_change(&world.map.network) == Some(target.index) {
            // The longitudinal controller keeps the vehicle inside both
            // lane ends until the lane change has physically completed.
            front = front.min(target.length);
        }
        view.covers(rear, front)
    }

    pub(in crate::simulation) fn at(lane: &[Occupant], vehicle_id: u64, at: f64) -> Self {
        let mut neighbors = Self::default();
        for &(id, station, speed) in lane {
            if id == vehicle_id {
                continue;
            }
            let other = (id, station, speed);
            if station >= at {
                if neighbors
                    .ahead
                    .is_none_or(|(_, nearest, _)| station < nearest)
                {
                    neighbors.ahead = Some(other);
                }
            } else if neighbors
                .behind
                .is_none_or(|(_, nearest, _)| station > nearest)
            {
                neighbors.behind = Some(other);
            }
        }
        neighbors
    }

    // A change reserves the adjacent lane immediately. A compiled cut can
    // put its nearest follower just upstream of station zero. Keep the gap in
    // the target lane's coordinates and use the same observed occupants.
    pub(super) fn target_gap(
        target: &DirectedLane,
        network: &RoadNetwork,
        occupants: &LaneOccupants,
        vehicle: &Vehicle,
        at: f64,
        frame: Option<&crate::simulation::native::Frame>,
        horizon: f64,
    ) -> Self {
        let vehicle_id = vehicle.id;
        let mut gap = Self::at(&occupants[target.index], vehicle_id, at);
        // A fast follower may arrive from well beyond the conventional 60 m
        // search in the time a slow bus needs to complete its sweep. Use the
        // same interval sampled by the driver's shoulder check.
        let upstream_range = frame.map_or(60. - at, |f| {
            f.lane_views
                .iter()
                .find(|v| v.lane == target.index)
                .map_or(0., |v| -v.rear)
        });
        if !target.predecessors.is_empty() && gap.behind.is_none() && upstream_range > 0. {
            for (upstream, offset) in approaches(network, target, upstream_range) {
                if let Some((id, s, v)) =
                    Self::at(&occupants[upstream.index], vehicle_id, f64::INFINITY).behind
                    && gap
                        .behind
                        .is_none_or(|(_, previous, _)| s - offset > previous)
                {
                    gap.behind = Some((id, s - offset, v));
                }
            }
        }
        if frame.is_some() && gap.ahead.is_none() {
            // The queue downstream of a seam can occupy the runout of a
            // mandatory merge. Follow the selected exit or a unique link.
            // Never treat a car waiting on the other fork as this leader.
            let path = vehicle
                .motor_trip()
                .map(|trip| trip.remaining())
                .unwrap_or_default();
            let mut section = target;
            let mut prior = vehicle.approach;
            let mut offset = target.length;
            let range = at + (vehicle.speed * horizon).max(MIN_SWEEP_M) + TARGET_ROOM_M;
            for hop in 1..=network.driving_lanes.len() {
                if offset >= range {
                    break;
                }
                let planned = (path.get(hop) == Some(&section.index))
                    .then(|| path.get(hop + 1).copied())
                    .flatten();
                let Some(next) = network.preview_successor(section, prior, planned) else {
                    break;
                };
                if next == target.index || next == vehicle.lane_index {
                    break;
                }
                prior = network.next_approach(prior, section.index, next);
                section = &network.driving_lanes[next];
                if let Some((id, station, speed)) =
                    Self::at(&occupants[next], vehicle_id, f64::NEG_INFINITY).ahead
                    && offset + station <= range
                {
                    gap.ahead = Some((id, offset + station, speed));
                    break;
                }
                offset += section.length;
            }
        }
        gap
    }

    pub(in crate::simulation) fn leader(&self, station: f64, cruise: f64) -> (f64, f64) {
        self.ahead.map_or((f64::INFINITY, cruise), |(_, s, speed)| {
            (s - station, speed)
        })
    }
}
