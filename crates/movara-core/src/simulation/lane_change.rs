mod courtesy;
mod timing;
mod trajectory;
use timing::SIGNAL_LEAD_S;
pub(super) use timing::Timing;

pub(super) use courtesy::MergeRequest;

use crate::TrafficModelPreset;
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3};
use crate::signal::JunctionSignalController;
use crate::simulation::models::sumo::{Integration, Leader};
use crate::simulation::models::{DriverProfile, DriverStyle, TrafficModelParams};

use super::traffic::{LaneOccupants, Occupant, red_or_yellow};
use super::{DirectedLane, LaneChange, RoadNetwork, Vehicle, World};

// Driver model clearances at launch, measured independently on each
// centerline. They are simulation parameters, not road design minima.
use crate::network::lane_permissions::{MERGE_BUFFER_M, MIN_CHANGE_ROOM_M, TARGET_ROOM_M};
const MERGE_RESERVE_M: f64 = MIN_CHANGE_ROOM_M + MERGE_BUFFER_M;
// Even a low-speed merge needs longitudinal runout. Keep room for
// signalling and the stop-line margin within a 12 m launch window.
pub(super) const MIN_SWEEP_M: f64 = 9.;

pub(super) struct NextMerge {
    pub target: usize,
    pub wait: f64,
    pub last: f64,
}

// A long rigid bus needs a shallower path to keep its rear corner
// clear of traffic in the lane on the opposite side of a merge.
fn preferred_sweep(length: f64) -> f64 {
    if length > 6. {
        length * 2.4
    } else {
        MIN_SWEEP_M
    }
}

pub(super) const COOLDOWN_S: f64 = 3.5;
const STOPPED_S: f64 = 4.0;
const MAX_VIEW_AGE_S: f64 = 1.0;
const PROBE_STEP_M: f64 = 2.0;

fn rear_lookback(limit: f64, speed: f64, age: f64, horizon: f64, headway: f64) -> f64 {
    limit * age + (limit * headway).max((limit - speed).max(0.) * horizon)
}

// Express upstream stations on the target axis. Visit the closest path
// first so a shared predecessor or a roundabout is only examined once.
pub(super) fn approaches<'a>(
    network: &'a RoadNetwork,
    target: &DirectedLane,
    range: f64,
) -> Vec<(&'a DirectedLane, f64)> {
    use std::{
        cmp::Reverse,
        collections::{BTreeSet, BinaryHeap},
    };
    let mut pending = BinaryHeap::from([Reverse((0u64, target.index))]);
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    while let Some(Reverse((bits, id))) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let lane = &network.driving_lanes[id];
        let offset = f64::from_bits(bits) + if id == target.index { 0. } else { lane.length };
        if id != target.index {
            result.push((lane, offset));
        }
        if offset < range {
            for &previous in &lane.predecessors {
                pending.push(Reverse((offset.to_bits(), previous)));
            }
        }
    }
    result
}

/// Contiguous sight distance on a neighboring lane, measured at sample time.
#[derive(Debug, Clone, Copy)]
pub(super) struct LaneView {
    lane: usize,
    rear: f64,
    front: f64,
}

impl LaneView {
    fn covers(&self, rear: f64, front: f64) -> bool {
        // Probe and gap calculations associate the same distances in a
        // different order. At a section seam the last visible station may
        // be exactly the requested one, even when it is negative. A one-ulp
        // difference here can strand a stopped driver on an empty road.
        const ROUND_OFF_M: f64 = 1e-9;
        self.rear <= rear + ROUND_OFF_M && self.front + ROUND_OFF_M >= front
    }
}

impl World {
    pub(super) fn sample_lane_views(
        &self,
        car: &Vehicle,
        config: super::PerceptionConfig,
        vision: &super::visibility::Vision<'_>,
        frame: &super::native::Frame,
    ) -> Result<Vec<LaneView>, CoreError> {
        let obstruction = !frame.crashes.is_empty() || !frame.hazards.is_empty();
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let mut views = Vec::new();
        if car.lane_change.is_some() || car.lane_change_cooldown_s > MAX_VIEW_AGE_S {
            return Ok(views);
        }
        // An assigned trip can only use the planned side until a review.
        // Keep both sides when a new decision can still use this sample.
        let planned = car.planned_change(&self.map.network);
        let committed = car.motor_trip().is_some()
            && !car.review_due(self.scenario.event_time + MAX_VIEW_AGE_S + 1e-9);
        for index in [lane.left_adjacent_lane, lane.right_adjacent_lane]
            .into_iter()
            .flatten()
        {
            if committed && !obstruction && planned != Some(index) {
                continue;
            }
            let target = &self.map.network.driving_lanes[index];
            let horizon = self.preferred_change(car, index).horizon();
            let station = lane.parallel_station(target, car.s_along_lane);
            // Test the near side of a car, as in observes_vehicle. Stop at the
            // first blind interval even if the road becomes visible again.
            let visible = |index, s| -> Result<bool, CoreError> {
                let pose = self.map.network.sample_lane_pose(index, s)?;
                let (sin, cos) = pose.yaw.sin_cos();
                let mut point = pose.position;
                let offset =
                    (car.pose.position.y - point.y) * cos - (car.pose.position.x - point.x) * sin;
                let side = 0.5 * self.config.vehicle_width * offset.signum();
                point.x -= side * sin;
                point.y += side * cos;
                point.z += 0.8 * self.config.vehicle_height;
                if vision.sees_lane(point) {
                    return Ok(true);
                }
                // The inside edge of a far approach can disappear behind
                // our own queue on a curve while an approaching rider is
                // still visible in the outboard mirror. Check the narrowest
                // road user's silhouette with the same rays as a real actor.
                if planned.is_some() && car.stopped_s > 1.5 {
                    return Ok(vision.sees_rear_approach(pose));
                }
                Ok(false)
            };
            // The first sight sample can be *inside* a van waiting
            // alongside. Bound the visible interval by its observed nose.
            // Never count any blind space behind that point as clear.
            let first = if visible(index, station)? {
                station
            } else {
                let Some(behind) = frame.follower(index, station) else {
                    continue;
                };
                let Some(body) = self.yielding_neighbour(car, index, Some(behind), frame) else {
                    continue;
                };
                let nose = behind.1 + body.length * 0.5;
                let next = nose + 0.5 * PROBE_STEP_M;
                if nose < station || next >= target.length || !visible(index, next)? {
                    continue;
                }
                next
            };
            // Bound the scan by the maneuver envelope. A reused frame must
            // also cover travel between sensing and the decision.
            let params = driver_parameters(self.traffic_model_params(), car.driver_profile);
            let margin = car.dimensions(self.config).0 + params.min_gap_m;
            let age = if config.sample_period_s == 0. && config.reaction_delay_s == 0. {
                0.
            } else {
                MAX_VIEW_AGE_S
            };
            let top = car.speed + params.max_accel * age;
            let rear = margin
                + rear_lookback(
                    target.speed_limit_at(station),
                    car.speed,
                    age,
                    horizon,
                    params.time_headway_s,
                );
            let front = margin + top * (age + horizon);
            let scan = |direction: f64, distance: f64| -> Result<f64, CoreError> {
                let mut end = first;
                let steps = (distance / PROBE_STEP_M).ceil().min(60.) as u32;
                for step in 1..=steps {
                    let s = (first + direction * PROBE_STEP_M * f64::from(step))
                        .clamp(0., target.length);
                    if s == end || !visible(index, s)? {
                        break;
                    }
                    end = s;
                }
                Ok(end)
            };
            let mut behind = if first > station {
                first
            } else {
                scan(-1., rear)?
            };
            if !target.predecessors.is_empty()
                && behind == 0.
                && (obstruction || planned == Some(index))
                && rear > station
            {
                // A section boundary is not a blind spot. Probe every approach
                // that could feed a follower into this short target lane.
                behind = station - rear;
                for (previous, offset) in approaches(&self.map.network, target, rear - station) {
                    let mut at = previous.length;
                    while at > 0. && at - offset > behind {
                        let next = (at - PROBE_STEP_M).max(0.);
                        if !visible(previous.index, next)? {
                            behind = behind.max(at - offset);
                            break;
                        }
                        at = next;
                    }
                }
            }
            views.push(LaneView {
                lane: index,
                rear: behind,
                front: scan(1., front)?,
            });
        }
        Ok(views)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct LaneChangeMemory {
    keep_right: f64,
    lookahead_speed: f64,
    cooperation: Option<f64>,
    pub(super) merge_stop: Option<f64>,
}

fn maneuver(style: DriverStyle) -> (f64, f64, f64) {
    match style {
        DriverStyle::Cautious => (0.55, 0.48, 3.0),
        DriverStyle::Standard => (0.3, 0.28, 2.6),
        DriverStyle::Aggressive => (0.12, 0.16, 2.2),
        DriverStyle::SlowReaction => (0.4, 0.36, 2.9),
    }
}

// A lane section boundary need not be the end of a merging lane. Trace
// parallel continuations only while the route and lateral relation are clear.
#[derive(Clone, Copy)]
enum LaneDrop {
    Current(f64),
    Adjacent(f64),
}

impl RoadNetwork {
    fn lane_drop(&self, current: usize, adjacent: usize, lookahead: f64) -> Option<LaneDrop> {
        let mut a = &self.driving_lanes[current];
        let mut b = &self.driving_lanes[adjacent];
        let left = a.left_adjacent_lane == Some(adjacent);
        let mut end = a.length;
        let mut adjacent_end = b.length;
        // Bound traversal even on cyclic roads with very short sections.
        for _ in 0..16 {
            if a.is_junction_lane || b.is_junction_lane {
                break;
            }
            let mut here = self.motor_successors(a);
            let mut there = self.motor_successors(b);
            let (i, j) = match (here.next(), there.next()) {
                (None, Some(_)) => return Some(LaneDrop::Current(end)),
                (Some(_), None) => return Some(LaneDrop::Adjacent(adjacent_end)),
                (Some(i), Some(j)) if i != j && end < lookahead => (i, j),
                _ => break,
            };
            if here.next().is_some()
                || there.next().is_some()
                || a.signal_group.is_some()
                || b.signal_group.is_some()
            {
                break;
            }
            a = &self.driving_lanes[i];
            b = &self.driving_lanes[j];
            let neighbor = if left {
                a.left_adjacent_lane
            } else {
                a.right_adjacent_lane
            };
            if neighbor != Some(j) {
                break;
            }
            end += a.length;
            adjacent_end += b.length;
            if end > lookahead {
                break;
            }
        }
        None
    }
}

impl LaneChangeMemory {
    fn approach(&mut self, speed: f64, dt: f64) {
        self.cooperation = None;
        self.merge_stop = None;
        self.lookahead_speed =
            speed + (self.lookahead_speed - speed).max(0.0) * (1.0 - 0.1 * dt).max(0.0);
    }

    fn merge_seconds(self, remaining: f64, dt: f64) -> f64 {
        (remaining / (2. * self.lookahead_speed.max(1e-6))).max(dt)
    }

    fn merge_range(self, left: bool, length_with_gap: f64) -> f64 {
        let horizon = if left { 20.0 } else { 10.0 };
        horizon * self.lookahead_speed + 2.0 * length_with_gap
    }

    fn prefer_right(&mut self, dt: f64, seconds: f64, acceptance: f64) -> bool {
        // LC2013 quantizes its running score towards zero before each decision.
        // At default settings 5 s of unrestricted driving exhausts the threshold.
        self.keep_right = (self.keep_right * 100_000.0).floor() * 0.00001
            + dt * (2.0 * (seconds / acceptance).clamp(0.0, 1.0) / 5.0);
        self.keep_right > 2.0
    }

    pub(super) fn speed_cap(self) -> f64 {
        self.cooperation.unwrap_or(f64::INFINITY)
    }
}

pub(super) fn driver_parameters(
    params: TrafficModelParams,
    profile: DriverProfile,
) -> TrafficModelParams {
    TrafficModelParams {
        time_headway_s: params.time_headway_s * profile.headway_scale,
        max_accel: params.max_accel * profile.accel_scale,
        comfort_decel: params.comfort_decel * profile.accel_scale,
        ..params
    }
}

#[derive(Default)]
pub(super) struct Neighbors {
    pub ahead: Option<Occupant>,
    behind: Option<Occupant>,
}

/// Use the same standstill spacing in the sampled decision and the
/// live reservation. A pair already queued on the outside of a bend
/// occupies a shorter arc on the inside. Project both ends of that
/// interval without relaxing the absolute bumper clearance.
pub(super) fn shared_spacing(
    lane: &DirectedLane,
    target: &DirectedLane,
    s: f64,
    body: f64,
    gap: f64,
) -> f64 {
    let required = body + gap;
    let projected = if s >= required {
        lane.parallel_station(target, s) - lane.parallel_station(target, s - required)
    } else {
        required
    };
    (projected.min(required) - 0.01).max(body + super::traffic::FOLLOW_CLEARANCE_M)
}

impl Neighbors {
    // A follower midway through a merge can already be queued behind us
    // in *both* lanes. Its current leader is unchanged by our departure.
    // Requiring a second acceleration buffer in that case locks both cars
    // at their standstill spacing forever. Keep the actual bumper gap,
    // allowing for slightly different stationing on parallel curves.
    fn shared_queue(
        &self,
        source: &Self,
        frame: &super::native::Frame,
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

    fn observed_gap_safe(
        &self,
        target: &DirectedLane,
        vehicle: &Vehicle,
        frame: &super::native::Frame,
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

    pub(super) fn at(lane: &[Occupant], vehicle_id: u64, at: f64) -> Self {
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
    fn target_gap(
        target: &DirectedLane,
        network: &RoadNetwork,
        occupants: &LaneOccupants,
        vehicle_id: u64,
        at: f64,
    ) -> Self {
        let mut gap = Self::at(&occupants[target.index], vehicle_id, at);
        if !target.predecessors.is_empty() && gap.behind.is_none() && at < 60. {
            for (upstream, offset) in approaches(network, target, 60. - at) {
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
        gap
    }

    pub(super) fn leader(&self, station: f64, cruise: f64) -> (f64, f64) {
        self.ahead.map_or((f64::INFINITY, cruise), |(_, s, speed)| {
            (s - station, speed)
        })
    }
}

impl World {
    fn consecutive_changes(&self, path: &[usize]) -> usize {
        path.windows(2)
            .take_while(|pair| {
                self.map
                    .lane_permissions
                    .openings(pair[0], pair[1])
                    .next()
                    .is_some()
            })
            .count()
    }

    /// When the next lane is only an intermediate one, finish this
    /// shift before the next queue's waiting point. Completing at its
    /// last legal start instead can leave two drivers stopped abreast
    /// with no dashed line left to pass each other.
    pub(super) fn next_merge(&self, car: &Vehicle, target: usize) -> Option<NextMerge> {
        let trip = car.motor_trip()?;
        let path = trip
            .pending_suffix()
            .or_else(|| trip.remaining().get(1..))?;
        if path.len() < 2 || path[0] != target {
            return None;
        }
        let net = self.network();
        let rules = &self.map.lane_permissions;
        let next = rules.deadline(net, path, car.merge_target())?;
        let length = car.dimensions(self.config).0;
        let wait = rules.planned_wait(
            net,
            path,
            &next,
            length + self.traffic_model_params().min_gap_m,
        );
        let lane = &net.driving_lanes[target];
        let end = self
            .change_limit(lane, &net.driving_lanes[next.target], length)
            .min(next.end);
        let preferred = self.preferred_launch(car, path, &next, end, &[]);
        // The static reservation includes two extra metres for rolling
        // starts. A driver who has to stop between shifts can use that
        // margin, but the full second sweep must still fit.
        let reserve = MIN_SWEEP_M + MERGE_BUFFER_M;
        let source = &net.driving_lanes[car.lane_index];
        Some(NextMerge {
            target: next.target,
            wait: lane.parallel_station(source, wait.min(preferred)),
            last: lane.parallel_station(source, (end - reserve).max(next.last_start)),
        })
    }

    /// The static lane graph budgets a standing start. A vehicle placed
    /// at speed can already be past its last physically usable launch.
    /// Ask routing for a later opening (possibly on a subsequent circuit)
    /// without moving the vehicle, changing its speed or crossing paint.
    pub(super) fn missed_launch(
        &self,
        car: &Vehicle,
        path: &[usize],
        stop: Option<(usize, f64)>,
    ) -> Option<f64> {
        if self.traffic_model() != TrafficModelPreset::MovaraNative || car.speed <= 0. {
            return None;
        }
        let net = self.network();
        let permissions = &self.map.lane_permissions;
        let window = permissions.deadline(net, path, stop)?;
        let braking = self.config.native_driver.braking;
        let grip = self.effective_friction_at(car.pose.position);
        // While speed exceeds the sweep rate, lateral progress is time
        // limited. Distance travelled in excess of that rate cannot be
        // used to complete a slow sweep later. Integrating the relative
        // speed accounts for pressure rise as well as tire grip.
        let duration = Timing::reference(car.driver_profile.style)
            .duration
            .max(Timing::reference(DriverStyle::Standard).duration);
        let rate = MIN_SWEEP_M / duration;
        let excess =
            braking.stopping_distance(grip, (car.speed - rate).max(0.), car.brake_fraction)?;
        let params = driver_parameters(self.traffic_model_params(), car.driver_profile);
        // Allow the same speed build-up during signalling as the
        // admission check, even when the sweep is the limiting term.
        let surge = 0.5 * params.max_accel * SIGNAL_LEAD_S.powi(2);
        let lead = car.speed * SIGNAL_LEAD_S + MERGE_BUFFER_M;
        let mut need = MIN_SWEEP_M + surge + lead.max(excess + rate * SIGNAL_LEAD_S);
        // A placed car beside a curb call may need to stop completely
        // while a bus leaves the bay. None of that braking distance
        // counts toward the lateral sweep. Reserve a standing launch
        // before the call, even if the dashed stripe continues past it.
        if stop.is_some_and(|(lane, _)| lane == window.target) {
            let stop = braking.stopping_distance(grip, car.speed, car.brake_fraction)?;
            need = need.max(stop + MIN_SWEEP_M + surge + MERGE_BUFFER_M);
        }
        let mut end = window.end;
        if permissions.deadline(net, &path[1..], stop).is_some()
            && let Some(edge) = permissions
                .openings(path[0], window.target)
                .find(|w| w.first_start == window.first_start)
        {
            // The following shift can start from rest, as in next_merge.
            end = edge
                .end
                .min(end + MIN_CHANGE_ROOM_M - MIN_SWEEP_M - MERGE_BUFFER_M);
        }
        (car.s_along_lane + need > end).then_some(window.last_start + 1e-5)
    }

    // Space for a standing start, including the indicator lead-in. The
    // compiled deadline already accounts for MIN_CHANGE_ROOM_M per shift.
    // This extra distance only moves the point where a bus waits for a
    // gap. It must not invalidate a short but legal opening.
    pub(super) fn preferred_launch(
        &self,
        car: &Vehicle,
        path: &[usize],
        window: &crate::network::lane_permissions::MergeWindow,
        end: f64,
        traffic: &[Occupant],
    ) -> f64 {
        let length = car.dimensions(self.config).0;
        let last = (end - MIN_CHANGE_ROOM_M).max(window.first_start);
        let extra = preferred_sweep(length) + MERGE_BUFFER_M - MIN_CHANGE_ROOM_M;
        // On a short block moving the queue upstream can leave the rear
        // of a bus in the preceding junction, with no sightline back
        // along the receiving lane. Keep the original launch there.
        if extra <= 0. || last - window.first_start < extra + length {
            return last;
        }
        let initial =
            (last - extra * self.consecutive_changes(path) as f64).max(window.first_start + length);
        if car.s_along_lane < initial - 1. || car.speed > 2. {
            return initial;
        }
        // Two opposing queues can stop abreast at their respective
        // preferred launches. Creep past a stationary neighbour within
        // the extra space, keeping the full sweep for this change. Gap
        // acceptance and the hard deadline remain unchanged.
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let target = &self.map.network.driving_lanes[window.target];
        let at = lane.parallel_station(target, car.s_along_lane);
        if traffic
            .iter()
            .any(|&(_, s, v)| v < 0.5 && (s - at).abs() < length + MIN_SWEEP_M)
        {
            initial.max((car.s_along_lane + 1.5).min(last - extra))
        } else {
            initial
        }
    }

    /// A bend or a diagonal follower can hide the rear of the receiving
    /// lane. Move the head of the queue forward *in its current lane* to let
    /// the following car straighten. Keep the observation and gap tests.
    pub(super) fn improve_merge_view(
        &self,
        car: &Vehicle,
        frame: &super::native::Frame,
        window: &crate::network::lane_permissions::MergeWindow,
        aim: f64,
        traffic: &[Occupant],
    ) -> f64 {
        let station = car.s_along_lane;
        let length = car.dimensions(self.config).0;
        let limit = window.wait_at().min(window.last_start);
        if aim >= limit || station < aim - 0.5 {
            return aim;
        }
        let farther = (aim + length).min(limit);
        if let Some(open) = self.exchange_space(car, frame, traffic) {
            return open.min(limit).max(aim);
        }
        // Once rolling, finish this short advance without repeatedly
        // switching between the two braking targets.
        if station > aim + 1e-6 {
            return farther;
        }
        let lanes = &self.network().driving_lanes;
        let target = &lanes[window.target];
        let at = lanes[car.lane_index].parallel_station(target, station);
        let Some(time) = frame.time else { return aim };
        let age = self.scenario.event_time - time;
        if car.stopped_s < 1.5
            || age > MAX_VIEW_AGE_S
            // A stopped vehicle well behind us gains space when we
            // advance. Do not close on a queue ahead or pull alongside it.
            || traffic.iter().any(|&(_, s, v)| {
                v < 2. && s >= at - length && s < at + 3. * length
            })
        {
            return aim;
        }
        let timing = self.change_timing(car, window.target);
        let params = driver_parameters(self.traffic_model_params(), car.driver_profile);
        let rear = at
            - length
            - params.min_gap_m
            - rear_lookback(
                target.speed_limit_at(at),
                car.speed,
                age,
                timing.horizon(),
                params.time_headway_s,
            );
        if frame
            .lane_views
            .iter()
            .any(|v| v.lane == window.target && v.rear < at && v.rear > rear + 1e-9)
        {
            farther
        } else {
            aim
        }
    }

    pub(super) fn apparent_decel(&self, car: &Vehicle) -> f64 {
        let params = if car.is_cyclist() {
            super::cyclists::parameters()
        } else {
            driver_parameters(self.traffic_model_params(), car.driver_profile)
        };
        params.comfort_decel * self.effective_friction_at(car.pose.position)
    }

    // A trip specifies which lane to reach. Within a continuous legal opening
    // the driver decides when to start looking for a gap. Do not pass up an
    // earlier opening across a solid line, or postpone an explicit merge.
    fn prepare_trip_change(
        &self,
        car: &Vehicle,
        occupants: &LaneOccupants,
        target: usize,
        horizon: f64,
    ) -> bool {
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let path = car.motor_trip().unwrap().remaining();
        let window = self
            .map
            .lane_permissions
            .deadline(&self.map.network, path, car.merge_target())
            .unwrap();
        let s = car.s_along_lane;
        if lane.merge_into.is_some()
            || s < window.first_start
            || !lane.permits_motor_interval(s, window.last_start.max(s))
        {
            return true;
        }
        // Estimate approach speed even when starting from rest. Reserve
        // signalling, gap search, and the cooldown before each extra shift.
        let profile = car.driver_profile;
        let approach = car
            .speed
            .max(self.config.cruise_speed_mps.min(lane.speed_limit_at(s)));
        let shifts = self.consecutive_changes(path);
        let lookahead = horizon
            + profile.reaction_delay_s
            + 4. * profile.headway_scale
            + (shifts.saturating_sub(1) as f64) * (COOLDOWN_S + horizon);
        let prepare = (approach * lookahead).max(2. * MIN_CHANGE_ROOM_M);
        if window.last_start - s <= prepare {
            return true;
        }
        // Only the driver's own view can bring the decision forward.
        let other = &self.map.network.driving_lanes[target];
        [(lane.index, s), (target, lane.parallel_station(other, s))]
            .into_iter()
            .any(|(index, at)| {
                Neighbors::at(&occupants[index], car.id, at)
                    .ahead
                    .is_some_and(|(_, pos, speed)| speed < 0.5 * approach && pos - at <= prepare)
            })
    }

    /// Report the stationary body whose clearance was checked along the
    /// entire sweep so the live reservation can verify the same observation.
    pub(super) fn plan_lane_change(
        &self,
        vehicle: &mut Vehicle,
        occupants: &LaneOccupants,
        signals: &JunctionSignalController,
        view: Option<&super::native::Frame>,
        dt: f64,
        requested: Option<usize>,
    ) -> Result<Option<super::lateral::Body>, CoreError> {
        let params = driver_parameters(self.traffic_model_params(), vehicle.driver_profile);
        let grip = self.effective_friction_at(vehicle.pose.position);
        let sumo = self.traffic_model().sumo_driver(params, grip);
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        if sumo.is_none()
            || vehicle.is_cyclist()
            || vehicle.lane_change.is_some()
            || (lane.left_adjacent_lane.is_none() && lane.right_adjacent_lane.is_none())
        {
            vehicle.lc2013 = LaneChangeMemory::default();
        } else {
            vehicle.lc2013.approach(vehicle.speed, dt);
        }
        if vehicle.is_cyclist() || vehicle.lane_change.is_some() || vehicle.lateral.is_some() {
            return Ok(None);
        }
        let adjacent = [lane.left_adjacent_lane, lane.right_adjacent_lane];
        let adjacent = adjacent
            .into_iter()
            .flatten()
            .map(|index| &self.map.network.driving_lanes[index]);
        let style = vehicle.driver_profile.style;
        let (politeness, threshold, _) = maneuver(style);
        let planned = vehicle
            .planned_change(&self.map.network)
            .or(lane.merge_into);
        let default_timing = if view.is_some() {
            planned.map_or_else(
                || Timing::preferred(style, vehicle.speed, 3.5),
                |target| self.change_timing(vehicle, target),
            )
        } else {
            Timing::reference(style)
        };
        let station = vehicle.s_along_lane;
        let speed = vehicle.speed;
        let horizon = default_timing.horizon();
        let permitted = |target: &DirectedLane| {
            self.may_change_lane(
                vehicle,
                target.index,
                self.change_timing(vehicle, target.index),
            )
        };
        let remaining = lane.length - station;
        let is_approach = |lane: &DirectedLane| {
            lane.successors
                .iter()
                .any(|&index| self.map.network.driving_lanes[index].is_junction_lane)
        };

        if requested.is_none()
            && vehicle.planned_successor.is_none()
            && (25.0..=60.0).contains(&remaining)
            && adjacent
                .clone()
                .any(|target| permitted(target) && is_approach(target))
        {
            let mut routes: Vec<_> = std::iter::once(lane)
                .chain(adjacent.clone().filter(|target| permitted(target)))
                .flat_map(|lane| self.map.network.motor_successors(lane))
                .filter(|&index| {
                    self.map.network.driving_lanes[index].is_junction_lane
                        && !self.map.network.driving_lanes[index].bicycle_only
                })
                .collect();
            routes.sort_unstable();
            routes.dedup();
            if routes.iter().any(|index| !lane.successors.contains(index)) {
                let mut rng = DeterministicRng::from_seed_and_entity(lane.index as u64, vehicle.id);
                vehicle.planned_successor =
                    Some(routes[(rng.next_u64() % routes.len() as u64) as usize]);
            }
        }
        // An open boundary ends a trip. An ending lane with a legal
        // parallel continuation instead needs space to wait for a gap.
        let dropping = lane.merge_into.is_some()
            || sumo.is_some()
                && !lane.is_junction_lane
                && remaining >= MIN_CHANGE_ROOM_M
                && self.map.network.motor_successors(lane).next().is_none()
                && adjacent.clone().any(|target| {
                    let target_s = lane.parallel_station(target, station);
                    !target.bicycle_only
                        && target.length - target_s >= TARGET_ROOM_M
                        && !target.is_junction_lane
                        && target.can_traverse_from(target_s)
                        && !is_approach(target)
                        && self.map.network.motor_successors(target).next().is_some()
                        && self.may_change_lane(vehicle, target.index, default_timing)
                });
        // Explicit advance merges use the last permitted window in the motion planner.
        if dropping && lane.merge_into.is_none() {
            vehicle.lc2013.merge_stop = Some((remaining - MERGE_RESERVE_M).max(0.0));
        }
        if vehicle.lane_change_cooldown_s > 0.0
            || vehicle.departure_delay_s.is_some()
            || remaining < MIN_CHANGE_ROOM_M
        {
            return Ok(None);
        }
        if view.is_some()
            && let Some(target) = vehicle.planned_change(&self.map.network)
            && !self.prepare_trip_change(vehicle, occupants, target, horizon)
        {
            return Ok(None);
        }
        let carla_tm = self.traffic_model() == crate::TrafficModelPreset::CarlaTm;
        let (politeness_scale, threshold_scale) = if carla_tm {
            // Preserve the CarlaTm calibration at its default aggression of 1.4.
            (0.63, 0.7)
        } else {
            (1.0, 1.0)
        };
        let politeness = politeness * (politeness_scale / params.lane_change_aggression);
        let threshold = threshold * (threshold_scale / params.lane_change_aggression);
        // During a mandatory merge the longitudinal planner already stops
        // short of both lane ends while lateral motion completes.
        if !dropping
            && vehicle.planned_change(&self.map.network).is_none()
            && remaining < speed * horizon + 7.0
        {
            return Ok(None);
        }
        let here = Neighbors::at(&occupants[lane.index], vehicle.id, station);
        let dimensions = vehicle.dimensions(self.config);
        let length = dimensions.0;
        let desired = |lane: &DirectedLane, car: &Vehicle, s: f64| {
            let limit = self.signals.lane_signs[lane.index].limit_at(lane, s);
            if carla_tm && !car.is_cyclist() {
                car.carla_tm_cruise(limit, params.speed_diff_pct)
            } else {
                limit.min(self.config.cruise_speed_mps * car.driver_profile.speed_scale)
            }
        };
        let source_cruise = desired(lane, vehicle, station);
        let source_gap = here.leader(station, source_cruise).0;
        // Native drivers estimate follower behavior using their own profile
        // and sampled kinematics. Other presets know each driver's profile.
        let predict = |state: Occupant, lane: &DirectedLane, front: Option<Occupant>| {
            let (id, position, velocity) = state;
            let profile_id = if view.is_some() { vehicle.id } else { id };
            let car = self.vehicle_by_id(profile_id).expect("known lane occupant");
            let cruise = desired(lane, car, position);
            let grip = self.effective_friction_at(car.pose.position);
            let mut p = if car.is_cyclist() {
                super::cyclists::parameters()
            } else {
                driver_parameters(self.traffic_model_params(), car.driver_profile)
            };
            let model = if car.is_cyclist() {
                TrafficModelPreset::IdmStandard
            } else {
                self.traffic_model()
            };
            let own_length = view
                .and_then(|f| f.observed_length(id))
                .unwrap_or_else(|| car.dimensions(self.config).0);
            let lead = front.map(|(id, s, v)| {
                let other = if view.is_some() {
                    None
                } else {
                    self.vehicle_by_id(id)
                };
                let other_length = view
                    .and_then(|f| f.observed_length(id))
                    .unwrap_or_else(|| other.map_or(length, |o| o.dimensions(self.config).0));
                let clearance = 0.5 * (own_length + other_length);
                Leader {
                    gap: s - position - clearance,
                    speed: v,
                    apparent_decel: other
                        .map_or(p.comfort_decel * grip, |o| self.apparent_decel(o)),
                }
            });
            let gap = lead.map_or(f64::INFINITY, |l| l.gap);
            let relative = velocity - lead.map_or(cruise, |l| l.speed);
            let driver = model.sumo_driver(p, grip);
            let accel = if model == TrafficModelPreset::CarlaTm {
                p.min_gap_m = car.carla_tm_margin(p.min_gap_m);
                let effective = TrafficModelParams {
                    comfort_decel: p.comfort_decel * grip,
                    ..p
                };
                let (id, v) = front.map_or((0, cruise), |(id, _, v)| (id, v));
                let (speed, _) = car.carla_tm_controller().drive(
                    velocity,
                    cruise,
                    (gap, v, id),
                    f64::INFINITY,
                    effective,
                    dt,
                );
                (speed - velocity) / dt
            } else if let Some(driver) = driver
                && model == TrafficModelPreset::Krauss
            {
                (driver
                    .follow(Integration::Ballistic, velocity, cruise, lead, dt)
                    .speed
                    - velocity)
                    / dt
            } else {
                p.compute_idm_acceleration(velocity, cruise, gap, relative, grip)
            };
            let mut required = p.min_gap_m.max(1.0) + relative.max(0.0) * 0.6;
            if let (Some(driver), Some(lead)) = (driver, lead) {
                required =
                    required.max(driver.secure_gap(velocity, lead.speed, lead.apparent_decel));
            }
            (
                accel,
                gap >= required && accel >= -p.comfort_decel * grip,
                lead,
            )
        };
        let current = (vehicle.id, station, speed);
        let source_accel = predict(current, lane, here.ahead).0;
        let stalled = view.is_none()
            && here.ahead.is_some_and(|(id, s, _)| {
                s - station - length <= 30.0
                    && self
                        .vehicle_by_id(id)
                        .is_some_and(|car| car.stopped_s >= STOPPED_S)
            });
        let color_stop = |target: &DirectedLane| {
            view.map_or_else(
                || red_or_yellow(target, signals),
                |v| v.red_or_yellow(target),
            )
        };
        let hazard_gap = self.hazard_distance(
            view,
            self.map.network.sample_lane_pose(lane.index, station)?,
            dimensions,
        );
        let blocked = stalled || hazard_gap <= 30.0;
        // Brake first if the front would reach the obstruction during
        // signalling or before even a low-speed sweep can clear the lane.
        if view.is_some()
            && (hazard_gap < speed * default_timing.signal + 0.75 * MIN_SWEEP_M
                || speed.powi(2) >= 3. * params.comfort_decel * grip * hazard_gap)
        {
            return Ok(None);
        }
        let current_red = color_stop(lane);
        let lookahead =
            station + vehicle.lc2013.merge_range(true, length + params.min_gap_m) + speed * dt;
        let mut best = None;
        for target in adjacent {
            // A steady stream can otherwise starve a stopped merge queue.
            // Make room for its front vehicle only, when a comfortable
            // stop is still possible. The joining driver checks both gaps
            // independently. A sampled driver cannot see the wait timer.
            if target.merge_into == Some(lane.index)
                && view.is_none()
                && let Some(&(id, s, _)) = occupants[target.index]
                    .iter()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                && let Some(joining) = self.vehicle_by_id(id)
                && joining.stopped_s > 0.
                && joining.lane_change.is_none()
                && joining.accident.is_none()
                && joining.carla_tm_lane_changes()
                && self.may_change_lane(
                    joining,
                    lane.index,
                    self.change_timing(joining, lane.index),
                )
            {
                let ahead = target.parallel_station(lane, s) - station;
                let clearance =
                    0.5 * (length + joining.dimensions(self.config).0) + params.min_gap_m;
                let room = ahead - clearance;
                if room >= speed * speed / (2. * params.comfort_decel * grip)
                    && here.ahead.is_none_or(|(_, next, _)| next - station > ahead)
                {
                    vehicle.lc2013.merge_stop = Some(room);
                }
            }
            // Follow the selected path through a taper. A second lateral
            // manoeuvre here would reserve a third lane while the two
            // converging paths are already sharing pavement.
            if lane.taper_lane.is_some()
                || target.taper_lane.is_some()
                || target.merge_into.is_some()
                || lane.merge_into.is_some_and(|i| i != target.index)
            {
                continue;
            }
            let target_s = lane.parallel_station(target, station);
            let projected = (vehicle.id, target_s, speed);
            let drop = sumo.and_then(|_| {
                self.map
                    .network
                    .lane_drop(lane.index, target.index, lookahead)
            });
            if let Some(driver) = sumo
                && let Some(LaneDrop::Adjacent(end)) = drop
                && !is_approach(lane)
                && !target.bicycle_only
                && target.can_traverse_from(target_s)
                && !current_red
                && let Some((id, s, v)) = Neighbors::at(&occupants[target.index], vehicle.id,target_s).ahead
                // A car processed earlier may already have reserved our lane.
                // Normal following will handle it in the longitudinal pass.
                && here.ahead.is_none_or(|front| front.0 != id)
                && let Some(joining) = self.vehicle_by_id(id)
                && joining.lane_change.is_none()
                && joining.planned_successor.is_none()
                && joining.departure_delay_s.is_none()
                && !color_stop(target)
                && !joining.is_cyclist()
                && joining.lane_index == target.index
                && joining.lane_change_cooldown_s <= dt
                && (target.left_adjacent_lane == Some(lane.index)
                    || target.right_adjacent_lane == Some(lane.index))
                && Neighbors::at(&occupants[lane.index], joining.id, target.parallel_station(lane,s))
                    .behind
                    .is_some_and(|other| other.0 == vehicle.id)
            {
                // Reconstruct the request from the same immutable snapshot as
                // the joining driver. Do not depend on vehicle iteration order.
                let join_timing = self.change_timing(joining, lane.index);
                let join_horizon = join_timing.horizon();
                let mut memory = joining.lc2013;
                memory.approach(v, dt);
                let room = target.length - s - v * dt;
                let joining_s = target.parallel_station(lane, s);
                let gap = joining_s - station - 0.5 * (length + joining.dimensions(self.config).0);
                let lead_b = self.apparent_decel(joining);
                let enough_room = room >= 7.0 + v * join_horizon
                    || (end == target.length && room >= MIN_CHANGE_ROOM_M);
                if enough_room
                    && self.may_change_lane(joining, lane.index, join_timing)
                    && end - s - v * dt
                        < memory.merge_range(
                            target.left_adjacent_lane == Some(lane.index),
                            length + params.min_gap_m,
                        )
                {
                    let (_, front_safe, front) = predict((id, joining_s, v), lane, here.ahead);
                    let seconds = memory.merge_seconds(end - s, dt);
                    let model = self
                        .traffic_model()
                        .sumo_driver(
                            driver_parameters(self.traffic_model_params(), joining.driver_profile),
                            self.effective_friction_at(joining.pose.position),
                        )
                        .expect("SUMO vehicle");
                    // Forecast a possible slowdown even when the two drivers
                    // are still travelling side by side.
                    let plan = model.merge_speed(v, end - s, seconds, front, dt);
                    // Even side-by-side vehicles can start opening a gap.
                    // The actual lane change still requires both secure gaps.
                    let joining = Leader {
                        gap,
                        speed: v,
                        apparent_decel: lead_b,
                    };
                    let advice = if gap < driver.secure_gap(speed, v, lead_b) {
                        driver.yield_speed(speed, joining, plan, seconds, dt)
                    } else if !front_safe {
                        Some(driver.preserve_gap_speed(speed, source_cruise, joining, plan, dt))
                    } else {
                        None
                    };
                    if let Some(cap) = advice {
                        vehicle.lc2013.cooperation = Some(cap.min(vehicle.lc2013.speed_cap()));
                    }
                }
            }
            let timing = if planned == Some(target.index) || view.is_none() {
                default_timing
            } else {
                self.preferred_change(vehicle, target.index)
            };
            let horizon = timing.horizon();
            if requested.is_some_and(|i| i != target.index)
                || !self.may_change_lane(vehicle, target.index, timing)
                || !target.can_traverse_from(target_s)
                || target.length - target_s < TARGET_ROOM_M
                || (vehicle.planned_change(&self.map.network) != Some(target.index)
                    && (matches!(drop, Some(LaneDrop::Adjacent(_)))
                        || (target.successors.is_empty() && !lane.successors.is_empty())
                        || (is_approach(lane) && !is_approach(target))))
            {
                continue;
            }
            let target_red = color_stop(target);
            let merge = !is_approach(target)
                && vehicle.planned_successor.is_none()
                && !target_red
                && !current_red
                && matches!(drop, Some(LaneDrop::Current(end))
                    if end - station - speed * dt < vehicle.lc2013.merge_range(
                        lane.left_adjacent_lane == Some(target.index), length + params.min_gap_m));
            let required = requested == Some(target.index)
                || lane.merge_into == Some(target.index)
                || merge
                || vehicle.planned_successor.is_some_and(|index| {
                    !lane.successors.contains(&index) && target.successors.contains(&index)
                }) && (25.0..=60.0).contains(&remaining);
            if !required
                && (vehicle
                    .planned_successor
                    .is_some_and(|index| !target.successors.contains(&index))
                    || (remaining < 60.0 && (current_red || target_red)))
            {
                continue;
            }
            let target_pose = self.map.network.sample_lane_pose(target.index, target_s)?;
            if self.hazard_distance(view, target_pose, dimensions) <= 30.0 {
                continue;
            }
            let neighbors =
                Neighbors::target_gap(target, &self.map.network, occupants, vehicle.id, target_s);
            let yielding = view.and_then(|frame| {
                self.yielding_neighbour(vehicle, target.index, neighbors.behind, frame)
            });
            let queued = yielding.is_some()
                || required
                    && view.is_some_and(|frame| {
                        neighbors.shared_queue(
                            &here,
                            frame,
                            vehicle,
                            (lane, target),
                            length,
                            params.min_gap_m,
                        )
                    });
            if let Some(frame) = view
                && !neighbors.observed_gap_safe(target, vehicle, frame, self, horizon, queued)
            {
                continue;
            }
            let cruise = desired(target, vehicle, target_s);
            let front_gap = neighbors.leader(target_s, cruise).0;
            let (target_accel, front_safe, lead) = predict(projected, target, neighbors.ahead);
            if merge
                && let Some(LaneDrop::Current(end)) = drop
                && let Some(driver) = sumo
            {
                let seconds = vehicle.lc2013.merge_seconds(end - station, dt);
                let plan = driver.merge_speed(speed, end - station, seconds, lead, dt);
                let urgent = end - station
                    <= vehicle.lc2013.lookahead_speed * (horizon + params.time_headway_s)
                        + 2.0 * (length + params.min_gap_m);
                // In continuous lateral motion an equal-speed parallel car
                // is not a leader yet. Wait for urgency before dropping back.
                if !front_safe
                    && (urgent || lead.is_some_and(|front| front.gap >= 0. || front.speed < speed))
                {
                    vehicle.lc2013.cooperation = Some(plan.min(vehicle.lc2013.speed_cap()));
                }
                if neighbors.behind.is_some_and(|(id, s, v)| {
                    let rear_length = self
                        .vehicle_by_id(id)
                        .map_or(length, |c| c.dimensions(self.config).0);
                    v >= speed && target_s - s < 0.5 * (length + rear_length)
                }) && urgent
                {
                    let decel = (params.comfort_decel * grip)
                        .min(vehicle.lc2013.lookahead_speed / (2.0 * horizon));
                    let limit = (speed - decel * dt).max(0.0);
                    vehicle.lc2013.cooperation = Some(limit.min(vehicle.lc2013.speed_cap()));
                    continue;
                }
            }
            if !front_safe {
                continue;
            }
            let mut new_follower_delta = 0.0;
            if let Some(follower) = neighbors.behind {
                let (after, rear_safe, rear_lead) = predict(follower, target, Some(projected));
                // Reserving this lane immediately makes us the follower's
                // leader. Leave room for its next ballistic step as well.
                let rear_step = (follower.2 + 0.5 * after * dt).max(0.) * dt;
                if (!rear_safe && !queued)
                    || (merge
                        && rear_lead.is_some_and(|lead| {
                            lead.gap < rear_step + super::traffic::FOLLOW_CLEARANCE_M
                        }))
                {
                    continue;
                }
                new_follower_delta = after - predict(follower, target, neighbors.ahead).0;
            }
            let old_follower_delta = here.behind.map_or(0.0, |follower| {
                predict(follower, lane, here.ahead).0 - predict(follower, lane, Some(current)).0
            });
            let incentive = target_accel - source_accel
                + politeness * (new_follower_delta + old_follower_delta);
            let bypass = blocked
                && front_gap > source_gap.min(hazard_gap + length).min(30.0)
                && neighbors
                    .ahead
                    .is_none_or(|(_, s, v)| v >= 1.5 || s - target_s - length > 30.0);
            let mut keep_right = false;
            if let Some(driver) = sumo
                && lane.right_adjacent_lane == Some(target.index)
                && lane.road_s_direction * f64::from(lane.key.lane_id) < 0.0
                && !lane.is_junction_lane
                && !target.is_junction_lane
                && !current_red
                && !target_red
                && speed > 0.0
                && source_cruise > 0.0
                && cruise >= source_cruise - 5.0 / 3.6
                && target.length - target_s
                    > 2.0
                        * (10.0 * vehicle.lc2013.lookahead_speed
                            + 2.0 * (length + params.min_gap_m))
            {
                let acceptance = 7.0
                    * (source_cruise / self.signals.lane_signs[lane.index].limit_at(lane, station))
                    * speed.max(1.0);
                let brake = source_cruise
                    * (params.time_headway_s + source_cruise / (2.0 * params.comfort_decel * grip));
                let free = (target.length - brake).max(0.0);
                let mut seconds = free / source_cruise;
                if let Some(front) = lead
                    && front.speed < source_cruise
                {
                    let secure =
                        driver.secure_gap(source_cruise, front.speed, front.apparent_decel);
                    seconds =
                        seconds.min((front.gap - secure).min(free) / (source_cruise - front.speed));
                }
                keep_right = vehicle.lc2013.prefer_right(dt, seconds, acceptance);
            }
            if self.signals.lane_signs[lane.index].keep_right(station) && !required && !bypass {
                if lane.right_adjacent_lane != Some(target.index) {
                    continue;
                }
                keep_right = front_gap > speed * params.time_headway_s + params.min_gap_m
                    && target_accel >= -params.comfort_decel;
            }
            let priority = if required {
                2
            } else if bypass {
                1
            } else {
                0
            };
            // A free leader and its follower used to signal together:
            // the leader's only incentive was that the follower could
            // accelerate in its absence. Require a real speed advantage
            // for a discretionary pass, and let a starting queue settle.
            if view.is_some()
                && priority == 0
                && !keep_right
                && (speed < 2.
                    || target_accel <= source_accel
                    || (cruise <= source_cruise + 0.5
                        && here.ahead.is_none_or(|(_, _, v)| v >= source_cruise - 0.5)))
            {
                continue;
            }
            if (priority > 0 || keep_right || incentive > threshold)
                && best.is_none_or(|(old_priority, old_score, _, _, _)| {
                    priority > old_priority || (priority == old_priority && incentive > old_score)
                })
            {
                best = Some((priority, incentive, target.index, yielding, timing));
            }
        }
        if let Some((_, _, target_lane, yielding, timing)) = best {
            let Some(change) = self.prepare_change(vehicle, target_lane, timing, yielding, view)?
            else {
                return Ok(None);
            };
            vehicle.lc2013 = LaneChangeMemory::default();
            vehicle.lane_change = Some(change);
            return Ok(yielding);
        }
        Ok(None)
    }

    pub(super) fn vehicle_by_id(&self, id: u64) -> Option<&Vehicle> {
        [&self.traffic.vehicles, &self.traffic.cyclists]
            .into_iter()
            .find_map(|users| {
                users
                    .binary_search_by_key(&id, |car| car.id)
                    .ok()
                    .map(|index| &users[index])
            })
    }

    pub(super) fn hazard_distance(
        &self,
        view: Option<&super::native::Frame>,
        pose: Pose3,
        dimensions: (f64, f64, f64),
    ) -> f64 {
        self.nearest_hazard(view, pose, dimensions).0
    }

    pub(super) fn nearest_hazard(
        &self,
        view: Option<&super::native::Frame>,
        pose: Pose3,
        (length, width, height): (f64, f64, f64),
    ) -> (f64, Option<u64>) {
        view.map_or(&self.environment.hazards, |v| &v.hazards)
            .iter()
            .filter_map(|hazard| {
                hazard
                    .stop_distance(pose, length, width, height)
                    .map(|d| (d, Some(hazard.id)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .unwrap_or((f64::INFINITY, None))
    }
}

#[cfg(test)]
mod tests;
