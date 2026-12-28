//! Resolve physical contact after all native motion proposals are available.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{LaneChange, Pedestrian, RoadNetwork, Vehicle, World, braking, lane_velocity};
use crate::contact::PoseSample;
use crate::contact::{SweptEntity, interpolate_pose, pair_contact};
use crate::entity::{ContactId, EntityId, Footprint};
use crate::error::CoreError;
use crate::math::{Pose3, Vec2, Vec3, normalize_angle};

// Same time tolerance as the shared rotating-body CCD.
const SIMULTANEOUS_S: f64 = 1e-6;
const PATH_ERROR_M: f64 = 1e-5;

/// One contact onset. Positions are body centres projected onto the road.
/// Velocities are world-frame values immediately before any simultaneous stops.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContactImpact {
    pub id: ContactId,
    pub time_s: f64,
    pub first: u64,
    pub second: u64,
    pub first_position: Vec3,
    pub second_position: Vec3,
    pub first_velocity: Vec3,
    pub second_velocity: Vec3,
    /// First minus second, in m/s.
    pub relative_velocity: Vec3,
    pub relative_speed_mps: f64,
}

#[derive(Default)]
pub(super) struct ResolvedContacts {
    pub(super) impacts: Vec<ContactImpact>,
    pub(super) static_stops: BTreeMap<u64, crate::StaticContact>,
}

pub(super) struct DrivenPath {
    pub motion: braking::Motion,
    pub segments: Vec<(usize, f64, f64)>,
    pub change: Option<LaneChange>,
    pub lateral: Option<super::lateral::Excursion>,
}

impl DrivenPath {
    /// Roll the rear axle along the same centre path for both the proposed
    /// vehicle and each continuous-contact sample. Coarse host ticks get
    /// intermediate stations, so a long chord cannot cut across a turn.
    pub(super) fn heading(
        &self,
        network: &RoadNetwork,
        start: &Vehicle,
        end: Pose3,
        wheelbase: f64,
        t: f64,
    ) -> Result<f64, CoreError> {
        let mut from = start.pose;
        let mut i = 1;
        while i as f64 * 0.1 < t - 1e-10 {
            let mut mid = self.pose(network, start, i as f64 * 0.1)?;
            mid.yaw = super::steering::rolling_yaw(from, mid, wheelbase);
            from = mid;
            i += 1;
        }
        Ok(super::steering::rolling_yaw(from, end, wheelbase))
    }

    fn station(&self, start: &Vehicle, t: f64) -> (usize, f64, Option<LaneChange>) {
        let mut travel = self.motion.at(t).travel_m;
        if let Some(change) = self.change {
            let change = change.at(self.motion, t, travel);
            return (
                change.source_lane,
                start.s_along_lane + travel,
                Some(change),
            );
        }
        for &(lane, from, to) in &self.segments {
            if travel <= to - from {
                return (lane, from + travel, None);
            }
            travel -= to - from;
        }
        let &(lane, _, end) = self.segments.last().expect("missing native lane path");
        (lane, end, None)
    }

    fn pose(&self, network: &RoadNetwork, start: &Vehicle, t: f64) -> Result<Pose3, CoreError> {
        let (lane, s, change) = self.station(start, t);
        let station = s.min(network.driving_lanes[lane].length);
        if let Some(change) = change {
            change.pose(network, station, self.motion.at(t).speed, true)
        } else {
            let mut pose = network.sample_lane_pose(lane, station)?;
            if let Some(path) = self.lateral.filter(|p| p.active(lane, station)) {
                path.apply(&mut pose, station);
            }
            Ok(pose)
        }
    }

    fn samples(
        &self,
        network: &RoadNetwork,
        start: &Vehicle,
        radius: f64,
        wheelbase: f64,
        dt: f64,
    ) -> Result<Vec<PoseSample>, CoreError> {
        // Open exits disappear as soon as the available path runs out.
        let distance: f64 = self.segments.iter().map(|(_, a, b)| b - a).sum();
        let mut end = dt;
        if self.change.is_none() && self.motion.at(dt).travel_m > distance + 1e-9 {
            let mut lo = 0.;
            while end - lo > 1e-9 {
                let mid = end.midpoint(lo);
                if mid == lo || mid == end {
                    break;
                }
                if self.motion.at(mid).travel_m < distance {
                    lo = mid;
                } else {
                    end = mid;
                }
            }
        }
        let sample = |t| -> Result<PoseSample, CoreError> {
            let mut pose = self.pose(network, start, t)?;
            pose.yaw = self.heading(network, start, pose, wheelbase, t)?;
            Ok(PoseSample { t, pose })
        };
        let mut samples = vec![PoseSample {
            t: 0.,
            pose: start.pose,
        }];
        let mut pending = vec![sample(end)?];
        if let Some(stop) = self.motion.at(end).stop_time_s
            && stop > 0.
            && stop < end
        {
            pending.push(sample(stop)?);
        }
        // Keep curved paths and non-uniform braking close to the linear CCD
        // segments. Limit station spacing even when the midpoint lies on a chord.
        while let Some(right) = pending.pop() {
            let left = *samples.last().unwrap();
            let t = left.t.midpoint(right.t);
            if right.t - left.t > 1e-9 && t > left.t && t < right.t {
                let mid = sample(t)?;
                let linear = interpolate_pose(&[left, right], t);
                let error = magnitude(difference(mid.pose.position, linear.position))
                    + radius * normalize_angle(mid.pose.yaw - linear.yaw).abs();
                if error > PATH_ERROR_M
                    || self.motion.at(right.t).travel_m - self.motion.at(left.t).travel_m > 1.
                    || self.change.is_some_and(|change| {
                        right.t - left.t > 0.05 && left.t < change.signal_lead_s + change.duration_s
                    })
                {
                    pending.push(right);
                    pending.push(mid);
                    continue;
                }
            }
            samples.push(right);
        }
        Ok(samples)
    }
}

fn difference(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x - b.x, a.y - b.y, a.z - b.z)
}

fn magnitude(v: Vec3) -> f64 {
    v.x.hypot(v.y).hypot(v.z)
}

fn rate(a: Vec3, b: Vec3, dt: f64) -> Vec3 {
    let d = difference(a, b);
    Vec3::new(d.x / dt, d.y / dt, d.z / dt)
}

struct Body {
    sweep: SweptEntity,
    height: f64,
    // Bounds cover the entire step, including every possible stopped suffix.
    min: Vec3,
    max: Vec3,
    native_motor: bool,
    external: bool,
    is_ego: bool,
    released_from_ego: bool,
    can_stop: bool,
    velocity: Vec3,
    motion: Option<braking::Motion>,
    sampled_velocity: bool,
    stop: Option<(ContactId, f64, Vec3)>,
}

impl Body {
    fn new(id: u64, footprint: Footprint, height: f64, samples: Vec<PoseSample>) -> Self {
        let r = footprint.bounding_radius();
        let mut min = samples[0].pose.position;
        let mut max = min;
        for s in &samples {
            let p = s.pose.position;
            min.x = min.x.min(p.x - r);
            min.y = min.y.min(p.y - r);
            min.z = min.z.min(p.z);
            max.x = max.x.max(p.x + r);
            max.y = max.y.max(p.y + r);
            max.z = max.z.max(p.z + height);
        }
        let last = samples.last().unwrap();
        let velocity = rate(last.pose.position, samples[0].pose.position, last.t);
        Self {
            sweep: SweptEntity {
                id: EntityId(id),
                footprint,
                samples,
            },
            height,
            min,
            max,
            native_motor: false,
            external: false,
            is_ego: false,
            released_from_ego: false,
            can_stop: false,
            velocity,
            motion: None,
            sampled_velocity: false,
            stop: None,
        }
    }

    fn pose(&self, t: f64) -> Pose3 {
        interpolate_pose(&self.sweep.samples, t)
    }
    fn end(&self) -> f64 {
        self.sweep.samples.last().unwrap().t
    }
    fn id(&self) -> u64 {
        self.sweep.id.0
    }

    fn velocity_at(&self, t: f64) -> Vec3 {
        if self.sampled_velocity {
            // Lane station speed omits steering and lateral movement. Take the incoming
            // derivative of the actual interpolated trajectory.
            let s = &self.sweep.samples;
            let i = s.partition_point(|p| p.t < t).clamp(1, s.len() - 1);
            rate(
                s[i].pose.position,
                s[i - 1].pose.position,
                s[i].t - s[i - 1].t,
            )
        } else if let Some(motion) = self.motion {
            // Recover the incoming tangent from centre positions. The
            // body itself is angled across this tangent while turning.
            let knots = &self.sweep.samples;
            let i = knots.partition_point(|p| p.t < t).clamp(1, knots.len() - 1);
            let delta = difference(knots[i].pose.position, knots[i - 1].pose.position);
            let mut pose = self.pose(t);
            if delta.x.hypot(delta.y) > 1e-10 {
                pose.yaw = delta.y.atan2(delta.x);
            }
            lane_velocity(pose, motion.at(t).speed)
        } else {
            self.velocity
        }
    }

    fn freeze(&mut self, id: ContactId, t: f64, dt: f64) {
        if !self.can_stop {
            return;
        }
        let pose = self.pose(t);
        self.stop = Some((id, t, self.velocity_at(t)));
        self.sweep.samples.truncate(2);
        self.sweep.samples[0] = PoseSample { t: 0., pose };
        self.sweep.samples[1] = PoseSample { t: dt, pose };
        self.velocity = Vec3::ZERO;
        self.motion = None;
        self.sampled_velocity = false;
        self.can_stop = false;
    }

    fn contact(&self, b: &Self, start: f64) -> Option<f64> {
        if self.is_ego && b.released_from_ego || b.is_ego && self.released_from_ego {
            return None;
        }
        if !(self.native_motor || b.native_motor)
            || !(self.can_stop || b.can_stop || self.external || b.external)
            || self.min.y > b.max.y
            || b.min.y > self.max.y
            || self.min.z > b.max.z
            || b.min.z > self.max.z
        {
            return None;
        }
        let end = self.end().min(b.end());
        if end < start {
            return None;
        }
        let mut lo = start;
        while lo <= end {
            let next = |body: &Body| {
                let samples = &body.sweep.samples;
                samples
                    .get(samples.partition_point(|p| p.t <= lo))
                    .map_or(end, |s| s.t)
            };
            let hi = next(self).min(next(b)).min(end);
            if let Some(t) = self.segment_contact(b, lo, hi) {
                return Some(t);
            }
            if hi == end {
                break;
            }
            lo = hi;
        }
        None
    }

    fn segment_contact(&self, b: &Self, lo: f64, hi: f64) -> Option<f64> {
        let (a0, a1) = (self.pose(lo), self.pose(hi));
        let (b0, b1) = (b.pose(lo), b.pose(hi));
        let d0 = difference(a0.position, b0.position);
        let d1 = difference(a1.position, b1.position);
        let (mut enter, mut exit) = (lo, hi);
        // Intersect the time intervals where relative position projects
        // inside each slab, starting with the bodies' vertical extents.
        let mut clip = |from: f64, to: f64, min: f64, max: f64| {
            if from == to {
                return (min..=max).contains(&from).then_some(());
            }
            let crossing = |value: f64| lo + (hi - lo) * ((value - from) / (to - from));
            let (x, y) = (crossing(min), crossing(max));
            enter = enter.max(x.min(y));
            exit = exit.min(x.max(y));
            (enter <= exit).then_some(())
        };
        clip(d0.z, d1.z, -self.height, b.height)?;
        // With fixed orientations the four SAT axes are constant. This
        // also catches corner grazes that last less than a sampling interval.
        if let (
            Footprint::Rectangle {
                length: la,
                width: wa,
            },
            Footprint::Rectangle {
                length: lb,
                width: wb,
            },
        ) = (self.sweep.footprint, b.sweep.footprint)
            && a0.yaw == a1.yaw
            && b0.yaw == b1.yaw
        {
            let axes = |yaw: f64| {
                let (s, c) = yaw.sin_cos();
                [Vec2::new(c, s), Vec2::new(-s, c)]
            };
            let (u, v) = (axes(a0.yaw), axes(b0.yaw));
            for axis in u.into_iter().chain(v) {
                let radius = 0.5
                    * (la * axis.dot(u[0]).abs()
                        + wa * axis.dot(u[1]).abs()
                        + lb * axis.dot(v[0]).abs()
                        + wb * axis.dot(v[1]).abs());
                clip(axis.dot(d0.xy()), axis.dot(d1.xy()), -radius, radius)?;
            }
            return Some(enter);
        }
        pair_contact(&self.sweep, &b.sweep, enter, exit)
    }
}

fn linear_samples(from: Pose3, to: Pose3, dt: f64) -> Vec<PoseSample> {
    vec![
        PoseSample { t: 0., pose: from },
        PoseSample { t: dt, pose: to },
    ]
}

// The sweep order only culls pairs. Contact order depends on time and entity IDs.
fn resolve(bodies: &mut [Body], dt: f64, time_s: f64, next_id: u64) -> Vec<ContactImpact> {
    bodies.sort_unstable_by(|a, b| {
        a.min
            .x
            .total_cmp(&b.min.x)
            .then_with(|| a.id().cmp(&b.id()))
    });
    let mut impacts: Vec<ContactImpact> = Vec::new();
    let mut start = 0.;
    loop {
        let mut earliest = f64::INFINITY;
        let mut hits = Vec::new();
        for (i, a) in bodies.iter().enumerate() {
            for (j, b) in bodies.iter().enumerate().skip(i + 1) {
                if b.min.x > a.max.x {
                    break;
                }
                if let Some(t) = a.contact(b, start)
                    && t <= earliest + SIMULTANEOUS_S
                {
                    let (first, second) = if a.id() < b.id() { (i, j) } else { (j, i) };
                    // The external ego can drive away from an accident and
                    // strike it again. Continuing overlap is not a new hit.
                    if !a.can_stop
                        && !b.can_stop
                        && (t == start
                            || impacts.iter().any(|e| {
                                e.first == bodies[first].id() && e.second == bodies[second].id()
                            }))
                    {
                        continue;
                    }
                    earliest = earliest.min(t);
                    hits.push((t, first, second));
                }
            }
        }
        if hits.is_empty() {
            break;
        }
        hits.retain(|(t, _, _)| *t <= earliest + SIMULTANEOUS_S);
        hits.sort_unstable_by_key(|&(_, i, j)| (bodies[i].id(), bodies[j].id()));
        // Read every incoming velocity before freezing any member of the group.
        let offset = impacts.len();
        for &(_, i, j) in &hits {
            let (a, b) = (&bodies[i], &bodies[j]);
            let first_velocity = a.velocity_at(earliest);
            let second_velocity = b.velocity_at(earliest);
            let relative_velocity = difference(first_velocity, second_velocity);
            impacts.push(ContactImpact {
                id: ContactId(next_id + impacts.len() as u64),
                time_s: time_s + earliest,
                first: a.id(),
                second: b.id(),
                first_position: a.pose(earliest).position,
                second_position: b.pose(earliest).position,
                first_velocity,
                second_velocity,
                relative_velocity,
                relative_speed_mps: magnitude(relative_velocity),
            });
        }
        for ((_, i, j), impact) in hits.into_iter().zip(&impacts[offset..]) {
            bodies[i].freeze(impact.id, earliest, dt);
            bodies[j].freeze(impact.id, earliest, dt);
        }
        start = earliest;
    }
    impacts
}

impl World {
    /// Contacts that began during the most recent simulation step.
    pub fn impacts(&self) -> &[ContactImpact] {
        &self.contacts.last_impacts
    }

    /// Automatic actors stopped by physical scenery on the last tick.
    /// These contacts do not latch an accident or involve a second actor.
    pub fn static_stops(&self) -> &BTreeMap<u64, crate::StaticContact> {
        &self.contacts.static_stops
    }

    pub(super) fn resolve_impacts(
        &self,
        vehicles: &mut [Vehicle],
        cyclists: &mut [Vehicle],
        pedestrians: &mut [Pedestrian],
        paths: &BTreeMap<u64, DrivenPath>,
        dt: f64,
        mut controlled: Vec<PoseSample>,
    ) -> Result<ResolvedContacts, CoreError> {
        let mut static_stops = BTreeMap::new();
        let mut bodies = Vec::with_capacity(
            vehicles.len() + cyclists.len() + pedestrians.len() + self.environment.hazards.len(),
        );
        let external = self.ego.external_id();
        for car in vehicles.iter().chain(cyclists.iter()) {
            let start = self.vehicle_by_id(car.id).expect("missing initial vehicle");
            let (length, width, height) = car.dimensions(self.config);
            let footprint = Footprint::Rectangle { length, width };
            let path = paths.get(&car.id);
            let ego = Some(car.id) == external;
            let driving = ego && self.ego.mode == crate::ControlMode::ExternalControl;
            let mut samples = if driving {
                std::mem::take(&mut controlled)
            } else if let Some(path) = path {
                path.samples(
                    &self.map.network,
                    start,
                    footprint.bounding_radius(),
                    car.wheelbase(length),
                    dt,
                )?
            } else {
                let from = if ego {
                    self.ego.sweep.map_or(start.pose, |s| s.0)
                } else {
                    start.pose
                };
                linear_samples(from, car.pose, dt)
            };
            // Resolve the actual swept, rotating body, including the
            // final nose swing of a turn. Other traffic must see a stopped
            // body for the remainder of the tick. Controlled actors were
            // clipped by drive_ego and external physics owns its own pose.
            let mut clipped = false;
            if !ego
                && start.accident.is_none()
                && start.pose != car.pose
                && let Some(hit) = self.map.scenery.clip(
                    &mut samples,
                    footprint,
                    height,
                    None,
                    self.scenario.event_time,
                )
            {
                static_stops.insert(car.id, hit);
                clipped = true;
            }
            let mut body = Body::new(car.id, footprint, height, samples);
            body.native_motor = driving
                || (!ego
                    && !car.is_cyclist()
                    && self.traffic_model() == crate::TrafficModelPreset::MovaraNative);
            body.external = ego;
            body.is_ego = self.ego.entity_id.is_some_and(|id| id.0 == car.id);
            body.released_from_ego = self.contacts.cleared_contact_ids.contains(&car.id);
            body.can_stop = (!ego || driving) && start.accident.is_none();
            if ego {
                body.velocity = self
                    .ego
                    .sweep
                    .map_or_else(|| lane_velocity(car.pose, car.speed), |s| s.1);
            }
            body.motion = path.map(|p| p.motion);
            body.sampled_velocity = driving || clipped || path.is_some_and(|p| p.change.is_some());
            bodies.push(body);
        }
        let walkers: BTreeMap<_, _> = self.pedestrians.walkers.iter().map(|p| (p.id, p)).collect();
        for p in pedestrians.iter() {
            let start = walkers[&p.id];
            let driving = Some(p.id) == external;
            let samples = if driving {
                std::mem::take(&mut controlled)
            } else {
                linear_samples(start.pose, p.pose, dt)
            };
            let mut body = Body::new(p.id, p.footprint(), p.height(), samples);
            body.native_motor = driving;
            body.is_ego = driving;
            body.external = driving;
            body.sampled_velocity = driving;
            body.released_from_ego = self.contacts.cleared_contact_ids.contains(&p.id);
            body.can_stop = start.accident.is_none();
            bodies.push(body);
        }
        for h in self
            .environment
            .hazards
            .iter()
            .filter(|h| h.kind.is_blocking())
        {
            let mut hazard = Body::new(
                h.id,
                h.footprint(),
                h.height,
                linear_samples(h.pose, h.pose, dt),
            );
            hazard.released_from_ego = self.contacts.cleared_contact_ids.contains(&h.id);
            bodies.push(hazard);
        }
        let impacts = resolve(
            &mut bodies,
            dt,
            self.scenario.event_time,
            self.contacts.next_impact_id,
        );
        if impacts.is_empty() && static_stops.is_empty() {
            return Ok(ResolvedContacts::default());
        }
        let mut stopped = BTreeMap::new();
        for b in &bodies {
            let id = b.id();
            let accident = b.stop.map(|(contact, _, _)| contact);
            if let Some(hit) = static_stops.get(&id) {
                let t = (hit.time_s - self.scenario.event_time).clamp(0., dt);
                if b.stop.is_none_or(|(_, other, _)| t <= other) {
                    stopped.insert(id, (accident, t, b.pose(t), b.velocity_at(t)));
                    continue;
                }
                // An earlier collision already prevented reaching the solid.
                static_stops.remove(&id);
            }
            if let Some((_, t, incoming)) = b.stop {
                stopped.insert(id, (accident, t, b.pose(t), incoming));
            }
        }
        for car in vehicles.iter_mut().chain(cyclists) {
            let Some(&(id, t, pose, incoming)) = stopped.get(&car.id) else {
                continue;
            };
            let start = self.vehicle_by_id(car.id).unwrap();
            if self.ego.drives(car.id) {
                if let Some((lane, s)) = self.map.surface_near(pose.position) {
                    car.lane_index = lane;
                    car.s_along_lane = s;
                }
                car.brake_light = true;
            } else if let Some(path) = paths.get(&car.id) {
                let (lane, s, change) = path.station(start, t);
                car.lane_index = lane;
                car.s_along_lane = s.min(self.map.network.driving_lanes[lane].length);
                car.lane_change = change;
                if let Some(change) = change
                    && change.progress >= 1. - 1e-9
                {
                    car.lane_index = change.target_lane;
                    car.s_along_lane = change.target_station(&self.map.network, car.s_along_lane);
                    car.lane_change = None;
                }
                let sample = path.motion.at(t);
                car.apply_brake_sample(sample, self.scenario.event_time);
            } else if start.lane_index == car.lane_index {
                car.s_along_lane =
                    start.s_along_lane + (car.s_along_lane - start.s_along_lane) * (t / dt);
            } else {
                let remaining =
                    self.map.network.driving_lanes[start.lane_index].length - start.s_along_lane;
                let travel = (remaining + car.s_along_lane) * (t / dt);
                if travel < remaining {
                    car.lane_index = start.lane_index;
                    car.s_along_lane = start.s_along_lane + travel;
                } else {
                    car.s_along_lane = travel - remaining;
                }
            }
            car.realized_acceleration = if t > SIMULTANEOUS_S {
                rate(incoming, start.road_velocity(), t)
            } else {
                Vec3::ZERO
            };
            if let Some(id) = id {
                let impact = &impacts[(id.0 - self.contacts.next_impact_id) as usize];
                let other = if impact.first == car.id {
                    impact.second
                } else {
                    impact.first
                };
                car.accident = Some((id, other));
            }
            car.brake_light = true;
            car.pose = pose;
            car.speed = 0.;
            car.positive_accel = 0.;
            car.held_accel = 0.;
        }
        for p in pedestrians {
            let Some(&(id, t, pose, _)) = stopped.get(&p.id) else {
                continue;
            };
            let initial = walkers[&p.id];
            if initial.sidewalk_index == p.sidewalk_index {
                p.s_along_path =
                    initial.s_along_path + (p.s_along_path - initial.s_along_path) * (t / dt);
            }
            p.pose = pose;
            p.accident = id;
            p.speed = 0.;
            p.running = false;
        }
        Ok(ResolvedContacts {
            impacts,
            static_stops,
        })
    }
}
