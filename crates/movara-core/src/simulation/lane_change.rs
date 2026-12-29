mod courtesy;

pub(super) use courtesy::MergeRequest;

use crate::TrafficModelPreset;
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, normalize_angle};
use crate::signal::JunctionSignalController;
use crate::simulation::models::sumo::{Integration, Leader};
use crate::simulation::models::{DriverProfile, DriverStyle, TrafficModelParams};

use super::geometry::blend_point;
use super::traffic::{LaneOccupants, Occupant, red_or_yellow};
use super::{DirectedLane, LaneChange, RoadNetwork, Vehicle, World};

// Driver model clearances at launch, measured independently on each
// centerline. They are simulation parameters, not road design minima.
use crate::network::lane_permissions::{MERGE_BUFFER_M, MIN_CHANGE_ROOM_M, TARGET_ROOM_M};
const MERGE_RESERVE_M: f64 = MIN_CHANGE_ROOM_M + MERGE_BUFFER_M;
const SIGNAL_LEAD_S: f64 = 0.35;
const NATIVE_SIGNAL_S: f64 = 0.8;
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
        let horizon = native_duration(car) + NATIVE_SIGNAL_S;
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

// The reference is an urban change at 9 m/s. At higher speed use a
// shallower, longer sweep. At a crawl the minimum travel still binds.
// Freeze the duration at launch so braking cannot jump the lateral phase.
fn native_duration(car: &Vehicle) -> f64 {
    let urban = match car.driver_profile.style {
        DriverStyle::Cautious => 4.,
        DriverStyle::Standard => 3.6,
        DriverStyle::Aggressive => 3.15,
        DriverStyle::SlowReaction => 3.9,
    };
    urban + (0.06 * (car.speed - 9.)).clamp(-0.32, 1.15)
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
        let duration = maneuver(car.driver_profile.style)
            .2
            .max(maneuver(DriverStyle::Standard).2);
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
        let (duration, lead) = self.native_change_timing(car);
        let params = driver_parameters(self.traffic_model_params(), car.driver_profile);
        let rear = at
            - length
            - params.min_gap_m
            - rear_lookback(
                target.speed_limit_at(at),
                car.speed,
                age,
                duration + lead,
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

    // A short mandatory opening still needs a feasible launch after
    // waiting for a gap. Use the compact timing only for that opening.
    fn native_change_timing(&self, car: &Vehicle) -> (f64, f64) {
        let style = car.driver_profile.style;
        let duration = native_duration(car);
        let horizon = duration + NATIVE_SIGNAL_S;
        let lane = &self.map.network.driving_lanes[car.lane_index];
        if let Some(target) = car.planned_change(&self.map.network).or(lane.merge_into) {
            let window = car.motor_trip().and_then(|trip| {
                self.map.lane_permissions.deadline(
                    &self.map.network,
                    trip.remaining(),
                    car.merge_target(),
                )
            });
            let end = window.map_or(lane.length, |w| w.end);
            if end - car.s_along_lane < car.speed * horizon + TARGET_ROOM_M
                || !self.may_change_lane(car, target, horizon)
            {
                return (maneuver(style).2, SIGNAL_LEAD_S);
            }
        }
        (duration, NATIVE_SIGNAL_S)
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
        let (politeness, threshold, reference_duration) = maneuver(style);
        let (duration, signal_lead_s) = if view.is_some() {
            self.native_change_timing(vehicle)
        } else {
            (reference_duration, SIGNAL_LEAD_S)
        };
        let station = vehicle.s_along_lane;
        let speed = vehicle.speed;
        let horizon = duration + signal_lead_s;
        let permitted =
            |target: &DirectedLane| self.may_change_lane(vehicle, target.index, horizon);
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
                        && self.may_change_lane(vehicle, target.index, horizon)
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
            && (hazard_gap < speed * signal_lead_s + 0.75 * MIN_SWEEP_M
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
                && self.may_change_lane(joining, lane.index, horizon)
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
                let join_horizon = maneuver(joining.driver_profile.style).2 + SIGNAL_LEAD_S;
                let mut memory = joining.lc2013;
                memory.approach(v, dt);
                let room = target.length - s - v * dt;
                let joining_s = target.parallel_station(lane, s);
                let gap = joining_s - station - 0.5 * (length + joining.dimensions(self.config).0);
                let lead_b = self.apparent_decel(joining);
                let enough_room = room >= 7.0 + v * join_horizon
                    || (end == target.length && room >= MIN_CHANGE_ROOM_M);
                if enough_room
                    && self.may_change_lane(joining, lane.index, join_horizon)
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
            if requested.is_some_and(|i| i != target.index)
                || !self.may_change_lane(vehicle, target.index, horizon)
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
                && best.is_none_or(|(old_priority, old_score, _, _)| {
                    priority > old_priority || (priority == old_priority && incentive > old_score)
                })
            {
                best = Some((priority, incentive, target.index, yielding));
            }
        }
        if let Some((_, _, target_lane, yielding)) = best {
            // On a slow start, allow the rear axle to follow a shallow
            // arc so the outside corners stay clear of roadside objects.
            let length = vehicle.dimensions(self.config).0;
            let (sweep_m, runout) = if view.is_some() {
                let permissions = &self.map.lane_permissions;
                let end = permissions
                    .openings(lane.index, target_lane)
                    .find(|w| w.first_start <= station && station < w.end)
                    .map_or(lane.length, |w| w.end)
                    .min(self.change_limit(
                        lane,
                        &self.map.network.driving_lanes[target_lane],
                        length,
                    ));
                let end = vehicle
                    .motor_trip()
                    .and_then(|trip| {
                        permissions.deadline(
                            &self.map.network,
                            trip.remaining(),
                            vehicle.merge_target(),
                        )
                    })
                    .map_or(end, |w| w.end.min(end));
                let lead = speed * signal_lead_s + 0.5 * params.max_accel * signal_lead_s.powi(2);
                // During a rolling start the time limit binds first. Any
                // travel above sweep / duration in that phase cannot count
                // towards the distance-limited part after braking. Account
                // for the surplus before extending a compact manoeuvre.
                let room = end - station - lead - MERGE_BUFFER_M;
                let preferred = (length * 3.5).min(room);
                let surplus =
                    (speed - preferred / duration).max(0.).powi(2) / (2. * params.comfort_decel);
                let available = (room - surplus).max(MIN_SWEEP_M);
                (preferred.min(available).max(MIN_SWEEP_M), available)
            } else {
                (MIN_SWEEP_M, MIN_SWEEP_M)
            };
            let mut change = LaneChange {
                source_lane: lane.index,
                target_lane,
                progress: 0.0,
                duration_s: duration,
                signal_lead_s,
                sweep_m,
                steering_bias: 0.,
            };
            if let Some(frame) = view
                && (!change.plan_steering(self, vehicle, runout, yielding)?
                    || self.pedestrian_blocks_change(vehicle, change, frame, params.max_accel)?)
            {
                return Ok(None);
            }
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

impl LaneChange {
    /// At low speed the rear axle rolls behind the centre path. On a
    /// short opening the outside front corner can sweep across a median
    /// even if both lane centres have ample clearance. Check that envelope
    /// before signalling. Prefer the symmetric path whenever it fits.
    fn plan_steering(
        &mut self,
        world: &World,
        car: &Vehicle,
        runout: f64,
        yielding: Option<super::lateral::Body>,
    ) -> Result<bool, CoreError> {
        let (length, width, height) = car.dimensions(world.config);
        let footprint = crate::Footprint::Rectangle {
            length: length + 0.10,
            width: width + 0.10,
        };
        let start = car.s_along_lane + car.speed * self.signal_lead_s;
        let road = world.network();
        let room = (road.driving_lanes[self.source_lane].length - start).min(runout);
        let first = self.sweep();
        if room + 1e-7 < first {
            return Ok(false);
        }
        let wheelbase = car.wheelbase(length);
        // A compact weave may be infeasible for a long body even with
        // early steering. Use spare travel before the next solid line or
        // route deadline. Never start the least bad colliding trajectory.
        let mut previous = 0.;
        for scale in [1., 1.25, 1.6] {
            let sweep = (first * scale).min(room);
            if sweep <= previous + 1e-7 {
                break;
            }
            previous = sweep;
            let steps = (sweep / 0.5).ceil().max(20.) as usize;
            'profile: for bias in [0., 0.45, 0.62] {
                let mut prev = car.pose;
                let mut candidate = Self {
                    steering_bias: bias,
                    sweep_m: sweep,
                    ..*self
                };
                for i in 0..=steps {
                    candidate.progress = i as f64 / steps as f64;
                    let station = start + sweep * candidate.progress;
                    let mut pose = candidate.pose(road, station, 0., true)?;
                    pose.yaw = super::steering::rolling_yaw(prev, pose, wheelbase);
                    if world.map.static_overlap(pose, footprint, height).is_some()
                        || yielding.is_some_and(|body| {
                            // Include a lateral margin even at the instant
                            // the front corner first enters the other lane.
                            crate::contact::footprints_overlap(
                                footprint,
                                pose,
                                crate::Footprint::Rectangle {
                                    length: body.length + 0.8,
                                    width: body.width + 0.5,
                                },
                                body.pose,
                            )
                        })
                    {
                        continue 'profile;
                    }
                    prev = pose;
                }
                self.steering_bias = bias;
                self.sweep_m = sweep;
                return Ok(true);
            }
        }
        Ok(false)
    }

    // Progress is bounded by both time and distance. Accelerating faster
    // than this on a short approach can spend all remaining distance
    // before the lateral motion has finished. Leave a braking margin
    // without reducing the speed to zero while a crawl is still possible.
    pub(super) fn completion_speed(self, space: f64) -> f64 {
        let remaining = self.signal_lead_s + self.duration_s * (1. - self.progress);
        ((space - MERGE_BUFFER_M) / remaining.max(1e-6)).max(self.sweep() / self.duration_s)
    }

    pub(super) fn sweep(self) -> f64 {
        self.sweep_m.max(MIN_SWEEP_M)
    }

    // Integration and continuous contact detection must use exactly the
    // same progress, including partial steps at signal release or a stop.
    pub(super) fn at(self, motion: super::braking::Motion, t: f64, travel: f64) -> Self {
        let lead = self.signal_lead_s.min(t);
        let run = if lead > 0. {
            travel - motion.at(lead).travel_m
        } else {
            travel
        };
        let advance = ((t - lead) / self.duration_s).min(run.max(0.) / self.sweep());
        Self {
            progress: (self.progress + advance).min(1.),
            signal_lead_s: self.signal_lead_s - lead,
            ..self
        }
    }

    pub(super) fn target_station(self, network: &RoadNetwork, station: f64) -> f64 {
        network.driving_lanes[self.source_lane]
            .parallel_station(&network.driving_lanes[self.target_lane], station)
    }

    // At a crawl the path is determined by longitudinal travel alone.
    // After emergency braking, a straight projection may still point at
    // the obstruction even when the remaining lateral path is clear.
    pub(super) fn clear_at_crawl(
        self,
        world: &World,
        car: &Vehicle,
        frame: &super::native::Frame,
    ) -> Result<bool, CoreError> {
        let network = &world.map.network;
        let start = car.s_along_lane;
        let run = (1. - self.progress) * self.sweep();
        if self.signal_lead_s > 0. || start + run > network.driving_lanes[self.source_lane].length {
            return Ok(false);
        }
        let (length, width, height) = car.dimensions(world.config);
        let footprint = crate::Footprint::Rectangle {
            length: length + 0.4,
            width: width + 0.4,
        };
        let steps = (run / 0.15).ceil().max(1.) as usize;
        for i in 0..=steps {
            let d = run * i as f64 / steps as f64;
            let pose = Self {
                progress: (self.progress + d / self.sweep()).min(1.),
                ..self
            }
            .pose(network, start + d, 0., true)?;
            if frame
                .hazards
                .iter()
                .any(|h| h.overlaps(pose, footprint, height))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn pose(
        self,
        network: &RoadNetwork,
        station: f64,
        speed: f64,
        native: bool,
    ) -> Result<Pose3, CoreError> {
        let source = network.sample_lane_pose(self.source_lane, station)?;
        let target =
            network.sample_lane_pose(self.target_lane, self.target_station(network, station))?;
        // Blend with zero lateral velocity and acceleration at both lane boundaries.
        // Reparameterise the quintic without losing the zero speed and
        // acceleration at either end. The cubic remains strictly increasing
        // over [0,1] for every bias used by plan_steering.
        let u = self.progress;
        let b = self.steering_bias;
        let progress = u + b * u * (1. - u) * (2.25 - 2.5 * u);
        let rate = 1. + b * (2.25 - 9.5 * u + 7.5 * u * u);
        let weight = progress.powi(3) * (10.0 + progress * (6.0 * progress - 15.0));
        let slope = 30.0 * rate * (progress * (1.0 - progress)).powi(2);
        let (sin, cos) = source.yaw.sin_cos();
        let lateral = (target.position.y - source.position.y) * cos
            - (target.position.x - source.position.x) * sin;
        // d(offset)/ds stays finite through a stop and preserves the
        // vehicle's heading until it actually moves forward again.
        let heading = if native {
            (lateral * slope).atan2((speed * self.duration_s).max(self.sweep()))
        } else {
            (lateral * slope / self.duration_s).atan2(speed.max(3.))
        };
        Ok(Pose3 {
            position: blend_point(source.position, target.position, weight),
            yaw: normalize_angle(
                source.yaw + weight * normalize_angle(target.yaw - source.yaw) + heading,
            ),
            pitch: source.pitch + (target.pitch - source.pitch) * weight,
            roll: source.roll + (target.roll - source.roll) * weight,
        })
    }
}

impl World {
    pub(super) fn may_change_lane(&self, car: &Vehicle, target: usize, horizon: f64) -> bool {
        let lane = &self.map.network.driving_lanes[car.lane_index];
        if let Some(windows) = self.map.lane_permissions.merge_windows(lane.index) {
            let Some(window) = windows.iter().find(|w| {
                w.target == target
                    && car.s_along_lane >= w.first_start
                    && car.s_along_lane <= w.last_start
            }) else {
                return false;
            };
            // In the last opening, longitudinal planning already enforces
            // a stop before the next forbidden stripe. Earlier openings
            // and native actuators still require the full predicted sweep.
            if window.end == windows.last().unwrap().end
                && self.traffic_model() != crate::TrafficModelPreset::MovaraNative
            {
                return true;
            }
        }
        let other = &self.map.network.driving_lanes[target];
        if self.traffic_model() == crate::TrafficModelPreset::MovaraNative
            && [lane, other].iter().any(|l| {
                l.signal_junction_id.is_some()
                    || self.signals.lane_signs[l.index].stop_edge.is_some()
            })
        {
            // Geometric lane length includes the crossing. Reject a late
            // voluntary shift before its indicator comes on, also on green:
            // a change of phase must not strand the body between lanes.
            let lead = if horizon >= native_duration(car) {
                NATIVE_SIGNAL_S
            } else {
                SIGNAL_LEAD_S
            };
            let accel =
                driver_parameters(self.traffic_model_params(), car.driver_profile).max_accel;
            let run = car.speed * lead + 0.5 * accel * lead * lead + MIN_SWEEP_M + MERGE_BUFFER_M;
            if self.change_limit(lane, other, car.dimensions(self.config).0) - car.s_along_lane
                < run
            {
                return false;
            }
        }
        if self.map.lane_permissions.unrestricted(lane.index) {
            return true;
        }
        // Reserve enough longitudinal space for acceleration during signalling
        // and lateral motion, including a possible start from rest.
        let accel =
            super::lane_change::driver_parameters(self.traffic_model_params(), car.driver_profile)
                .max_accel;
        let travel = car.speed * horizon + 0.5 * accel * horizon * horizon;
        let rules = &self.map.lane_permissions;
        if rules.allows(lane, target, car.s_along_lane, travel) {
            return true;
        }
        // A native driver already braking for a mandatory merge may
        // have room to finish, even if full acceleration would put
        // them across the next stripe. Only the compact manoeuvre in
        // the route's final opening gets this alternative.
        if horizon < native_duration(car)
            && self.traffic_model() == TrafficModelPreset::MovaraNative
            && car.planned_change(self.network()) == Some(target)
            && let Some(trip) = car.motor_trip()
            && let Some(window) =
                rules.deadline(self.network(), trip.remaining(), car.merge_target())
            && car.s_along_lane >= window.first_start
            && car.s_along_lane <= window.last_start
        {
            let end = self.change_limit(
                lane,
                &self.network().driving_lanes[target],
                car.dimensions(self.config).0,
            );
            let mut finish = window.end;
            if let Some(next) = self.next_merge(car, target)
                && let Some(edge) = rules
                    .openings(lane.index, target)
                    .find(|w| w.first_start == window.first_start)
            {
                finish = finish.max(next.last.min(edge.end));
            }
            let room = finish.min(end) - car.s_along_lane;
            let lead = car.speed * SIGNAL_LEAD_S + 0.5 * accel * SIGNAL_LEAD_S.powi(2);
            let config = self
                .traffic
                .native_drivers
                .get(&car.id)
                .map_or(self.config.native_driver, |d| d.config(self));
            let grip = self.effective_friction_at(car.pose.position);
            return room >= lead + MIN_SWEEP_M + MERGE_BUFFER_M
                && config
                    .braking
                    .stopping_distance(grip, car.speed, car.brake_fraction)
                    .is_some_and(|stop| room >= stop + MERGE_BUFFER_M);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::simulation::braking::integrate;

    use crate::VehicleModel;

    #[test]
    fn native_sweep_takes_longer_at_speed_and_stalls_at_rest() {
        let (world, lane) = crate::simulation::two_lane_test_world();
        let mut car = world.vehicles()[0].clone();
        let mut last = 0.;
        for speed in [4., 9., 16., 28.] {
            car.speed = speed;
            let duration = native_duration(&car);
            assert!(duration > last);
            last = duration;
        }
        let stopped = integrate(Default::default(), 1., 0., 0., 0., 1.);
        let change = LaneChange {
            source_lane: lane,
            target_lane: world.network().driving_lanes[lane]
                .left_adjacent_lane
                .unwrap(),
            progress: 0.35,
            duration_s: last,
            signal_lead_s: 0.,
            sweep_m: 12.,
            steering_bias: 0.,
        };
        assert_eq!(change.at(stopped, 1., 0.).progress, change.progress);
    }

    #[test]
    fn a_short_signal_approach_ends_at_the_painted_line_in_both_lanes() {
        let (mut world, source) = crate::simulation::two_lane_test_world();
        let mut net = world.network().clone();
        let target = net.driving_lanes[source].left_adjacent_lane.unwrap();
        net.driving_lanes[target].signal_group = Some(crate::SignalGroup::EastWest);
        // The adjacent lane's stop line is much earlier, on the same deck.
        // A coincident line on the flyover should not close the lower lane.
        let line = |x: f64, z: f64| crate::network::PavementMark {
            id: "stripe".into(),
            name: String::new(),
            grade: 0.,
            contours: vec![],
            kind: crate::road_layout::PavementKind::StopLine,
            lane_index: Some(target),
            road_s: x,
            center: crate::Vec3::new(x, -1.75, z),
            heading: std::f64::consts::FRAC_PI_2,
            width: 0.4,
            length: 3.45,
        };
        net.view.pavement_marks.push(line(9.5, 7.));
        let high = net.lane_change_windows().unwrap();
        assert!(high[source].iter().any(|w| w.target == target));
        net.view.pavement_marks.push(line(9.5, 0.));
        let low = net.lane_change_windows().unwrap();
        assert!(low[source].iter().all(|w| w.target != target));
        assert!(low[target].iter().all(|w| w.target != source));
        // A dashed line does not entitle a driver to start a shift whose
        // minimum sweep and indicator lead-in would reach the crosswalk.
        world
            .set_traffic_model(crate::TrafficModelPreset::MovaraNative)
            .unwrap();
        std::sync::Arc::make_mut(&mut world.signals.lane_signs)[target].stop_edge = Some(35.);
        let mut car = world.vehicles()[0].clone();
        car.lane_index = source;
        car.speed = 6.;
        car.s_along_lane = 3.;
        assert!(world.may_change_lane(&car, target, 4.4));
        car.s_along_lane = 20.;
        assert!(!world.may_change_lane(&car, target, 4.4));
    }

    #[test]
    fn a_short_merge_unwinds_the_front_corner_before_the_median() {
        let mut world = merge_queue(2, 3.4, &[(VehicleModel::ModelY, -2, 48., -1, None)]);
        let mut net = world.network().clone();
        net.static_objects.push(crate::StaticObject {
            kind: crate::StaticKind::Median,
            start: [42., 0., 0.],
            end: Some([64., 0., 0.]),
            width: 0.14,
            height: 1.,
        });
        world.map = std::sync::Arc::new(crate::CompiledMap::new(net).unwrap());
        let car = &world.vehicles()[0];
        let source_lane = car.lane_index;
        let target_lane = world.network().driving_lanes[source_lane]
            .left_adjacent_lane
            .unwrap();
        let mut change = LaneChange {
            source_lane,
            target_lane,
            duration_s: 3.,
            signal_lead_s: 0.,
            sweep_m: 9.,
            progress: 0.,
            steering_bias: 0.,
        };
        assert!(change.plan_steering(&world, car, 9., None).unwrap());
        assert!(change.steering_bias > 0.);
        let (length, width, height) = car.dimensions(world.config);
        let mut pose = car.pose;
        for i in 1..=180 {
            change.progress = i as f64 / 180.;
            let mut p = change
                .pose(world.network(), 48. + change.progress * 9., 2.5, true)
                .unwrap();
            p.yaw = super::super::steering::rolling_yaw(pose, p, car.wheelbase(length));
            assert!(
                world
                    .map
                    .static_overlap(p, crate::Footprint::Rectangle { length, width }, height)
                    .is_none()
            );
            pose = p;
        }
    }

    #[test]
    fn a_lane_change_never_commits_to_the_least_intrusive_collision() {
        // A fixed barrier separates two traffic lanes with a break at
        // the far end. The shortest path still crosses the barrier.
        let mut world = merge_queue(2, 3.4, &[(VehicleModel::ModelY, -2, 48., -1, None)]);
        let mut net = world.network().clone();
        net.static_objects.push(crate::StaticObject {
            kind: crate::StaticKind::Barrier,
            start: [42., -3.4, 0.],
            end: Some([51.4, -3.4, 0.]),
            width: 0.18,
            height: 1.,
        });
        world.map = std::sync::Arc::new(crate::CompiledMap::new(net).unwrap());
        let car = &world.vehicles()[0];
        let source_lane = car.lane_index;
        let mut change = LaneChange {
            source_lane,
            target_lane: world.network().driving_lanes[source_lane]
                .left_adjacent_lane
                .unwrap(),
            duration_s: 3.,
            signal_lead_s: 0.,
            sweep_m: 9.,
            progress: 0.,
            steering_bias: 0.,
        };
        let initial = change;
        assert!(!change.plan_steering(&world, car, 9., None).unwrap());
        assert_eq!(initial, change);
        assert!(change.plan_steering(&world, car, 22., None).unwrap());
        assert!(change.sweep() > 9.);
    }

    fn merge_queue(
        count: i32,
        width: f64,
        cars: &[(VehicleModel, i32, f64, i32, Option<f64>)],
    ) -> World {
        queue_on(count, width, "<line/>", cars)
    }

    fn queue_on(
        count: i32,
        width: f64,
        geometry: &str,
        cars: &[(VehicleModel, i32, f64, i32, Option<f64>)],
    ) -> World {
        use crate::simulation::population::{Location, PlacedVehicle, Population};
        use crate::{WorldConfig, parse_xodr};
        let lanes = (-count..=-1)
            .rev()
            .map(|id| {
                format!(
                    r#"
            <lane id="{id}" type="driving">
            <width sOffset="0" a="{width}" b="0" c="0" d="0"/>
            <roadMark sOffset="0" type="broken" laneChange="both"/>
            <roadMark sOffset="128.8" type="solid" laneChange="none"/>
            </lane>"#
                )
            })
            .collect::<String>();
        let doc = parse_xodr(&format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
            <road id="main" length="175" junction="-1">
            <type s="0" type="town"><speed max="50" unit="km/h"/></type>
            <planView><geometry s="0" x="0" y="0" hdg="0" length="175">{geometry}</geometry></planView>
            <lanes><laneSection s="0"><right>{lanes}</right></laneSection></lanes></road></OpenDRIVE>"#)).unwrap();
        let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
        let key = |id| {
            net.driving_lanes
                .iter()
                .find(|l| l.key.lane_id == id)
                .unwrap()
                .key
                .clone()
        };
        let car = |model, lane, x, exit| {
            let index = net
                .driving_lanes
                .iter()
                .find(|l| l.key.lane_id == lane)
                .unwrap()
                .index;
            let point = net.sample_lane_pose(index, x).unwrap().position;
            PlacedVehicle {
                name: format!("{model:?} {x}"),
                model: Some(model),
                start: Location {
                    key: key(lane),
                    x: point.x,
                    y: point.y,
                },
                exit: Some(key(exit)),
                speed_mps: 0.,
                headsign: None,
                stops: None,
                curb_stop: None,
            }
        };

        let pop = Population {
            vehicles: cars
                .iter()
                .map(|&(model, lane, x, exit, via)| {
                    let mut v = car(model, lane, x, exit);
                    v.stops = via.map(|x| {
                        vec![crate::simulation::demand::FlowStop {
                            name: None,
                            at: Location {
                                key: key(exit),
                                x,
                                y: width * (exit as f64 + 0.5),
                            },
                            seconds: 0.,
                            next_headsign: None,
                        }]
                    });
                    v
                })
                .collect(),
            ..Default::default()
        };
        let cfg = WorldConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            ..Default::default()
        };
        World::new_with_population(net, cfg, 11, vec![], &pop, (vec![], 20)).unwrap()
    }

    #[test]
    fn a_yielding_bus_still_blocks_the_first_half_of_a_crossing_sweep() {
        let world = merge_queue(
            2,
            3.35,
            &[
                (VehicleModel::Passat, -2, 48., -1, None),
                (VehicleModel::HigerA10, -1, 46.5, -2, None),
            ],
        );
        let car = &world.vehicles()[0];
        let bus = &world.vehicles()[1];
        let observed = super::super::lateral::Body::observed(bus, world.config);
        let mut change = LaneChange {
            source_lane: car.lane_index,
            target_lane: bus.lane_index,
            progress: 0.,
            duration_s: 3.6,
            signal_lead_s: 0.,
            sweep_m: 9.,
            steering_bias: 0.,
        };
        // Both endpoints clear the bus, but the inside rear corner
        // passes through its nose. There is no room for a longer arc.
        let initial = change;
        assert!(
            !change
                .plan_steering(&world, car, 9., Some(observed))
                .unwrap()
        );
        assert_eq!(change, initial);
        assert!(change.plan_steering(&world, car, 9., None).unwrap());
    }

    #[test]
    fn stopped_drivers_can_exchange_lanes_with_a_partial_longitudinal_overlap() {
        // Two queues each need the opposite lane. Both leading cars
        // stopped near the last dashed stripe, 2.5 m apart lengthwise.
        for van in [false, true] {
            assert_stopped_exchange(van);
        }
    }

    fn assert_stopped_exchange(van: bool) {
        let mut world = merge_queue(
            3,
            3.35,
            &[
                (VehicleModel::QinPlusEV, -2, 88., -3, None),
                (VehicleModel::CaoCao60, -3, 85.5, -2, None),
                (VehicleModel::ModelY, -2, 80.8, -3, None),
                (VehicleModel::Passat, -3, 78.3, -2, None),
            ],
        );
        if van {
            // The tall body covers the target-lane sample alongside
            // the front car. Only the lane beyond the nose is visible.
            let cars = &mut world.traffic.vehicles;
            cars[0].vehicle_model = Some(VehicleModel::Passat);
            cars[1].vehicle_model = None;
            cars[1].vehicle_body = Some(crate::VehicleBody::DeliveryVan);
            cars[2].vehicle_model = Some(VehicleModel::QinPlusEV);
            cars[3].vehicle_model = Some(VehicleModel::D1);
        }
        let lane = world.traffic.vehicles[0].lane_index;
        let target = world.traffic.vehicles[1].lane_index;
        let at = world
            .map
            .lane_permissions
            .openings(lane, target)
            .next()
            .unwrap()
            .wait_at();
        let length = |i: usize| world.traffic.vehicles[i].dimensions(world.config).0;
        let spacing = |i| 2. + 0.5 * (length(i) + length(i + 2));
        let offsets = [0., 2.5, spacing(0), 2.5 + spacing(1)];
        for (v, back) in world.traffic.vehicles.iter_mut().zip(offsets) {
            v.s_along_lane = at - back;
            v.pose = world
                .map
                .network
                .sample_lane_pose(v.lane_index, v.s_along_lane)
                .unwrap();
        }
        for dt in [0.05, 0.025, 0.1] {
            let mut trial = world.clone();
            for _ in 0..(50. / dt) as usize {
                trial.step(dt).unwrap();
                assert!(
                    trial.impacts().is_empty(),
                    "contact at {dt}: {:?}",
                    trial.impacts()
                );
                assert!(
                    trial
                        .vehicles()
                        .iter()
                        .all(|v| v.s_along_lane < 128.8 || v.lane_change.is_none())
                );
            }
            assert!(
                trial.vehicles().is_empty(),
                "exchange stalled at {dt}, van={van}: {:?}",
                trial
                    .vehicles()
                    .iter()
                    .map(|v| (v.id, v.lane_index, v.s_along_lane, v.speed, v.lane_change))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_queued_pair_can_move_to_the_inside_of_a_curve_together() {
        // Two cars wait on a curved diversion at the usual
        // 2 m bumper gap, the second already occupying both lanes. At
        // the same road stations the inner arc is about 33 cm shorter.
        let mut world = queue_on(
            3,
            3.55,
            r#"<arc curvature="-0.01282051282"/>"#,
            &[
                (VehicleModel::ModelY, -2, 104., -3, None),
                (VehicleModel::ModelY, -2, 97.203, -3, None),
            ],
        );
        let cars = &mut world.traffic.vehicles;
        let lane = cars[0].lane_index;
        let target = world.map.network.driving_lanes[lane]
            .right_adjacent_lane
            .unwrap();
        let at = world
            .map
            .lane_permissions
            .openings(lane, target)
            .next()
            .unwrap()
            .wait_at();
        for (car, s) in cars.iter_mut().zip([at, at - 6.797]) {
            car.s_along_lane = s;
            car.pose = world.map.network.sample_lane_pose(lane, s).unwrap();
        }
        cars[1].lane_change = Some(LaneChange {
            source_lane: lane,
            target_lane: target,
            progress: 0.0184,
            duration_s: 4.,
            signal_lead_s: 0.,
            sweep_m: 9.,
            steering_bias: 0.,
        });
        for dt in [0.05, 0.025, 0.1] {
            let mut trial = world.clone();
            for _ in 0..(35. / dt) as usize {
                trial.step(dt).unwrap();
                assert!(trial.impacts().is_empty(), "{:?}", trial.impacts());
            }
            assert!(trial.vehicles().is_empty(), "blocked queue at {dt}");
        }
    }

    #[test]
    fn a_bus_can_leave_a_queue_when_its_follower_has_begun_the_opposite_shift() {
        // The westbound bus needs three changes
        // before the solid line at 128.8 m. The two cars moving in
        // the opposite direction across it need the curb at 71.39 m.
        // The second vehicle has just started its sweep. The third
        // cannot launch until the second vacates the middle lane.
        let curb = Some(71.392795);
        let mut world = merge_queue(
            4,
            3.4,
            &[
                (VehicleModel::HigerA10, -4, 68.43, -1, None),
                (VehicleModel::ModelY, -3, 58.7865, -4, curb),
                (VehicleModel::QinPlusEV, -2, 46.392795, -4, curb),
                (VehicleModel::Xingyuan, -3, 52.3205, -3, None),
                (VehicleModel::Gl8, -4, 51.7785, -4, None),
            ],
        );
        let actors = &mut world.traffic.vehicles;
        actors[0].driver_profile.style = DriverStyle::Aggressive;
        actors[1].driver_profile.style = DriverStyle::Cautious;
        actors[1].lane_change = Some(LaneChange {
            source_lane: actors[1].lane_index,
            target_lane: actors[0].lane_index,
            progress: 0.03781,
            duration_s: 4.,
            signal_lead_s: 0.,
            sweep_m: 9.,
            steering_bias: 0.,
        });
        actors[1].pose.position.y -= 0.00173;
        actors[1].pose.yaw = -0.02176;
        actors[1].course = Some(-0.015);
        actors[1].steering_angle = 0.013516;
        for dt in [0.05, 0.025, 0.1] {
            let mut trial = world.clone();
            for _ in 0..(50. / dt) as usize {
                trial.step(dt).unwrap();
                assert!(trial.impacts().is_empty(), "{:?}", trial.impacts());
            }
            assert!(trial.vehicles().is_empty(), "blocked swap at {dt}");
        }
    }

    #[test]
    fn a_bus_with_its_nose_in_front_can_open_a_gap_beside_a_short_bay() {
        // A fast arrival brakes to a standstill beside the bus. Its
        // centre is then 2 m ahead, but the bus's bumper still leads.
        let mut world = merge_queue(
            4,
            3.4,
            &[
                (VehicleModel::HigerA10, -4, 56.392795, -1, None),
                (VehicleModel::ModelY, -3, 56.392795, -4, Some(71.392795)),
            ],
        );
        world.traffic.vehicles[1].speed = 8.;
        for dt in [0.025, 0.05, 0.1] {
            let mut trial = world.clone();
            let mut passed = [false; 2];
            for _ in 0..(64. / dt) as usize {
                trial.step(dt).unwrap();
                assert!(trial.impacts().is_empty(), "step {dt}");
                for car in trial.vehicles() {
                    let i = car.id as usize - 1;
                    let limit = [128.8, 71.392795][i];
                    if !passed[i] && car.s_along_lane >= limit {
                        assert!(car.lane_change.is_none());
                        let key = &trial.network().driving_lanes[car.lane_index].key;
                        assert_eq!(key.lane_id, [-1, -4][i]);
                        passed[i] = true;
                    }
                }
            }
            assert_eq!(passed, [true; 2], "missed deadline at step {dt}");
            assert!(
                trial.vehicles().is_empty(),
                "blocked interchange at step {dt}"
            );
        }
    }

    #[test]
    fn a_diagonal_follower_must_not_freeze_the_next_mandatory_change() {
        let mut world = merge_queue(
            3,
            3.35,
            &[
                (VehicleModel::QinPlusEV, -2, 107.99, -1, None),
                (VehicleModel::D1, -3, 101.3975, -1, None),
                (VehicleModel::Gl8, -2, 94.23, -1, None),
            ],
        );
        // In this queue, the second vehicle
        // has traversed 84% of its sweep from the outside lane. The
        // third is still signalling. The first cannot see past them.
        let actors = &mut world.traffic.vehicles;
        let middle = actors[0].lane_index;
        let left = world.map.network.driving_lanes[middle]
            .left_adjacent_lane
            .unwrap();
        for (i, target, progress) in [(1, middle, 0.84), (2, left, 0.)] {
            let car = &mut actors[i];
            car.lane_change = Some(LaneChange {
                source_lane: car.lane_index,
                target_lane: target,
                progress,
                duration_s: 3.6,
                signal_lead_s: 0.,
                sweep_m: 9.,
                steering_bias: 0.,
            });
        }
        actors[1].pose.position.y = actors[0].pose.position.y - 0.107;
        actors[1].pose.yaw = 0.404;
        actors[1].course = Some(0.202);
        for dt in [0.025, 0.05, 0.1] {
            let mut trial = world.clone();
            let mut advanced = false;
            for _ in 0..(48. / dt) as usize {
                trial.step(dt).unwrap();
                assert!(trial.impacts().is_empty(), "{:?}", trial.impacts());
                let Some(front) = trial.vehicles().first() else {
                    break;
                };
                if front.id == 1 && front.lane_change.is_none() && front.lane_index == middle {
                    advanced |= front.s_along_lane > 108.5;
                }
            }
            assert!(
                advanced && trial.vehicles().is_empty(),
                "queue did not clear at step {dt}"
            );
        }
    }

    #[test]
    fn a_blind_launch_uses_only_the_spare_room_in_the_current_lane() {
        let (mut world, lane) = crate::simulation::two_lane_test_world();
        let target = world.network().driving_lanes[lane]
            .left_adjacent_lane
            .unwrap();
        // The receiving lane continues upstream, out of mirror range.
        std::sync::Arc::get_mut(&mut world.map)
            .unwrap()
            .network
            .driving_lanes[target]
            .predecessors
            .push(lane);
        let aim = 5.7;
        let window = crate::network::lane_permissions::MergeWindow {
            target,
            first_start: 0.,
            last_start: 9.,
            end: 21.,
        };
        let mut car = world.vehicles()[0].clone();
        car.lane_index = lane;
        car.s_along_lane = aim;
        car.speed = 0.;
        car.stopped_s = 3.;
        let mut frame = crate::simulation::native::Frame::default();
        frame.time = Some(world.scenario.event_time);
        frame.lane_views.push(LaneView {
            lane: target,
            rear: -16.,
            front: 25.,
        });
        let advance = |f: &crate::simulation::native::Frame, traffic: &[Occupant]| {
            world.improve_merge_view(&car, f, &window, aim, traffic)
        };
        assert_eq!(advance(&frame, &[]), 8.);
        assert_eq!(advance(&frame, &[(8, 10., 0.)]), aim);
        // Improving the view is not permission to start shifting.
        assert!(!Neighbors::default().observed_gap_safe(
            &world.network().driving_lanes[target],
            &car,
            &frame,
            &world,
            4.4,
            false
        ));
        frame.lane_views[0].rear = -120.;
        assert_eq!(advance(&frame, &[]), aim);
    }

    #[test]
    fn equal_visibility_across_a_seam_is_not_a_blind_spot() {
        let station = 28.900040619547866;
        let margin = 7.219;
        let lookback = rear_lookback(60. / 3.6, 0.00003104920488647302, 0., 4.8, 1.5);
        let view = LaneView {
            lane: 1,
            rear: station - (margin + lookback),
            front: station + 8.,
        };
        assert!(view.covers(station - margin - lookback, station + margin));
        assert!(view.covers(view.rear.next_down(), view.front.next_up()));
        assert!(!view.covers(view.rear - 1e-6, view.front));
        assert!(!view.covers(view.rear, view.front + 1e-6));
    }

    #[test]
    fn a_late_merge_leaves_time_to_finish_before_the_stop_line() {
        let mut change = LaneChange {
            source_lane: 0,
            target_lane: 1,
            progress: 0.,
            signal_lead_s: 0.5,
            duration_s: 3.,
            sweep_m: 12.,
            steering_bias: 0.,
        };
        let mut distance = 18.5;
        assert!((change.completion_speed(distance) - 5.).abs() < 1e-8);
        for _ in 0..70 {
            let speed = change.completion_speed(distance);
            let motion = integrate(Default::default(), 1., speed, 0., 0., 0.05);
            let travel = motion.at(0.05).travel_m;
            change = change.at(motion, 0.05, travel);
            distance -= travel;
        }
        assert!((distance - MERGE_BUFFER_M).abs() < 1e-8);
        assert!(change.progress > 0.99999);
        change.progress = 0.98;
        assert!(change.completion_speed(0.5) > 0.);
    }
}
