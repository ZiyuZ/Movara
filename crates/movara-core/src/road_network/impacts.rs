//! Resolve physical contact after all native motion proposals are available.
use std::collections::BTreeMap;

use serde::Serialize;

use super::{
    LaneChange, NetworkPedestrian, NetworkVehicle, OpenWorldTraffic, RoadNetwork, braking,
    lane_velocity,
};
use crate::contact::{SweptEntity, interpolate_pose, pair_contact};
use crate::entity::{ContactId, EntityId, Footprint};
use crate::error::CoreError;
use crate::math::{Pose3, Vec2, Vec3, normalize_angle};
use crate::motion::PoseSample;

// Same time tolerance as the shared rotating-body CCD.
const SIMULTANEOUS_S: f64 = 1e-6;
const PATH_ERROR_M: f64 = 1e-5;

/// One contact onset. Positions are body centres projected onto the road.
/// Velocities are world-frame values immediately before any simultaneous stops.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NativeImpact {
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

pub(super) struct DrivenPath {
    pub motion: braking::Motion,
    pub segments: Vec<(usize, f64, f64)>,
    pub change: Option<LaneChange>,
    pub lateral: Option<super::lateral::Excursion>,
}

impl DrivenPath {
    fn station(&self, start: &NetworkVehicle, t: f64) -> (usize, f64, Option<LaneChange>) {
        let mut travel = self.motion.at(t).travel_m;
        if let Some(mut change) = self.change {
            change.progress =
                (change.progress + (t - change.signal_lead_s).max(0.) / change.duration_s).min(1.);
            change.signal_lead_s = (change.signal_lead_s - t).max(0.);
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

    fn pose(
        &self,
        network: &RoadNetwork,
        start: &NetworkVehicle,
        t: f64,
    ) -> Result<Pose3, CoreError> {
        let (lane, s, change) = self.station(start, t);
        let station = s.min(network.driving_lanes[lane].length);
        if let Some(change) = change {
            change.pose(network, station, change.progress, self.motion.at(t).speed)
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
        start: &NetworkVehicle,
        radius: f64,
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
        let sample = |t| {
            self.pose(network, start, t)
                .map(|pose| PoseSample { t, pose })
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
    released_from_ego: bool,
    can_stop: bool,
    velocity: Vec3,
    motion: Option<braking::Motion>,
    changing_lane: bool,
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
            released_from_ego: false,
            can_stop: false,
            velocity,
            motion: None,
            changing_lane: false,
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
        if self.changing_lane {
            // Lane station speed omits lateral movement. Take the incoming
            // derivative of the actual interpolated trajectory.
            let s = &self.sweep.samples;
            let i = s.partition_point(|p| p.t < t).clamp(1, s.len() - 1);
            rate(
                s[i].pose.position,
                s[i - 1].pose.position,
                s[i].t - s[i - 1].t,
            )
        } else if let Some(motion) = self.motion {
            lane_velocity(self.pose(t), motion.at(t).speed)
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
        self.changing_lane = false;
        self.can_stop = false;
    }

    fn contact(&self, b: &Self, start: f64) -> Option<f64> {
        if self.external && b.released_from_ego || b.external && self.released_from_ego {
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
fn resolve(bodies: &mut [Body], dt: f64, time_s: f64, next_id: u64) -> Vec<NativeImpact> {
    bodies.sort_unstable_by(|a, b| {
        a.min
            .x
            .total_cmp(&b.min.x)
            .then_with(|| a.id().cmp(&b.id()))
    });
    let mut impacts: Vec<NativeImpact> = Vec::new();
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
            impacts.push(NativeImpact {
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

impl OpenWorldTraffic {
    pub(super) fn resolve_impacts(
        &self,
        vehicles: &mut [NetworkVehicle],
        cyclists: &mut [NetworkVehicle],
        pedestrians: &mut [NetworkPedestrian],
        paths: &BTreeMap<u64, DrivenPath>,
        dt: f64,
    ) -> Result<Vec<NativeImpact>, CoreError> {
        let mut bodies = Vec::with_capacity(
            vehicles.len() + cyclists.len() + pedestrians.len() + self.hazards.len(),
        );
        let external = self.ego_external_physics.then(|| self.vehicles[0].id);
        for car in vehicles.iter().chain(cyclists.iter()) {
            let start = self.vehicle_by_id(car.id).expect("missing initial vehicle");
            let (length, width, height) = car.dimensions(self.config);
            let footprint = Footprint::Rectangle { length, width };
            let path = paths.get(&car.id);
            let ego = Some(car.id) == external;
            let samples = if let Some(path) = path {
                path.samples(&self.network, start, footprint.bounding_radius(), dt)?
            } else {
                let from = if ego {
                    self.ego_sweep.map_or(start.pose, |s| s.0)
                } else {
                    start.pose
                };
                linear_samples(from, car.pose, dt)
            };
            let mut body = Body::new(car.id, footprint, height, samples);
            body.native_motor = !ego && !car.is_cyclist();
            body.external = ego;
            body.released_from_ego = self.cleared_contact_ids.contains(&car.id);
            body.can_stop = !ego && start.accident.is_none();
            if ego {
                body.velocity = self
                    .ego_sweep
                    .map_or_else(|| lane_velocity(car.pose, car.speed), |s| s.1);
            }
            body.motion = path.map(|p| p.motion);
            body.changing_lane = path.is_some_and(|p| p.change.is_some());
            bodies.push(body);
        }
        let walkers: BTreeMap<_, _> = self
            .pedestrians
            .iter()
            .chain(&self.sidewalk_cyclists)
            .map(|p| (p.id, p))
            .collect();
        for p in pedestrians.iter() {
            let start = walkers[&p.id];
            let mut body = Body::new(
                p.id,
                p.footprint(),
                p.height(),
                linear_samples(start.pose, p.pose, dt),
            );
            body.can_stop = start.accident.is_none();
            bodies.push(body);
        }
        for h in self.hazards.iter().filter(|h| h.kind.is_blocking()) {
            bodies.push(Body::new(
                h.id,
                h.footprint(),
                h.height,
                linear_samples(h.pose, h.pose, dt),
            ));
        }
        let impacts = resolve(&mut bodies, dt, self.event_time, self.next_impact_id);
        if impacts.is_empty() {
            return Ok(impacts);
        }
        let stopped: BTreeMap<_, _> = bodies
            .iter()
            .filter_map(|b| {
                b.stop
                    .map(|(id, t, incoming)| (b.id(), (id, t, b.pose(t), incoming)))
            })
            .collect();
        for car in vehicles.iter_mut().chain(cyclists) {
            let Some(&(id, t, pose, incoming)) = stopped.get(&car.id) else {
                continue;
            };
            let start = self.vehicle_by_id(car.id).unwrap();
            if let Some(path) = paths.get(&car.id) {
                let (lane, s, change) = path.station(start, t);
                car.lane_index = lane;
                car.s_along_lane = s.min(self.network.driving_lanes[lane].length);
                car.lane_change = change;
                if let Some(change) = change
                    && change.progress >= 1. - 1e-9
                {
                    car.lane_index = change.target_lane;
                    car.s_along_lane = change.target_station(&self.network, car.s_along_lane);
                    car.lane_change = None;
                }
                let sample = path.motion.at(t);
                car.apply_brake_sample(sample, self.event_time);
            } else if start.lane_index == car.lane_index {
                car.s_along_lane =
                    start.s_along_lane + (car.s_along_lane - start.s_along_lane) * (t / dt);
            } else {
                let remaining =
                    self.network.driving_lanes[start.lane_index].length - start.s_along_lane;
                let travel = (remaining + car.s_along_lane) * (t / dt);
                if travel < remaining {
                    car.lane_index = start.lane_index;
                    car.s_along_lane = start.s_along_lane + travel;
                } else {
                    car.s_along_lane = travel - remaining;
                }
            }
            car.realized_acceleration = if t > SIMULTANEOUS_S {
                rate(incoming, lane_velocity(start.pose, start.speed), t)
            } else {
                Vec3::ZERO
            };
            let impact = &impacts[(id.0 - self.next_impact_id) as usize];
            let other = if impact.first == car.id {
                impact.second
            } else {
                impact.first
            };
            car.accident = Some((id, other));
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
            p.accident = Some(id);
            p.speed = 0.;
            p.running = false;
        }
        Ok(impacts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn car(id: u64, x: f64, end: f64) -> Body {
        let mut body = Body::new(
            id,
            Footprint::Rectangle {
                length: 2.,
                width: 1.,
            },
            1.,
            linear_samples(Pose3::planar(x, 0., 0.), Pose3::planar(end, 0., 0.), 1.),
        );
        body.native_motor = true;
        body.can_stop = true;
        body
    }

    fn near(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() <= SIMULTANEOUS_S,
            "{actual} != {expected}"
        );
    }

    #[test]
    fn braking_contact_uses_integrated_motion_not_endpoint_speed() {
        let road = crate::parse_xodr(
            r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
            <road id="1" length="100" junction="-1">
            <planView><geometry s="0" x="0" y="0" hdg="0" length="100"><line/></geometry></planView>
            <lanes><laneSection s="0"><right><lane id="-1" type="driving">
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
            </lane></right></laneSection></lanes></road></OpenDRIVE>"#,
        )
        .unwrap();
        let network = RoadNetwork::from_opendrive(&road, 2.).unwrap();
        let config = super::super::TrafficFlowConfig {
            target_vehicle_count: 1,
            ..Default::default()
        };
        let world = OpenWorldTraffic::new(network, config, 1).unwrap();
        let mut start = world.vehicles[0].clone();
        start.s_along_lane = 0.;
        start.pose = world.network.sample_lane_pose(0, 0.).unwrap();
        start.speed = 12.;
        let brakes = braking::BrakeConfig {
            brake_response_time_s: 0.,
            ..Default::default()
        };
        let motion = braking::integrate(brakes, 1., 12., 0., -8., 2.);
        let path = DrivenPath {
            motion,
            segments: vec![(0, 0., 9.)],
            lateral: None,
            change: None,
        };
        let samples = path.samples(&world.network, &start, 1.2, 2.).unwrap();
        let shape = Footprint::Rectangle {
            length: 2.,
            width: 1.,
        };
        let mut motor = Body::new(1, shape, 1., samples);
        motor.motion = Some(motion);
        motor.native_motor = true;
        motor.can_stop = true;
        let obstacle = world.network.sample_lane_pose(0, 8.).unwrap();
        let barrier = Body::new(2, shape, 1., linear_samples(obstacle, obstacle, 2.));
        let events = resolve(&mut [motor, barrier], 2., 0.5, 1);
        assert_eq!(events.len(), 1);
        let e = &events[0];
        let speed = 48_f64.sqrt();
        assert!((e.first_velocity.x - speed).abs() < 2e-5);
        assert!((e.time_s - (0.5 + (12. - speed) / 8.)).abs() < 3e-6);
        near(e.first_position.x, 6.);
    }

    #[test]
    fn stopped_leader_changes_later_contacts() {
        let mut barrier = car(3, 6., 6.);
        barrier.native_motor = false;
        barrier.can_stop = false;
        let mut bodies = [barrier, car(1, -5., 5.), car(2, 0., 10.)];
        let events = resolve(&mut bodies, 1., 20., 7);
        assert_eq!(events.len(), 2);
        let (a, b) = (&events[0], &events[1]);
        assert_eq!((a.first, a.second, a.id), (2, 3, ContactId(7)));
        assert_eq!((b.first, b.second, b.id), (1, 2, ContactId(8)));
        near(a.time_s, 20.4);
        near(b.time_s, 20.7);
        assert_eq!(a.first_velocity.x, 10.);
        assert_eq!(b.second_velocity, Vec3::ZERO);
        assert_eq!(a.first_position, b.second_position);
        assert!(b.second_position.x - b.first_position.x >= 2. - 1e-10);
        assert!(resolve(&mut bodies, 1., 21., 9).is_empty());
    }

    #[test]
    fn simultaneous_stops_share_the_incoming_velocity() {
        let mut bodies = [car(7, 3., 5.), car(1, 7., 5.), car(3, -1., 5.)];
        let events = resolve(&mut bodies, 1., 0., 1);
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].first, events[1].first), (1, 3));
        for event in events {
            near(event.time_s, 0.5);
            assert_eq!(event.second, 7);
            assert_eq!(event.second_velocity.x, 2.);
            near(event.relative_speed_mps, 4.);
        }
    }

    #[test]
    fn grazing_corner_uses_the_intersection_of_axis_intervals() {
        let moving = Body::new(
            1,
            Footprint::Rectangle {
                length: 2.,
                width: 1.,
            },
            1.,
            linear_samples(Pose3::planar(-12., -9., 0.), Pose3::planar(8., 11., 0.), 1.),
        );
        let target = car(2, 0., 0.);
        // At t=0.5 the x interval just opens as the y interval closes.
        near(target.contact(&moving, 0.).unwrap(), 0.5);
    }

    #[test]
    fn descending_body_only_hits_at_the_same_level() {
        let mut above = Pose3::planar(0., 0., 0.);
        above.position.z = 4.;
        let ground = Pose3::planar(0., 0., 0.);
        let walker = |end| {
            Body::new(
                5,
                Footprint::Circle { radius: 0.25 },
                1.7,
                linear_samples(above, end, 1.),
            )
        };
        let motor = car(9, 0., 0.);
        assert_eq!(motor.contact(&walker(above), 0.), None);
        near(motor.contact(&walker(ground), 0.).unwrap(), 0.75);
    }

    #[test]
    fn two_moving_bodies_cross_between_disjoint_endpoints() {
        let mut pedestrian = Body::new(
            4,
            Footprint::Circle { radius: 0.25 },
            1.7,
            linear_samples(Pose3::planar(0., -4., 0.), Pose3::planar(0., 4., 0.), 1.),
        );
        pedestrian.can_stop = true;
        let mut bodies = [pedestrian, car(2, -100., 100.)];
        let events = resolve(&mut bodies, 1., 0., 1);
        assert_eq!(events.len(), 1);
        let e = &events[0];
        near(e.time_s, 0.5 - 1.25 / 200.);
        near(e.first_position.x, -1.25);
        assert_eq!(e.relative_velocity, Vec3::new(200., -8., 0.));
        assert!(bodies.iter().all(|b| b.stop.is_some()));
    }

    #[test]
    fn fast_vehicle_stops_at_both_pedestrians_on_the_same_step() {
        let walker = |id, y| {
            let pose = Pose3::planar(0., y, 0.);
            let mut body = Body::new(
                id,
                Footprint::Circle { radius: 0.35 },
                1.7,
                linear_samples(pose, pose, 1.),
            );
            body.can_stop = true;
            body
        };
        let mut bodies = [car(3, -10., 15.), walker(2, -0.4), walker(1, 0.4)];
        let hits = resolve(&mut bodies, 1., 0., 1);
        assert_eq!(hits.len(), 2);
        for (i, hit) in hits.iter().enumerate() {
            assert_eq!((hit.first, hit.second), (1 + i as u64, 3));
            near(hit.time_s, (10. - 1. - 0.35) / 25.);
        }
    }

    #[test]
    fn external_body_keeps_its_original_sweep() {
        let mut ego = car(1, -5., 5.);
        ego.native_motor = false;
        ego.external = true;
        ego.can_stop = false;
        let mut bodies = [ego, car(2, 0., 0.), car(3, 5., 5.)];
        let events = resolve(&mut bodies, 1., 0., 1);
        assert_eq!(events.len(), 2);
        near(events[0].time_s, 0.3);
        near(events[1].time_s, 0.8);
        assert!(bodies[0].stop.is_none());
        assert_eq!(bodies[0].pose(1.).position.x, 5.);
    }

    #[test]
    fn external_ego_must_separate_before_hitting_a_stopped_car_again() {
        let mut stopped = car(2, 0., 0.);
        stopped.can_stop = false;
        let external = |x, y| {
            let mut ego = car(1, x, y);
            ego.native_motor = false;
            ego.external = true;
            ego.can_stop = false;
            ego
        };
        let mut bodies = [external(-1., -5.), stopped];
        assert!(resolve(&mut bodies, 1., 0., 1).is_empty());
        bodies[0] = external(-5., 1.);
        let events = resolve(&mut bodies, 1., 1., 1);
        assert_eq!(events.len(), 1);
        near(events[0].time_s, 1.5);
    }
}
