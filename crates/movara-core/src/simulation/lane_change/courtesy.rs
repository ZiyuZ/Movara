//! Low-speed cooperation from the point of view of the receiving driver.
use super::*;
use crate::simulation::{StopReason, native::Frame};

#[derive(Clone, Copy, Debug)]
pub(in crate::simulation) struct MergeRequest {
    vehicle: u64,
    target: usize,
    station: f64,
    length: f64,
}

impl World {
    /// The two heads of opposing queues may both be out of spare room
    /// before a solid line. Only the car already ahead may go first, and
    /// only when the other driver is visibly requesting the reverse shift.
    /// Retain the observed body for the swept-envelope test at launch.
    pub(super) fn yielding_neighbour(
        &self,
        car: &Vehicle,
        target: usize,
        behind: Option<Occupant>,
        frame: &Frame,
    ) -> Option<super::super::lateral::Body> {
        if car.stopped_s < STOPPED_S || car.speed > 0.01 {
            return None;
        }
        let (id, _, speed) = behind?;
        if speed > 0.01 || frame.remembered.contains_key(&id) {
            return None;
        }
        let r = frame
            .merge_requests
            .iter()
            .find(|r| r.target == car.lane_index && r.vehicle == id)?;
        let lead = car.s_along_lane - r.station;
        let length = car.dimensions(self.config).0;
        if lead < MERGE_BUFFER_M || lead + 0.5 * (length - r.length) < MERGE_BUFFER_M {
            return None;
        }
        self.merge_request(car, target)?;
        frame
            .nearby
            .iter()
            .find(|b| b.id == id && b.speed <= 0.01)
            .copied()
    }

    /// Two vehicles can have different lane-change deadlines (a curb
    /// call and a multi-lane turn) but the same waiting point. When the
    /// driver alongside is signalling for our lane, open a gap ahead
    /// inside our own lane. The launch limit and acceptance tests still
    /// apply. A non-signalling queue is not a request to exchange lanes.
    pub(super) fn exchange_space(
        &self,
        car: &Vehicle,
        frame: &Frame,
        traffic: &[Occupant],
    ) -> Option<f64> {
        if car.speed > 2. || self.scenario.event_time - frame.time? > MAX_VIEW_AGE_S {
            return None;
        }
        let length = car.dimensions(self.config).0;
        let gap = self.traffic_model_params().min_gap_m;
        frame
            .merge_requests
            .iter()
            .filter_map(|r| {
                if r.target != car.lane_index
                    || !traffic.iter().any(|&(other, _, _)| other == r.vehicle)
                {
                    return None;
                }
                let room = (r.length + length) * 0.5 + gap + MERGE_BUFFER_M;
                let behind = car.s_along_lane - r.station;
                // Match front bumpers when the two bodies differ in
                // length. A bus with its centre behind the neighbouring
                // car may already lead it by several metres at the nose.
                let front = behind + (length - r.length) * 0.5;
                (front >= -0.5 && behind < room).then_some(r.station + room)
            })
            .max_by(f64::total_cmp)
    }

    // Signal only at a blocked launch point. An upstream queue or a future
    // turn in the itinerary alone is not an observable request to merge.
    pub(in crate::simulation) fn merge_request(
        &self,
        car: &Vehicle,
        target: usize,
    ) -> Option<MergeRequest> {
        if car.stopped_s < 1.
            || car.lane_change.is_some()
            || car.lateral.is_some()
            || car.accident.is_some()
            || car.lane_change_cooldown_s > 0.
            || car.planned_change(&self.map.network) != Some(target)
        {
            return None;
        }
        let step = car.longitudinal_step.as_ref()?;
        if step.stop_reason != Some(StopReason::LaneChange) || step.stop_distance_m? > 0.6 {
            return None;
        }
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let timing = self.change_timing(car, target);
        if !self.may_change_lane(car, target, timing) {
            return None;
        }
        Some(MergeRequest {
            vehicle: car.id,
            target,
            station: lane
                .parallel_station(&self.map.network.driving_lanes[target], car.s_along_lane),
            length: car.dimensions(self.config).0,
        })
    }

    pub(in crate::simulation) fn courtesy_stop(
        &self,
        car: &Vehicle,
        frame: &Frame,
        brakes: crate::simulation::BrakeConfig,
        braking: f64,
        gap: f64,
    ) -> Option<(f64, u64)> {
        if frame.merge_requests.is_empty()
            || car.speed > 4.
            || car.lane_change.is_some()
            || car.lateral.is_some()
            || car.planned_change(&self.map.network).is_some()
            || self.scenario.event_time - frame.time? > MAX_VIEW_AGE_S
        {
            return None;
        }
        // The arriving vehicle is still moving. Allow for reaction, grip
        // and pressure rise before promising a gap. A stale observation
        // cannot shorten the effective reaction time.
        let age = self.scenario.event_time - frame.time?;
        let reaction = age.max(car.driver_profile.reaction_delay_s);
        let friction = self.effective_friction_at(car.pose.position);
        let stopping = brakes.service_distance(friction, car.speed, car.brake_fraction, braking)?;
        let braking_distance = stopping + car.speed * reaction;
        let length = car.dimensions(self.config).0;
        frame
            .merge_requests
            .iter()
            .filter_map(|r| {
                if r.target != car.lane_index {
                    return None;
                }
                let ahead = r.station - car.s_along_lane;
                let space = (r.length + length) * 0.5 + gap;
                // Leave some tolerance for the joining driver's sampled rear
                // gap. A car already alongside keeps going; the next can yield.
                let room = ahead - space - MERGE_BUFFER_M;
                (room >= braking_distance - 1e-6 && room <= 2. * space)
                    .then_some((room.max(0.), r.vehicle))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiving_driver_needs_a_fresh_request_and_room_to_build_pressure() {
        let (world, lane) = crate::simulation::two_lane_test_world();
        let mut car = world.vehicles()[0].clone();
        car.lane_index = lane;
        car.speed = 3.;
        car.lane_change = None;
        car.lateral = None;
        car.driver_profile.reaction_delay_s = 0.;
        car.s_along_lane = 10.;
        car.pose = world.network().sample_lane_pose(lane, 10.).unwrap();
        let length = car.dimensions(world.config).0;
        let offer = |age, room, rise| {
            let mut frame = Frame::default();
            frame.time = Some(world.scenario.event_time - age);
            frame.merge_requests.push(MergeRequest {
                target: lane,
                vehicle: 37,
                length,
                station: car.s_along_lane + length + 2. + MERGE_BUFFER_M + room,
            });
            let brakes = crate::simulation::BrakeConfig {
                brake_response_time_s: rise,
                ..Default::default()
            };
            world.courtesy_stop(&car, &frame, brakes, 2., 2.)
        };
        assert!(offer(0., 2.35, 0.).is_some());
        assert!(offer(0., 2.35, 1.).is_none());
        assert!(offer(0., 4., 1.).is_some());
        assert!(offer(0.8, 4., 1.).is_none());
        assert!(offer(1.1, 8., 0.).is_none());
    }
}
