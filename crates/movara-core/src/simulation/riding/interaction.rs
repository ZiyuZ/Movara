//! Local interactions use the previous time slice. A companion never grants
//! priority over conflicting traffic or removes an ordinary following constraint.
use super::{
    CoreError, DirectedLane, MAX_EXTENSION, Obstacle, Rider, Vehicle, WIDTH, World, limit,
};

use crate::simulation::traffic::{LaneOccupants, Occupant};
use std::collections::BTreeMap;

const PACE_DIFFERENCE: f64 = 1.65;
const MIN_HALF_SPACING: f64 = (WIDTH + 0.24) / 2.;
pub(super) const HALF_SPACING: f64 = 0.64;

impl World {
    /// On a sparse network companions may arrive together, rather than
    /// depending on a chance encounter further along the trip.
    pub(in crate::simulation) fn departing_pair(
        &self,
        first: &Vehicle,
        lane: &DirectedLane,
    ) -> Result<Option<[Vehicle; 2]>, CoreError> {
        let Some(a) = first.rider.filter(|r| r.social) else {
            return Ok(None);
        };
        let policy = self.config.cycling_policy;
        let s = first.s_along_lane;
        let offset = (limit(lane, s) * policy.lateral_freedom).min(HALF_SPACING);
        if !lane.bicycle_only || s < 4. || lane.length - s <= 10. || offset < MIN_HALF_SPACING {
            return Ok(None);
        }
        let b = Rider::new(
            self.traffic.dawdle_seed,
            first.id + 1,
            policy,
            Some(lane),
            s,
        );
        if !b.social
            || (a.snapshot.desired_speed_mps - b.snapshot.desired_speed_mps).abs() > PACE_DIFFERENCE
        {
            return Ok(None);
        }
        let member = |id, peer, mut r: Rider, side| -> Result<Vehicle, CoreError> {
            let mut v = first.clone();
            v.id = id;
            r.goal = side;
            r.snapshot.offset_m = side;
            r.snapshot.companion_id = Some(peer);
            v.rider = Some(r);
            v.pose = v.lane_pose(self.network(), lane.index, s)?;
            Ok(v)
        };
        Ok(Some([
            member(first.id, first.id + 1, a, -offset)?,
            member(first.id + 1, first.id, b, offset)?,
        ]))
    }

    pub(in crate::simulation) fn riding_pairs(
        &self,
        occupants: &LaneOccupants,
    ) -> BTreeMap<u64, u64> {
        let mut pairs = BTreeMap::new();
        let freedom = self.config.cycling_policy.lateral_freedom;
        if self.traffic.cyclists.len() < 2
            || self.config.cycling_policy.companionship == 0.
            || freedom == 0.
        {
            return pairs;
        }
        let eligible = |v: &Vehicle| {
            let lane = &self.network().driving_lanes[v.lane_index];
            lane.bicycle_only
                && !lane.is_junction_lane
                && v.accident.is_none()
                && v.rider.is_some_and(|r| r.social)
                && v.s_along_lane >= 4.
                && lane.length - v.s_along_lane > 10.
                && limit(lane, v.s_along_lane) * freedom >= MIN_HALF_SPACING
        };
        // Keep mutual choices before finding new companions. Restrict matches
        // to neighbours in longitudinal order so pairs cannot interleave.
        for keep in [true, false] {
            for pair in occupants.iter().flat_map(|row| row.windows(2)) {
                let [(lead, at, lead_speed), (id, s, speed)] = [pair[0], pair[1]];
                let distance = at - s;
                if distance > 9. || pairs.contains_key(&lead) || pairs.contains_key(&id) {
                    continue;
                }
                let (Some(v), Some(peer)) = (self.vehicle_by_id(lead), self.vehicle_by_id(id))
                else {
                    continue;
                };
                let (Some(a), Some(b)) = (v.rider, peer.rider) else {
                    continue;
                };
                if !eligible(v) || !eligible(peer) {
                    continue;
                }
                let retained =
                    a.snapshot.companion_id == Some(id) && b.snapshot.companion_id == Some(v.id);
                if keep != retained
                    || (!keep
                        && (distance > 5.5
                            || speed.min(lead_speed) < 1.
                            || (a.snapshot.desired_speed_mps - b.snapshot.desired_speed_mps).abs()
                                > PACE_DIFFERENCE))
                {
                    continue;
                }
                pairs.insert(v.id, id);
                pairs.insert(id, v.id);
            }
        }
        pairs
    }

    /// Check the full stretch including the return, not just the point of departure.
    pub(super) fn borrowing_space(
        &self,
        car: &Vehicle,
        front: &Obstacle,
        occupants: &LaneOccupants,
    ) -> f64 {
        let network = self.network();
        let lane = &network.driving_lanes[car.lane_index];
        let Some(i) = lane.left_adjacent_lane else {
            return 0.;
        };
        let adjacent = &network.driving_lanes[i];
        let s = car.s_along_lane;
        let at = lane.parallel_station(adjacent, s);
        let travel = front.station + front.length + 12.;
        let end = lane.parallel_station(adjacent, s + travel);
        if s + travel >= lane.length
            || adjacent.bicycle_only
            || adjacent.is_junction_lane
            || !adjacent.can_traverse_interval(at, end, true)
            || !self.map.lane_permissions.allows(lane, i, s, travel)
            || !self
                .map
                .lane_permissions
                .allows(adjacent, lane.index, at, end - at)
        {
            return 0.;
        }
        let willing = car.rider.is_some_and(|r| r.borrow);
        let filter_queue = willing && front.motor && front.speed < 1.;
        let mut extension = if willing { MAX_EXTENSION } else { 0.38 };
        // Project a rear driver's reaction and the distance needed to match
        // the bicycle's pace. A close pass already in progress takes priority.
        for &(id, x, speed) in &occupants[i] {
            if id == car.id {
                continue;
            }
            let other = self.vehicle_by_id(id);
            let other_len =
                other.map_or(self.config.vehicle_length, |v| v.dimensions(self.config).0);
            let bodies = 0.5 * (other_len + super::LENGTH);
            let closing = (speed - car.speed).max(0.);
            let rear = if speed < 0.25 && car.rider.is_some_and(|r| r.snapshot.borrowing) {
                // A follower already yielding behind the bicycle must not
                // prevent it from finishing the pass and clearing the lane.
                0.8 + speed
            } else if willing {
                2. + 1.25 * speed + closing * closing / 4.
            } else {
                6. + 3. * speed
            };
            if x + bodies + rear <= at || x - bodies >= end + 2. {
                continue;
            }
            // Two stationary queues can leave a continuous gap along the
            // divider. Keep 30 cm clear of every car on the inside lane.
            if filter_queue
                && speed.abs() < 0.15
                && let Some(v) = other
                && !v.is_cyclist()
                && v.lane_index == i
                && v.lane_change.is_none()
                && v.lateral.is_none()
                && v.accident.is_none()
            {
                let half_width = v.dimensions(self.config).1 * 0.5;
                let gap = limit(adjacent, x) + WIDTH * 0.5 + 0.08 - half_width;
                extension = extension.min(0.42).min((gap - 0.30).max(0.));
                continue;
            }
            return 0.;
        }
        // An external pose can be outside its assigned lane.
        if let Some(ego) = self.external_ego() {
            let a = car.pose.position;
            let b = ego.pose.position;
            if (a.x - b.x).hypot(a.y - b.y) < travel + 5. + 3. * ego.speed.abs() {
                return 0.;
            }
        }
        let spare = limit(adjacent, at).min(limit(adjacent, end)) + WIDTH * 0.5 + 0.08
            - self.config.vehicle_width * 0.5;
        (spare - 0.18).clamp(0., extension)
    }

    /// A driver sees the bicycle's position and lateral heading, never its
    /// private target. Native drivers retain this cue in the delayed sensor frame.
    pub(in crate::simulation) fn rider_encroachment(
        &self,
        v: &Vehicle,
    ) -> Option<(usize, Occupant)> {
        let rider = v.rider?;
        let lane = &self.network().driving_lanes[v.lane_index];
        let next = lane.left_adjacent_lane?;
        let margin = limit(lane, v.s_along_lane) + 0.08 - rider.snapshot.offset_m;
        if margin > 0. && (rider.slope < 0.06 || margin > (v.speed * rider.slope).min(0.8)) {
            return None;
        }
        let s = lane.parallel_station(&self.network().driving_lanes[next], v.s_along_lane);
        Some((next, (v.id, s, v.speed)))
    }
}
