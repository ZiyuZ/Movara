//! Ordered waypoints and passenger calls on a fixed motor trip. Each leg uses
//! the usual lane graph. Stop lines enter the same decision as signals and
//! preceding vehicles. A zero dwell specifies a lane to pass through.
use super::{Delays, MotorRoute, Vehicle};
use crate::{
    CompiledMap, CoreError, TrafficSign, VehicleModel, road_layout::parameter_error,
    simulation::demand::FlowStop,
};

pub(in crate::simulation) const CURB_TOLERANCE_M: f64 = 0.55;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::simulation) struct CurbCall {
    pub lane: usize,
    pub visit: usize,
    // Suppress this constraint on previous passes of the same lane.
    pub(super) first_cursor: usize,
    pub station: f64,
    pub align_at: f64,
    pub seconds: f64,
    pub next_headsign: Option<crate::Headsign>,
}

impl CompiledMap {
    /// A protected island can be a second curb inside a divided
    /// carriageway. A solid line alone does not establish a loading bay.
    pub(in crate::simulation) fn refuge_at(&self, index: usize, station: f64) -> Option<usize> {
        let lane = &self.network.driving_lanes[index];
        let outside = lane.right_adjacent_lane?;
        let other = &self.network.driving_lanes[outside];
        for s in [station - 2.7, station, station + 2.7] {
            if s < 0.
                || s > lane.length
                || self.lane_permissions.allows(lane, outside, s, 0.)
                || self
                    .lane_permissions
                    .allows(other, index, lane.parallel_station(other, s), 0.)
            {
                return None;
            }
        }
        let car = self.network.sample_lane_pose(index, station).ok()?;
        let (sn, cs) = car.yaw.sin_cos();
        let seat = crate::Vec2::new(car.position.x - cs, car.position.y - sn);
        let outer = self
            .network
            .sample_lane_pose(outside, lane.parallel_station(other, station))
            .ok()?;
        let spacing =
            (outer.position.x - car.position.x) * sn - (outer.position.y - car.position.y) * cs;
        self.pedestrian_crossings
            .iter()
            .flatten()
            .find_map(|crossing| {
                let &(id, crossing_s) = crossing
                    .sidewalks
                    .iter()
                    .find(|p| p.0 >= self.network.sidewalk_keys.len())?;
                let guide = &self.sidewalks[id];
                let at = guide.station_at(seat);
                let p = guide.pose(at, 1.).ok()?;
                let dx = p.position.x - seat.x;
                let dy = p.position.y - seat.y;
                let right = dx * sn - dy * cs;
                ((dx * cs + dy * sn).abs() < 0.2
                    && (p.position.z - car.position.z).abs() < 0.25
                    && (p.yaw - car.yaw).cos().abs() > 0.98
                    && (crossing_s - at).abs() >= crossing.half_width + 4.
                    && right >= 2.1
                    && spacing - right >= 2.1)
                    .then_some(id)
            })
    }

    pub(in crate::simulation) fn has_curb(&self, index: usize, station: f64) -> bool {
        self.network.driving_lanes[index]
            .right_adjacent_lane
            .is_none()
            || self.refuge_at(index, station).is_some()
    }

    pub(in crate::simulation) fn route_via_curb(
        &self,
        entry: usize,
        exit: usize,
        stops: &[FlowStop],
        model: Option<VehicleModel>,
    ) -> Result<(MotorRoute, Vec<CurbCall>), CoreError> {
        if !self.network.is_motor_entry(entry) {
            return Err(parameter_error("stops", "Choose an entry and an exit"));
        }
        self.route_via_from((entry, 0.), exit, stops, model)
    }

    /// Placed vehicles can begin part-way along a lane, including an
    /// internal road. The first leg only has the remaining length to merge.
    pub(in crate::simulation) fn route_via_from(
        &self,
        (entry, mut from): (usize, f64),
        exit: usize,
        stops: &[FlowStop],
        model: Option<VehicleModel>,
    ) -> Result<(MotorRoute, Vec<CurbCall>), CoreError> {
        let net = &self.network;
        if !self.is_motor_exit(exit) {
            return Err(parameter_error("stops", "Choose a motor exit"));
        }
        let clearance = model.map_or(3., |m| m.dimensions().0 / 2. + 0.5);
        let mut calls = Vec::with_capacity(stops.len());
        let mut route = MotorRoute {
            lanes: vec![entry],
            exit,
            seconds: 0.,
            distance: 0.,
        };
        let mut origin = (entry, None);
        let mut previous = std::collections::BTreeMap::new();
        let mut checked = 0;
        for stop in stops.iter().map(Some).chain([None]) {
            let (lane, station) = if let Some(stop) = stop {
                let (lane, station) = stop.at.motor_position(net)?;
                let at = &net.driving_lanes[lane];
                if stop.next_headsign.is_some()
                    && (model != Some(VehicleModel::HigerA10) || stop.seconds == 0.)
                {
                    return Err(parameter_error(
                        "stops",
                        "Only a passenger stop on a bus can change the headsign",
                    ));
                }
                if !stop.valid_duration()
                    || at.is_junction_lane
                    || model.is_some_and(|m| !m.fits(at))
                {
                    return Err(parameter_error(
                        "stops",
                        "Choose a suitable lane and duration",
                    ));
                }
                if stop.seconds > 0. {
                    if !self.has_curb(lane, station)
                        || station < clearance
                        || at.length - station < clearance
                    {
                        return Err(parameter_error(
                            "stops",
                            "Leave space for the vehicle at the curb",
                        ));
                    }
                    if self.lane_signs[lane].curb_rule(station) == Some(TrafficSign::NoStopping) {
                        return Err(parameter_error("stops", "No stopping at this location"));
                    }
                }
                if lane == origin.0 && (station - from).abs() < 1. {
                    return Err(parameter_error(
                        "stops",
                        "Separate consecutive stop positions",
                    ));
                }
                (lane, station)
            } else {
                (exit, net.driving_lanes[exit].length)
            };
            // Long rigid bodies need the last part of a berth to line up
            // parallel to the kerb. Completing a lane change at the door
            // position can swing the nose through the shelter. Reserve
            // the approach during routing, so a late arrival can go round.
            let mut align_at = station;
            if stop.is_some_and(|call| call.seconds > 0.)
                && let Some(length) = model.map(|m| m.dimensions().0)
                && length > 6.
                && (lane != origin.0 || station < from)
            {
                // About half a body for the front overhang at entry
                // plus a body length to straighten the rear axle.
                let approach = (station - 1.5 * length).max(station * 0.5);
                if net.driving_lanes[lane].permits_motor_interval(approach, station) {
                    align_at = approach;
                }
            }
            let costs = Delays::default();
            let search = |at| {
                net.search_routes(
                    origin,
                    from,
                    &[(lane, at)],
                    &costs,
                    &self.lane_permissions,
                    |_| true,
                )
                .pop()
            };
            let leg = search(align_at)
                .or_else(|| {
                    // A short turn pocket may have only one legal opening.
                    if align_at == station {
                        return None;
                    }
                    align_at = station;
                    search(station)
                })
                .ok_or_else(|| {
                    parameter_error("stops", "No route through the selected stops in order")
                })?;
            for edge in leg.lanes.windows(2) {
                if self
                    .lane_permissions
                    .openings(edge[0], edge[1])
                    .next()
                    .is_none()
                {
                    origin.1 = net.next_approach(origin.1, edge[0], edge[1]);
                }
            }
            route.distance += leg.distance + (station - align_at);
            route.seconds +=
                costs.arrival(&net.driving_lanes[lane], align_at, station, leg.seconds);
            route.lanes.extend_from_slice(&leg.lanes[1..]);
            if let Some(stop) = stop {
                let visit = route.lanes.len() - 1;
                // A leg can revisit a lane. Prepare the constraint once
                // so the driver never scans a whole trip on each tick.
                while checked < visit {
                    previous.insert(route.lanes[checked], checked + 1);
                    checked += 1;
                }
                route.seconds += stop.seconds;
                calls.push(CurbCall {
                    lane,
                    station,
                    align_at,
                    visit,
                    first_cursor: previous.get(&lane).copied().unwrap_or(0),
                    seconds: stop.seconds,
                    next_headsign: stop.next_headsign,
                });
            }
            origin.0 = lane;
            from = station;
        }
        Ok((route, calls))
    }
}

impl Vehicle {
    fn next_call(&self, include_via: bool) -> Option<CurbCall> {
        let trip = self.trip.as_ref()?;
        let call = trip.calls[trip.served..]
            .iter()
            .find(|c| include_via || c.seconds > 0.)?;
        // A loop can visit the same lane again before the next scheduled
        // stop. Use the path occurrence so the first visit is not held.
        if !(call.first_cursor..=call.visit).contains(&trip.cursor) {
            return None;
        }
        Some(*call)
    }

    // A via point is a deadline for completing a merge, not a stop
    // line. Keep the chosen lane up to that station, without braking.
    pub(in crate::simulation) fn merge_target(&self) -> Option<(usize, f64)> {
        self.next_call(true).map(|call| (call.lane, call.align_at))
    }

    pub(in crate::simulation) fn upcoming_stop(&self) -> Option<(usize, f64)> {
        self.next_call(false).map(|call| (call.lane, call.station))
    }

    pub(in crate::simulation) fn call_distance(&self) -> Option<f64> {
        let call = self.next_call(false)?;
        (call.lane == self.lane_index).then_some(call.station - self.s_along_lane)
    }

    pub(in crate::simulation) fn serve_curb(&mut self) {
        let Some(trip) = self.trip.as_mut() else {
            return;
        };
        while let Some(&call) = trip.calls.get(trip.served) {
            if call.visit > trip.cursor {
                return;
            }
            let gap = call.station - self.s_along_lane;
            // An intervention or impact can displace a vehicle beyond a stop.
            // Never reverse in a live lane or wait forever behind the target.
            if call.visit < trip.cursor
                || gap < -CURB_TOLERANCE_M
                || (call.seconds == 0. && gap <= 1e-6)
            {
                std::sync::Arc::make_mut(trip).served += 1;
                continue;
            }
            if call.seconds == 0.
                || self.lane_index != call.lane
                || self.lane_change.is_some()
                || self.speed > 0.01
                || gap > CURB_TOLERANCE_M
            {
                return;
            }
            std::sync::Arc::make_mut(trip).served += 1;
            self.curb_remaining = call.seconds;
            if let Some(text) = call.next_headsign {
                self.headsign = Some(text);
            }
            self.speed = 0.;
            self.brake_light = true;
            self.loading_doors();
            return;
        }
    }
}

#[test]
fn an_in_lane_detour_must_finish_before_a_curb_call() {
    use crate::simulation::{lateral::Body, native::Frame, two_lane_test_world};
    let (mut world, lane) = two_lane_test_world();
    let target = world.network().driving_lanes[lane]
        .left_adjacent_lane
        .unwrap();
    let origin = world.network().sample_lane_pose(lane, 10.).unwrap();
    let car = &mut world.traffic.vehicles[0];
    car.speed = 3.;
    car.s_along_lane = 10.;
    car.lane_index = lane;
    car.pose = origin;
    let id = car.id;
    world
        .assign_trip(id, &[lane, target], super::RoutePolicy::Fixed)
        .unwrap();
    let mut car = world.vehicles()[0].clone();
    let mut post = Body::observed(&car, world.config);
    post.id = id + 1;
    post.pose.position.x += 9.;
    post.pose.position.y += post.width * 0.5 + 0.75;
    post.length = 0.8;
    post.width = 0.8;
    post.speed = 0.;
    let mut frame = Frame::default();
    frame.nearby.push(post);
    for (station, can_finish) in [(42., true), (13., false)] {
        car.motor_trip_mut().unwrap().calls = [CurbCall {
            lane,
            visit: 0,
            first_cursor: 0,
            station,
            align_at: station,
            seconds: 14.,
            next_headsign: None,
        }]
        .into();
        assert_eq!(
            world.plan_excursion(&car, &frame).unwrap().is_some(),
            can_finish,
            "call at {station}"
        );
    }
}
