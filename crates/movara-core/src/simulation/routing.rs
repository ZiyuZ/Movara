//! Trip intent is independent of the longitudinal driver. The graph remembers
//! the incoming arm across shared junction lanes, just like physical traversal.
mod curb;
mod delays;
mod handback;
mod search;

use super::lane_permissions::LanePermissions;
use super::{DirectedLane, RoadNetwork, Vehicle, World};
use crate::{CoreError, TrafficModelPreset, road_layout::parameter_error};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum RoutePolicy {
    #[default]
    Adaptive,
    Fixed,
    /// Adaptive OD flow to a road cross section, with no final lane constraint.
    /// An exact stop, a fixed itinerary and a lane-specific OD stay unchanged.
    AdaptiveRoad,
}

#[derive(Debug, Clone, Serialize)]
pub struct MotorRoute {
    pub exit: usize,
    pub lanes: Vec<usize>,
    pub distance: f64,
    pub seconds: f64,
}

pub(super) use curb::{CURB_TOLERANCE_M, CurbCall};
pub(super) use delays::Delays;

// A preference for fewer manoeuvres, independent of the driver's actual duration.
use crate::network::guidance::CHANGE_COST_S;

#[derive(Clone, Copy)]
struct ChangeSegment {
    start: f64,
    end: f64,
    arrival: f64,
    last_start: f64,
}

impl ChangeSegment {
    fn preparation_slack(self, lane: &DirectedLane) -> f64 {
        // The first possible launch may coincide with the last one.
        // At cruising speed little time remains to find a gap there.
        // Price the missing preparation time as a slowdown; a short
        // opening remains usable when it is the only route.
        let speed = lane.speed_limit_at(self.start).max(1.);
        (self.last_start - self.start) / speed - CHANGE_COST_S
    }
}

fn change_segment(
    net: &RoadNetwork,
    permissions: &LanePermissions,
    source: usize,
    target: usize,
    station: f64,
) -> Option<ChangeSegment> {
    permissions.openings(source, target).find_map(|w| {
        let arrival = w.arrival(net, source, station)?;
        let start = station.max(w.first_start);
        let end = (start + super::lane_permissions::MIN_CHANGE_ROOM_M).min(w.end);
        net.driving_lanes[source]
            .permits_motor_interval(station, end)
            .then_some(ChangeSegment {
                start,
                end,
                arrival,
                last_start: w.last_start,
            })
    })
}

impl RoadNetwork {
    fn accepts_exit(&self, policy: RoutePolicy, exit: usize, candidate: usize) -> bool {
        if policy != RoutePolicy::AdaptiveRoad || candidate == exit {
            return candidate == exit;
        }
        let a = &self.driving_lanes[exit];
        let b = &self.driving_lanes[candidate];
        a.key.road_id == b.key.road_id
            && a.key.section_index == b.key.section_index
            && a.road_s_direction == b.road_s_direction
    }

    pub(super) fn route_for_exit<'a>(
        &self,
        routes: &'a [MotorRoute],
        exit: usize,
        policy: RoutePolicy,
    ) -> Option<&'a MotorRoute> {
        // The lane selected in the editor must itself be a valid destination.
        let exact = routes.iter().find(|r| r.exit == exit)?;
        if policy != RoutePolicy::AdaptiveRoad {
            return Some(exact);
        }
        routes
            .iter()
            .filter(|r| self.accepts_exit(policy, exit, r.exit))
            .min_by(|a, b| a.seconds.total_cmp(&b.seconds).then(a.exit.cmp(&b.exit)))
    }

    fn exit_goals(&self, exit: usize, policy: RoutePolicy) -> Vec<(usize, f64)> {
        if policy != RoutePolicy::AdaptiveRoad {
            return vec![(exit, self.driving_lanes[exit].length)];
        }
        self.exit_lanes
            .iter()
            .copied()
            .filter(|&i| self.accepts_exit(policy, exit, i) && !self.driving_lanes[i].bicycle_only)
            .map(|i| (i, self.driving_lanes[i].length))
            .collect()
    }

    /// Reachable network exits from an entry in uncongested travel time.
    pub fn motor_routes(&self, entry: usize) -> Result<Vec<MotorRoute>, CoreError> {
        self.routes_with_permissions(entry, &LanePermissions::build(self)?)
    }

    pub(super) fn routes_with_permissions(
        &self,
        entry: usize,
        permissions: &LanePermissions,
    ) -> Result<Vec<MotorRoute>, CoreError> {
        if !self.is_motor_entry(entry) {
            return Err(parameter_error("entry", "Choose a vehicle entry lane"));
        }
        Ok(self.search_routes(
            (entry, None),
            0.,
            &[],
            &Delays::default(),
            permissions,
            |_| true,
        ))
    }

    /// Reachable exits from a vehicle already inside the network.
    pub fn motor_routes_from(&self, lane: usize, s: f64) -> Result<Vec<MotorRoute>, CoreError> {
        self.check_position((lane, s))?;
        let routes = self.search_routes(
            (lane, None),
            s,
            &[],
            &Delays::default(),
            &LanePermissions::build(self)?,
            |_| true,
        );
        Ok(routes)
    }

    pub fn route_from_position(
        &self,
        lane: usize,
        s: f64,
        exit: &super::LaneKey,
    ) -> Result<Vec<usize>, CoreError> {
        self.route_to_exit(lane, s, exit, &LanePermissions::build(self)?)
    }

    pub(super) fn route_to_exit(
        &self,
        lane: usize,
        s: f64,
        exit: &super::LaneKey,
        permissions: &LanePermissions,
    ) -> Result<Vec<usize>, CoreError> {
        let target = self
            .exit_lanes
            .iter()
            .copied()
            .find(|&i| self.driving_lanes[i].key == *exit)
            .ok_or_else(|| parameter_error("trip", "Choose an exit lane"))?;
        self.check_position((lane, s))?;
        self.search_routes(
            (lane, None),
            s,
            &[(target, self.driving_lanes[target].length)],
            &Delays::default(),
            permissions,
            |_| true,
        )
        .pop()
        .map(|r| r.lanes)
        .ok_or_else(|| parameter_error("trip", "No route to this exit"))
    }
}

impl World {
    /// Exit options for a placed car. Reuse the permissions and approach
    /// of this world instead of rebuilding the network for every car.
    pub fn vehicle_exits(&self, id: u64) -> Result<Vec<usize>, CoreError> {
        let car = self
            .traffic
            .vehicles
            .iter()
            .find(|car| car.id == id)
            .ok_or_else(|| parameter_error("vehicle_id", "Unknown vehicle"))?;
        Ok(self
            .map
            .network
            .search_routes(
                (car.lane_index, car.approach),
                car.s_along_lane,
                &[],
                &Delays::default(),
                &self.map.lane_permissions,
                |_| true,
            )
            .into_iter()
            .map(|route| route.exit)
            .collect())
    }
}

/// The planned suffix includes the current lane. Reconsidering a trip never
/// changes its destination or moves the vehicle to a different lane.
#[derive(Debug, Clone, PartialEq)]
pub struct MotorTrip {
    pub(super) calls: Arc<[CurbCall]>,
    pub(super) served: usize,
    policy: RoutePolicy,
    path: Arc<[usize]>,
    cursor: usize,
    review_at: f64,
    changes: u32,
    saved_s: f64,
    pending_gain: f64,
    pending: Option<Arc<[usize]>>,
    assigned_at: f64,
    changed: bool,
}
impl MotorTrip {
    pub fn policy(&self) -> RoutePolicy {
        self.policy
    }
    pub fn remaining(&self) -> &[usize] {
        &self.path[self.cursor..]
    }
    /// A proposed suffix starts in the receiving lane. It constrains
    /// longitudinal travel before it becomes the public, committed route.
    pub(super) fn pending_suffix(&self) -> Option<&[usize]> {
        self.pending.as_deref()
    }
    pub fn changes(&self) -> u32 {
        self.changes
    }
    pub fn last_gain_s(&self) -> f64 {
        self.saved_s
    }
    pub(super) fn next(&self) -> Option<usize> {
        self.remaining().get(1).copied()
    }
    pub(super) fn propose_change(&mut self, route: MotorRoute, gain: f64, now: f64) {
        self.pending = Some(route.lanes.into());
        self.pending_gain = gain;
        self.review_at = now + 15.;
    }
}

impl Vehicle {
    pub(super) fn planned_change(&self, net: &RoadNetwork) -> Option<usize> {
        if self
            .merge_target()
            .is_some_and(|(lane, _)| lane == self.lane_index)
        {
            return None;
        }
        let target = self.trip.as_ref()?.next()?;
        let lane = &net.driving_lanes[self.lane_index];
        (lane.left_adjacent_lane == Some(target) || lane.right_adjacent_lane == Some(target))
            .then_some(target)
    }

    pub fn motor_trip(&self) -> Option<&MotorTrip> {
        self.trip.as_deref()
    }
    pub(super) fn motor_trip_mut(&mut self) -> Option<&mut MotorTrip> {
        self.trip.as_mut().map(Arc::make_mut)
    }
    pub(super) fn review_due(&self, now: f64) -> bool {
        self.trip
            .as_ref()
            .is_some_and(|t| t.policy != RoutePolicy::Fixed && t.review_at <= now)
            && self.lane_change.is_none()
            && self.accident.is_none()
    }
    // Publish only the suffix reached after swept clipping and impact settlement.
    pub(super) fn commit_trip(
        &mut self,
        previous: &World,
        events: &mut Vec<TripEvent>,
    ) -> Result<(), CoreError> {
        let Some(trip) = self.trip.as_mut() else {
            return Ok(());
        };
        // Planning, clipping and impact resolution share the same intent.
        // Keep that allocation shared on ordinary steps within a lane. At
        // a loop seam the cursor may advance even if the lane ID did not.
        if !trip.changed
            && (self.lane_change.is_some() || trip.pending.is_none())
            && trip.remaining()[0] == self.lane_index
            && trip.next() != Some(self.lane_index)
        {
            self.planned_successor = trip.next();
            return Ok(());
        }
        let trip = Arc::make_mut(trip);
        if self.lane_change.is_none()
            && let Some(path) = trip.pending.take()
            && path[0] == self.lane_index
        {
            trip.path = path;
            trip.saved_s = trip.pending_gain;
            trip.cursor = 0;
            trip.changed = true;
        }
        if std::mem::take(&mut trip.changed) {
            trip.changes += 1;
            events.push(TripEvent::Rerouted {
                vehicle: self.id,
                lanes: trip.remaining().to_vec(),
                gain: trip.saved_s,
            });
        }
        // On a loop a settled step can cross the seam and return to the
        // same lane. A clipped step before the seam must retain its cursor.
        let wrapped = trip.remaining()[0] == self.lane_index
            && trip.next() == Some(self.lane_index)
            && previous.vehicle_by_id(self.id).is_some_and(|before| {
                before.lane_index == self.lane_index && before.s_along_lane > self.s_along_lane
            });
        trip.cursor += trip
            .remaining()
            .iter()
            .enumerate()
            .skip(usize::from(wrapped))
            .find_map(|(i, &lane)| (lane == self.lane_index).then_some(i))
            .ok_or_else(|| parameter_error("trip", "vehicle left its assigned route"))?;
        self.planned_successor = trip.next();
        Ok(())
    }
}

/// Committed decisions and boundary crossings for the last successful step.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TripEvent {
    Rerouted {
        vehicle: u64,
        lanes: Vec<usize>,
        gain: f64,
    },
    Arrived {
        vehicle: u64,
        exit: usize,
        policy: RoutePolicy,
        seconds: f64,
        changes: u32,
    },
}

impl World {
    pub fn trip_events(&self) -> &[TripEvent] {
        &self.traffic.trip_events
    }
    pub(super) fn record_exit(
        &self,
        car: &Vehicle,
        dt: f64,
        events: &mut Vec<TripEvent>,
    ) -> Result<(), CoreError> {
        let Some(trip) = car.motor_trip() else {
            return Ok(());
        };
        if trip.remaining().last() != Some(&car.lane_index) {
            return Err(parameter_error(
                "trip",
                "vehicle reached an unexpected exit",
            ));
        }
        events.push(TripEvent::Arrived {
            vehicle: car.id,
            exit: car.lane_index,
            policy: trip.policy,
            seconds: self.scenario.event_time + dt - trip.assigned_at,
            changes: trip.changes,
        });
        Ok(())
    }

    /// Assign a validated path from a vehicle's actual position to a boundary
    /// exit. Fixed and adaptive trips can use the same driver in one world.
    pub fn assign_trip(
        &mut self,
        id: u64,
        path: &[usize],
        policy: RoutePolicy,
    ) -> Result<(), CoreError> {
        let car = self
            .traffic
            .vehicles
            .iter()
            .filter(|v| !self.ego.drives(v.id))
            .find(|v| v.id == id)
            .ok_or_else(|| parameter_error("vehicle_id", "expected an automatic motor vehicle"))?;
        if car.lane_change.is_some()
            || path.first() != Some(&car.lane_index)
            || !path
                .last()
                .is_some_and(|i| self.map.network.exit_lanes.contains(i))
        {
            return Err(parameter_error(
                "trip",
                "expected current lane through a reachable exit",
            ));
        }
        let mut approach = car.approach;
        let mut station = car.s_along_lane;
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if let Some(change) =
                change_segment(&self.map.network, &self.map.lane_permissions, a, b, station)
            {
                station = change.arrival;
                continue;
            }
            station = 0.;
            if !self
                .map
                .network
                .motor_successors_from(&self.map.network.driving_lanes[a], approach)
                .any(|i| i == b)
            {
                return Err(parameter_error(
                    "trip",
                    "disconnected or prohibited movement",
                ));
            }
            approach = self.map.network.next_approach(approach, a, b);
        }
        if self.config.traffic_model == TrafficModelPreset::CarlaTm {
            if policy != RoutePolicy::Fixed {
                return Err(parameter_error("policy", "CARLA TM requires a fixed route"));
            }
            self.install_carla_tm_route(id, &path[1..])?;
        }
        let car = self
            .traffic
            .vehicles
            .iter_mut()
            .find(|v| v.id == id)
            .unwrap();
        car.planned_successor = path.get(1).copied();
        car.trip = Some(Arc::new(MotorTrip {
            calls: Default::default(),
            served: 0,
            policy,
            path: Arc::from(path),
            cursor: 0,
            review_at: self.scenario.event_time,
            changes: 0,
            saved_s: 0.,
            pending_gain: 0.,
            pending: None,
            assigned_at: self.scenario.event_time,
            changed: false,
        }));
        Ok(())
    }

    /// A parallel proposal remains provisional until the normal lane-change
    /// planner accepts the markings, longitudinal room, front and rear gaps.
    /// Start the new suffix beyond the obstruction. In particular a fixed OD
    /// may need to return to its original lane to reach the requested exit.
    pub(super) fn bypass_route(
        &self,
        car: &Vehicle,
        target: usize,
        clear: f64,
    ) -> Option<MotorRoute> {
        // Replanning directly to the exit would silently skip the call.
        let trip = car.motor_trip()?;
        if trip.served < trip.calls.len() {
            return None;
        }
        let net = &self.map.network;
        let exit = *trip.remaining().last()?;
        net.search_routes(
            (target, car.approach),
            clear,
            &net.exit_goals(exit, trip.policy),
            &Delays::default(),
            &self.map.lane_permissions,
            |_| true,
        )
        .into_iter()
        .next()
    }

    pub(super) fn review_trip(
        &self,
        car: &mut Vehicle,
        costs: &Delays,
    ) -> Option<(MotorRoute, f64)> {
        if !car.review_due(self.scenario.event_time) {
            return None;
        }
        let length = car.dimensions(self.config).0;
        let required = car.planned_change(&self.map.network);
        let trip = Arc::make_mut(car.trip.as_mut().unwrap());
        trip.review_at = self.scenario.event_time + 4. + (car.id % 7) as f64 * 0.4;
        if required.is_some() && car.stopped_s < 12. {
            return None;
        }
        let net = &self.map.network;
        let lane = &net.driving_lanes[car.lane_index];
        let s = car.s_along_lane;
        let line = self.signal_stop(lane, length);
        let junction = lane
            .successors
            .iter()
            .any(|&i| net.driving_lanes[i].is_junction_lane);
        if lane.is_junction_lane || junction && (s > line + 1e-6 || car.junction_grant.is_some()) {
            return None;
        }
        let remaining = lane.length - s;
        let committed = remaining < (car.speed * 2.).max(8.);
        // While moving, take one last look before the turn decision freezes.
        // At a standstill a shared approach can still serve another permitted
        // turn, without moving sideways or entering the junction on red.
        if junction && !committed && car.speed > 1. {
            let until_turn = (remaining - (car.speed * 2.).max(8.)) / car.speed;
            trip.review_at = trip
                .review_at
                .min(self.scenario.event_time + (until_turn - 0.5).max(1.));
        }
        if costs.0.is_empty() || committed && !(junction && car.stopped_s >= 3. && car.speed < 0.15)
        {
            return None;
        }
        let trip = car.motor_trip()?;
        let current = trip.remaining();
        let exit = *current.last().unwrap();
        if !current.iter().any(|i| costs.0.contains_key(i)) {
            return None;
        }
        // The forecast omits our own queue entry. A failed lane change can
        // still cost time even when the receiving lane looks empty, e.g. at
        // a blind bend. Price the observed delay only at the launch point.
        let delayed_change = required.is_some()
            && car.longitudinal_step.is_some_and(|step| {
                step.stop_reason == Some(super::StopReason::LaneChange)
                    && step.stop_distance_m.is_some_and(|d| d <= 0.6)
            });
        let delay = if delayed_change {
            (car.stopped_s - 12.).max(0.)
        } else {
            0.
        };
        let old = costs.cost(net, &self.map.lane_permissions, current, s) + delay;
        let bound = old - (old * 0.10).max(5.);
        // Seed all legal first moves in the same search. Price the swept
        // target gap and carry the projected completion station forward.
        let mut route = net
            .search_routes(
                (lane.index, car.approach),
                s,
                &net.exit_goals(exit, trip.policy),
                costs,
                &self.map.lane_permissions,
                |next| {
                    !committed
                        && required.is_none()
                        && car.lane_change_cooldown_s <= 0.
                        && self
                            .map
                            .lane_permissions
                            .openings(lane.index, next)
                            .any(|w| w.first_start <= s && s <= w.last_start)
                        && self.may_change_lane(car, next, self.route_change_timing(car, next))
                },
            )
            .into_iter()
            .next()?;
        if route.seconds >= bound || route.lanes == current {
            return None;
        }
        let gain = old - route.seconds;
        if route.lanes.get(1).is_some_and(|&next| {
            lane.left_adjacent_lane == Some(next) || lane.right_adjacent_lane == Some(next)
        }) {
            // The search prices changes using the minimum sweep. A
            // moving driver also needs the same timing budget
            // as the first move, measured up to the next launch.
            if self.traffic_model() == TrafficModelPreset::MovaraNative
                && let Some(next) = self
                    .map
                    .lane_permissions
                    .deadline(net, &route.lanes[1..], None)
            {
                let end = net.driving_lanes[route.lanes[1]].parallel_station(lane, next.last_start);
                if end - s < car.speed * self.route_change_timing(car, route.lanes[1]).horizon() {
                    return None;
                }
            }
            route.lanes.remove(0);
            return Some((route, gain));
        }
        let trip = Arc::make_mut(car.trip.as_mut().unwrap());
        trip.path = route.lanes.into();
        trip.cursor = 0;
        trip.changed = true;
        trip.saved_s = gain;
        trip.review_at = self.scenario.event_time + 15.;
        car.planned_successor = trip.next();
        None
    }
}

impl crate::CompiledMap {
    pub fn is_motor_exit(&self, index: usize) -> bool {
        self.network.driving_lanes.get(index).is_some_and(|lane| {
            !lane.bicycle_only
                && self.lane_permissions.is_exit(index)
                && lane.permits_motor_interval(lane.length, lane.length)
        })
    }

    pub fn motor_routes(&self, entry: usize) -> Result<Vec<MotorRoute>, CoreError> {
        self.network
            .routes_with_permissions(entry, &self.lane_permissions)
    }

    /// Follow the same legal openings as the route planner. Parallel lanes overlap in
    /// station space, so concatenating their complete polylines would turn the path back.
    pub fn preview_route(&self, entry: usize, exit: usize) -> Result<Vec<crate::Vec3>, CoreError> {
        self.preview_flow(entry, exit, &[], None)
    }

    pub fn preview_flow(
        &self,
        entry: usize,
        exit: usize,
        stops: &[super::demand::FlowStop],
        model: Option<crate::VehicleModel>,
    ) -> Result<Vec<crate::Vec3>, CoreError> {
        self.preview_flow_with_policy(entry, exit, stops, model, RoutePolicy::Fixed)
    }

    pub fn preview_flow_with_policy(
        &self,
        entry: usize,
        exit: usize,
        stops: &[super::demand::FlowStop],
        model: Option<crate::VehicleModel>,
        policy: RoutePolicy,
    ) -> Result<Vec<crate::Vec3>, CoreError> {
        if let Some(model) = model
            && !self
                .network
                .driving_lanes
                .get(entry)
                .is_some_and(|l| model.fits(l))
        {
            return Err(parameter_error(
                "model",
                "Vehicle does not fit the entry lane",
            ));
        }
        let (route, calls) = if !stops.is_empty() {
            self.route_via_curb(entry, exit, stops, model)?
        } else if let Some(route) =
            self.network
                .route_for_exit(&self.motor_routes(entry)?, exit, policy)
        {
            (route.clone(), vec![])
        } else {
            return Ok(vec![]);
        };
        let net = &self.network;
        let mut points = vec![];
        let mut station = 0.;
        for (i, &index) in route.lanes.iter().enumerate() {
            let lane = &net.driving_lanes[index];
            let from = calls
                .iter()
                .rev()
                .find(|c| c.visit == i)
                .map_or(station, |c| c.station);
            let change = route.lanes.get(i + 1).and_then(|&next| {
                change_segment(net, &self.lane_permissions, index, next, from)
                    .map(|change| (next, change.end, change.arrival))
            });
            let end = change.map_or(lane.length, |(_, end, _)| {
                (end - super::lane_permissions::MIN_CHANGE_ROOM_M).max(from)
            });
            let mut append = |p| {
                if points.last() != Some(&p) {
                    points.push(p)
                }
            };
            append(net.sample_lane_pose(index, station)?.position);
            for (&s, &p) in lane.stations.iter().zip(&lane.polyline) {
                if s > station && s < end {
                    append(p)
                }
            }
            append(net.sample_lane_pose(index, end)?.position);
            station = 0.;
            if let Some((next, finish, arrival)) = change {
                let target = &net.driving_lanes[next];
                for step in 1..=12 {
                    let t = f64::from(step) / 12.;
                    let s = end + (finish - end) * t;
                    let a = net.sample_lane_pose(index, s)?.position;
                    let b = net
                        .sample_lane_pose(next, lane.parallel_station(target, s))?
                        .position;
                    let mix = |x: f64, y: f64| x + (y - x) * t * t * (3. - 2. * t);
                    append(crate::Vec3 {
                        x: mix(a.x, b.x),
                        y: mix(a.y, b.y),
                        z: mix(a.z, b.z),
                    });
                }
                station = arrival;
            }
        }
        Ok(points)
    }
}

#[test]
fn pending_reroute_reserves_the_second_change_before_the_solid_line() {
    use crate::{WorldConfig, parse_xodr};
    let doc = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
      <road id="a" length="280" junction="-1">
      <planView><geometry s="0" x="0" y="0" hdg="0" length="280"><line/></geometry></planView>
      <lanes><laneSection s="0"><right>
      <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
      <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        <roadMark sOffset="0" type="broken" laneChange="both"/>
        <roadMark sOffset="130" type="solid" laneChange="none"/></lane>
      <lane id="-3" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
      </right></laneSection></lanes></road></OpenDRIVE>"#,
    )
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let [a, b, c] = [-1, -2, -3].map(|id| {
        net.driving_lanes
            .iter()
            .find(|l| l.key.lane_id == id)
            .unwrap()
            .index
    });
    let mut world = World::new(
        net,
        WorldConfig {
            target_vehicle_count: 1,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            traffic_model: TrafficModelPreset::MovaraNative,
            cruise_speed_mps: 14.,
            heterogeneity: 0.,
            ..Default::default()
        },
        38,
    )
    .unwrap();
    let pose = world.network().sample_lane_pose(a, 50.).unwrap();
    let car = &mut world.traffic.vehicles[0];
    car.lane_index = a;
    car.pose = pose;
    car.speed = 14.;
    car.s_along_lane = 50.;
    let id = car.id;
    world.assign_trip(id, &[a], RoutePolicy::Adaptive).unwrap();
    let car = &mut world.traffic.vehicles[0];
    car.lane_change = Some(super::LaneChange {
        source_lane: a,
        target_lane: b,
        progress: 0.,
        duration_s: 3.6,
        signal_lead_s: 0.8,
        sweep_m: 9.,
        steering_bias: 0.,
    });
    car.motor_trip_mut().unwrap().propose_change(
        MotorRoute {
            exit: c,
            lanes: vec![b, c],
            distance: 230.,
            seconds: 24.,
        },
        16.,
        0.,
    );
    assert_eq!(car.motor_trip().unwrap().remaining(), &[a]);
    for _ in 0..500 {
        world.step(0.05).unwrap();
        let car = &world.vehicles()[0];
        if car.s_along_lane > 130. {
            assert_eq!(car.lane_index, c);
            assert_eq!(car.motor_trip().unwrap().changes(), 1);
            return;
        }
    }
    panic!("failed to finish the two shifts before the solid line");
}
