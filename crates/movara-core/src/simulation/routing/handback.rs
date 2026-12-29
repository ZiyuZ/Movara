//! Resume an assigned motor trip without moving a manual driver onto a different lane.
use super::{Arc, CURB_TOLERANCE_M, Delays, MotorTrip, RoadNetwork, Vehicle, World};

impl MotorTrip {
    pub(in crate::simulation) fn follow_manual(trip: &mut Arc<Self>, lane: usize) {
        // Track successive visits while the driver is in control. Do not guess
        // that touching a parallel lane completed a later lap of a circuit.
        if trip.next() == Some(lane) {
            Arc::make_mut(trip).cursor += 1;
        }
    }

    pub(in crate::simulation) fn manual_call(
        trip: &mut Arc<Self>,
        net: &RoadNetwork,
        car: &Vehicle,
    ) {
        if let Some((i, _)) = trip
            .calls
            .iter()
            .enumerate()
            .skip(trip.served)
            .find(|(_, call)| {
                call.seconds > 0.
                    && call.lane == car.lane_index
                    && call.first_cursor <= trip.cursor
                    && net
                        .sample_lane_pose(call.lane, call.station)
                        .is_ok_and(|bay| {
                            crate::simulation::pedestrians::pickup::at_bay(bay, car.pose)
                        })
            })
        {
            Arc::make_mut(trip).served = i + 1;
        }
    }

    fn advance_to(&mut self, cursor: usize, station: f64) {
        self.cursor = cursor;
        while let Some(call) = self.calls.get(self.served) {
            let passed = if call.seconds > 0. {
                station > call.station + CURB_TOLERANCE_M
            } else {
                station >= call.station
            };
            if call.visit > cursor || (call.visit == cursor && !passed) {
                break;
            }
            self.served += 1;
        }
    }

    fn splice(mut self, mut prefix: Vec<usize>, join: usize) -> Self {
        self.advance_to(join, 0.);
        let offset = prefix.len() - 1;
        prefix.extend_from_slice(&self.path[join + 1..]);
        let mut calls = self.calls[self.served..].to_vec();
        for call in &mut calls {
            call.visit = offset + (call.visit - join);
            call.first_cursor = prefix[..call.visit]
                .iter()
                .rposition(|&lane| lane == call.lane)
                .map_or(0, |index| index + 1);
        }
        self.calls = calls.into();
        self.served = 0;
        self.cursor = 0;
        self.path = prefix.into();
        self
    }
}

impl World {
    pub(in crate::simulation) fn resume_trip(
        &self,
        car: &Vehicle,
        saved: &MotorTrip,
    ) -> Option<MotorTrip> {
        let net = self.network();
        let permissions = &self.map.lane_permissions;
        let lane = &net.driving_lanes[car.lane_index];
        let mut trip = saved.clone();
        trip.pending = None;
        trip.pending_gain = 0.;
        trip.review_at = self.scenario.event_time + 15.;
        // Finish matching the driver's heading before attempting another lane change.
        let start = car.lateral.map_or(car.s_along_lane, |path| {
            path.effective_end().min(lane.length)
        });
        // Find a legal approach to the old suffix before its next required
        // stop. A missed turn may put that stop behind a one-way boundary.
        // Only then try the following leg, ending at the original exit.
        let mut first = trip.cursor;
        // The manual driver may already have crossed onto the lane used
        // *after* the next pickup. Keep that pickup if we can still change
        // back legally before its alignment point.
        if let Some(call) = trip.calls.get(trip.served)
            && call.visit + 1 == trip.cursor
            && permissions.openings(car.lane_index, call.lane).any(|w| {
                w.arrival(net, car.lane_index, start)
                    .is_some_and(|s| s <= call.align_at)
            })
        {
            first = call.visit;
        }
        for last in trip.calls[trip.served..]
            .iter()
            .map(|c| c.visit)
            .chain([trip.path.len() - 1])
        {
            if first > last {
                continue;
            }
            // Try a direct match within this leg only. Matching a later
            // occurrence first could silently consume an unserved stop.
            if let Some(i) = trip.path[first..=last]
                .iter()
                .position(|&id| id == car.lane_index)
            {
                let mut direct = trip.clone();
                direct.advance_to(first + i, car.s_along_lane);
                let stop = direct
                    .calls
                    .get(direct.served)
                    .map(|c| (c.lane, c.align_at));
                let feasible = direct.next().is_none_or(|to| {
                    net.motor_successors_from(lane, car.approach)
                        .any(|id| id == to)
                        || (permissions
                            .openings(car.lane_index, to)
                            .any(|w| w.arrival(net, car.lane_index, start).is_some())
                            && self.missed_launch(car, direct.remaining(), stop).is_none())
                });
                if feasible {
                    return Some(direct);
                }
            }
            let mut goals = Vec::new();
            for index in first..=last {
                let id = trip.path[index];
                let section = &net.driving_lanes[id];
                if section.is_junction_lane || id == car.lane_index {
                    continue;
                }
                let stop = trip.calls[trip.served..]
                    .iter()
                    .find(|c| c.visit >= index)
                    .map(|c| (c.lane, c.align_at));
                let end = if let Some((_, s)) = stop.filter(|&(target, _)| target == id) {
                    s
                } else if let Some(window) = permissions.deadline(net, &trip.path[index..], stop) {
                    window.last_start
                } else {
                    section.length
                };
                goals.push((id, end));
            }
            if !goals.is_empty() {
                for change in [true, false] {
                    let Some(route) = net
                        .search_routes(
                            (car.lane_index, car.approach),
                            start,
                            &goals,
                            &Delays::default(),
                            permissions,
                            |_| change,
                        )
                        .pop()
                    else {
                        break;
                    };
                    let join = first
                        + trip.path[first..=last]
                            .iter()
                            .position(|&id| id == route.exit)?;
                    let restored = trip.clone().splice(route.lanes, join);
                    let stop = restored.calls.first().map(|c| (c.lane, c.align_at));
                    if self
                        .missed_launch(car, restored.remaining(), stop)
                        .is_none()
                    {
                        return Some(restored);
                    }
                }
            }
            first = last + 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ControlMode::*,
        EntityId, Vec3,
        simulation::{RoutePolicy, two_lane_test_world},
    };

    fn fixture() -> (World, EntityId, usize, usize) {
        let (mut world, lane) = two_lane_test_world();
        world.traffic.vehicles.truncate(1);
        let side = world.network().driving_lanes[lane]
            .left_adjacent_lane
            .unwrap();
        let pose = world.network().sample_lane_pose(lane, 5.).unwrap();
        let car = &mut world.traffic.vehicles[0];
        car.pose = pose;
        car.course = None;
        car.lane_index = lane;
        car.s_along_lane = 5.;
        car.speed = 0.;
        let id = EntityId(car.id);
        world
            .assign_trip(id.0, &[lane], RoutePolicy::Fixed)
            .unwrap();
        world.traffic.vehicles[0].motor_trip_mut().unwrap().calls = [super::super::CurbCall {
            lane,
            visit: 0,
            station: 60.,
            align_at: 60.,
            first_cursor: 0,
            seconds: 8.,
            next_headsign: None,
        }]
        .into();
        (world, id, lane, side)
    }

    #[test]
    fn native_handover_preserves_motion_in_both_directions() {
        let (mut world, id, lane, _) = fixture();
        world
            .set_traffic_model(crate::TrafficModelPreset::MovaraNative)
            .unwrap();
        world.traffic.vehicles[0].speed = 8.;
        world.set_ego_control_mode(id, ExternalControl).unwrap();
        world
            .set_ego_control(crate::EgoControl {
                brake: 0.2,
                ..Default::default()
            })
            .unwrap();
        world.step(0.1).unwrap();
        let before = world.vehicles()[0].clone();
        assert!(before.brake_fraction > 0. && before.brake_light && before.speed < 8.);
        world.set_ego_control_mode(id, CoreRuleCruise).unwrap();
        let at = &world.vehicles()[0];
        assert_eq!(at.upcoming_stop(), Some((lane, 60.)));
        assert_eq!(at.brake_fraction, before.brake_fraction);
        assert_eq!(at.realized_acceleration, before.realized_acceleration);
        assert_eq!(at.speed, before.speed);
        assert!(at.brake_light && at.longitudinal_step.is_none());
        world.step(0.05).unwrap();
        let after = world.vehicles()[0].clone();
        assert!(after.speed < before.speed && after.brake_fraction > 0.);
        assert!(after.brake_fraction < before.brake_fraction);
        world.set_ego_control_mode(id, ExternalControl).unwrap();
        assert_eq!(world.vehicles()[0].brake_fraction, after.brake_fraction);
        world
            .set_ego_control(crate::EgoControl {
                throttle: 0.25,
                ..Default::default()
            })
            .unwrap();
        world.step(0.01).unwrap();
        let car = &world.vehicles()[0];
        assert!(car.speed < after.speed && car.brake_fraction < after.brake_fraction);
        world.step(0.1).unwrap();
        let accel = world.vehicles()[0].positive_accel;
        assert!(accel > 0.);
        world.set_ego_control_mode(id, CoreRuleCruise).unwrap();
        assert_eq!(world.vehicles()[0].positive_accel, accel);
        assert_eq!(world.vehicles()[0].upcoming_stop(), Some((lane, 60.)));
    }

    #[test]
    fn handback_keeps_stops_through_controller_changes_but_not_after_passing_them() {
        let (mut world, id, lane, _) = fixture();
        for mode in [ExternalControl, ExternalPhysics, CoreRuleCruise] {
            world.set_ego_control_mode(id, mode).unwrap();
        }
        let car = &world.vehicles()[0];
        assert_eq!(car.upcoming_stop(), Some((lane, 60.)));
        assert_eq!(car.motor_trip().unwrap().remaining(), &[lane]);
        let pose = world.network().sample_lane_pose(lane, 65.).unwrap();
        world.set_ego_control_mode(id, ExternalPhysics).unwrap();
        world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
        world.set_ego_control_mode(id, CoreRuleCruise).unwrap();
        assert_eq!(world.vehicles()[0].upcoming_stop(), None);
        assert_eq!(
            world.vehicles()[0].motor_trip().unwrap().remaining(),
            &[lane]
        );
    }

    #[test]
    fn handback_rejoins_from_an_adjacent_lane_before_a_required_call() {
        let (mut world, id, lane, side) = fixture();
        world.set_ego_control_mode(id, ExternalPhysics).unwrap();
        let pose = world.network().sample_lane_pose(side, 13.).unwrap();
        world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
        world.set_ego_control_mode(id, CoreRuleCruise).unwrap();
        let car = &world.vehicles()[0];
        assert_eq!(car.lane_index, side);
        assert_eq!(car.motor_trip().unwrap().remaining(), &[side, lane]);
        assert_eq!(car.planned_change(world.network()), Some(lane));
        assert_eq!(car.upcoming_stop(), Some((lane, 60.)));
        assert_eq!(car.motor_trip().unwrap().calls[0].visit, 1);
        assert_eq!(car.pose.position, pose.position);
    }

    #[test]
    fn a_lane_used_after_pickup_is_not_proof_of_boarding() {
        for observed in [false, true] {
            let (mut world, id, lane, side) = fixture();
            world.traffic.vehicles[0].motor_trip_mut().unwrap().path = [lane, side].into();
            if observed {
                MotorTrip::follow_manual(world.traffic.vehicles[0].trip.as_mut().unwrap(), side);
            }
            world.set_ego_control_mode(id, ExternalPhysics).unwrap();
            let pose = world.network().sample_lane_pose(side, 13.).unwrap();
            world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
            world.set_ego_control_mode(id, CoreRuleCruise).unwrap();
            let car = &world.vehicles()[0];
            assert_eq!(car.motor_trip().unwrap().remaining(), &[side, lane, side]);
            assert_eq!(car.upcoming_stop(), Some((lane, 60.)));
        }
    }

    #[test]
    fn failed_handback_can_be_retried_and_manual_boarding_is_not_repeated() {
        let (mut world, id, lane, _) = fixture();
        world.set_ego_control_mode(id, ExternalPhysics).unwrap();
        let mut pose = world.network().sample_lane_pose(lane, 60.).unwrap();
        pose.position.y += 90.;
        world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
        assert!(world.set_ego_control_mode(id, CoreRuleCruise).is_err());
        let pose = world.network().sample_lane_pose(lane, 60.).unwrap();
        world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
        world.set_ego_control_mode(id, ExternalControl).unwrap();
        world.traffic.vehicles[0].vehicle_model = Some(crate::VehicleModel::QinPlusEV);
        world
            .set_ego_door(crate::VehicleDoor::RearRight, true)
            .unwrap();
        for _ in 0..30 {
            world.step(0.05).unwrap();
        }
        world
            .set_ego_door(crate::VehicleDoor::RearRight, false)
            .unwrap();
        for _ in 0..30 {
            world.step(0.05).unwrap();
        }
        world.set_ego_control_mode(id, CoreRuleCruise).unwrap();
        assert_eq!(world.vehicles()[0].upcoming_stop(), None);
        assert!(world.vehicles()[0].motor_trip().is_some());
    }
}
