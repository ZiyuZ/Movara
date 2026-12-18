//! Sidewalk and crosswalk topology, pedestrian navigation, and crossing clearance.

use super::spatial::Neighborhood;
mod avoidance;
mod crossing;
pub(super) use crossing::connect_crosswalk;

use std::f64::consts::PI;

use crate::contact::footprints_overlap;
use crate::entity::{Footprint, PedestrianBehaviorState};
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, Vec3, normalize_angle};
use crate::road_layout::map_error;
use crate::signal::{SignalColor, SignalGroup};

use super::geometry::{blend_point, sample_segment_pose};
use super::{
    CROSS_LANE_RANGE_M, NetworkPedestrian, NetworkVehicle, OpenWorldTraffic,
    are_vertically_separated,
};
use crate::signal_control::JunctionSignalController;

pub(super) const CROSS_LANE_MARGIN_M: f64 = 1.8;

impl NetworkPedestrian {
    pub(super) fn overlaps_vehicle(
        &self,
        pose: Pose3,
        vehicle: &NetworkVehicle,
        config: super::TrafficFlowConfig,
    ) -> bool {
        let (length, width, height) = vehicle.dimensions(config);
        !are_vertically_separated(
            pose.position.z,
            self.height(),
            vehicle.pose.position.z,
            height,
        ) && footprints_overlap(
            self.footprint(),
            pose,
            Footprint::Rectangle { length, width },
            vehicle.pose,
        )
    }

    pub fn pace_instruction(&self) -> super::PedestrianPace {
        self.walk.instruction
    }
    pub fn preferred_pace(&self) -> f64 {
        self.walk.target_mps.unwrap_or(match self.walk.instruction {
            super::PedestrianPace::Hold => 0.,
            super::PedestrianPace::Walk => 1.35,
            super::PedestrianPace::Run => Self::RUN_SPEED,
            super::PedestrianPace::Auto => self.walk.pace,
        })
    }
    pub fn accident_contact_id(&self) -> Option<crate::entity::ContactId> {
        self.accident
    }
    pub const RADIUS: f64 = 0.35;
    pub const HEIGHT: f64 = 1.7;
    const RUN_SPEED: f64 = 3.05;
    const GAIT_ACCEL: f64 = 3.5;

    pub(super) fn is_sidewalk_cyclist(&self) -> bool {
        self.cyclist
    }

    pub(super) fn footprint(&self) -> Footprint {
        if self.cyclist {
            Footprint::Rectangle {
                length: crate::entity::CYCLIST_LENGTH,
                width: crate::entity::CYCLIST_WIDTH,
            }
        } else {
            Footprint::Circle {
                radius: Self::RADIUS,
            }
        }
    }

    pub(super) fn height(&self) -> f64 {
        if self.cyclist {
            crate::entity::CYCLIST_HEIGHT
        } else {
            Self::HEIGHT
        }
    }

    pub(super) fn overlaps_user(&self, pose: Pose3, other: &Self) -> bool {
        !are_vertically_separated(
            pose.position.z,
            self.height(),
            other.pose.position.z,
            other.height(),
        ) && footprints_overlap(self.footprint(), pose, other.footprint(), other.pose)
    }
}

pub(crate) fn sudden_cross_priority(ego: Pose3, position: Vec3) -> (bool, f64) {
    let (sin, cos) = ego.yaw.sin_cos();
    let dx = position.x - ego.position.x;
    let dy = position.y - ego.position.y;
    let forward = dx * cos + dy * sin;
    (
        !(12.0..=48.0).contains(&forward) || (dy * cos - dx * sin).abs() > 12.0,
        dx.hypot(dy),
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SuddenCrossing {
    start: Vec3,
    start_yaw: f64,
    pub(super) end: Vec3,
    sidewalk: usize,
    station: f64,
    length: f64,
    progress: f64,
}

#[derive(Debug, Clone)]
pub(super) struct WalkingPath {
    pub(super) points: Vec<Vec3>,
    pub(super) stations: Vec<f64>,
    pub(super) offset: f64,
    pub(super) surface: Option<usize>,
    pub(super) exits: [Vec<(usize, f64)>; 2],
}

impl WalkingPath {
    pub(super) fn new(points: &[Vec3]) -> Result<Self, CoreError> {
        let mut points = points.to_vec();
        points.dedup();
        if points.len() < 2 {
            return Err(map_error(
                "walking path requires at least two distinct points",
            ));
        }
        let mut stations = Vec::with_capacity(points.len());
        let mut length = 0.0;
        for (index, point) in points.iter().enumerate() {
            point.validate_finite("walking_path.point")?;
            if index > 0 {
                let previous = points[index - 1];
                length += (point.x - previous.x)
                    .hypot(point.y - previous.y)
                    .hypot(point.z - previous.z);
                if !length.is_finite() || length <= stations[index - 1] {
                    return Err(map_error("walking path contains an invalid segment"));
                }
            }
            stations.push(length);
        }
        Ok(Self {
            points,
            stations,
            offset: 0.0,
            surface: None,
            exits: Default::default(),
        })
    }

    pub(super) fn length(&self) -> f64 {
        self.stations.last().copied().unwrap_or(0.0)
    }

    pub(super) fn pose(&self, s: f64, direction: f64) -> Result<Pose3, CoreError> {
        let index = self
            .stations
            .partition_point(|&station| station <= s)
            .saturating_sub(1)
            .min(self.stations.len() - 2);
        let fraction =
            (s - self.stations[index]) / (self.stations[index + 1] - self.stations[index]);
        let mut pose = sample_segment_pose(&self.points, index, fraction)
            .ok_or_else(|| map_error("invalid walking path pose"))?;
        if direction < 0.0 {
            pose.yaw = normalize_angle(pose.yaw + PI);
            pose.pitch = -pose.pitch;
        }
        Ok(pose)
    }
}

#[derive(Debug, Clone)]
pub(super) struct PedestrianCrossing {
    pub(super) sidewalks: [(usize, f64); 2],
    path: WalkingPath,
    /// Independent stationing matters on a curve. Walking on the outside takes longer.
    directed: [WalkingPath; 2],
    offset: f64,
    half_width: f64,
    headings: [f64; 2],
    group: SignalGroup,
    junction_id: Option<u64>,
}

impl PedestrianCrossing {
    // Use one footprint for a pedestrian's admission decision and a
    // driver's estimate of whether a waiting walker can enter.
    pub(super) fn occupied_by(&self, body: super::lateral::Body) -> bool {
        let first = self.path.points[0];
        let reach = self.path.length()
            + 2. * NetworkPedestrian::RADIUS
            + self.offset
            + 0.5 * (body.length + body.width);
        if (first.x - body.pose.position.x).abs() > reach
            || (first.y - body.pose.position.y).abs() > reach
        {
            return false;
        }
        self.path.points.windows(2).any(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            !are_vertically_separated(
                a.z.min(b.z),
                NetworkPedestrian::HEIGHT + (a.z - b.z).abs(),
                body.pose.position.z,
                body.height,
            ) && footprints_overlap(
                Footprint::Rectangle {
                    length: dx.hypot(dy) + 2. * NetworkPedestrian::RADIUS,
                    width: 2. * (NetworkPedestrian::RADIUS + self.offset),
                },
                Pose3 {
                    position: blend_point(a, b, 0.5),
                    yaw: dy.atan2(dx),
                    ..Pose3::default()
                },
                Footprint::Rectangle {
                    length: body.length,
                    width: body.width,
                },
                body.pose,
            )
        })
    }

    pub(super) fn path_from(&self, sidewalk: usize) -> &WalkingPath {
        &self.directed[usize::from(self.sidewalks[1].0 == sidewalk)]
    }

    fn entrance(&self, sidewalk: usize) -> Result<Pose3, CoreError> {
        let mut pose = self.path_from(sidewalk).pose(0., 1.)?;
        pose.yaw = self.heading(sidewalk == self.sidewalks[0].0, true);
        Ok(pose)
    }

    fn heading(&self, from_start: bool, entry: bool) -> f64 {
        normalize_angle(
            self.headings[usize::from(from_start != entry)] + if from_start { 0. } else { PI },
        )
    }

    pub(super) fn color(&self, signals: &JunctionSignalController) -> SignalColor {
        self.junction_id.map_or_else(
            || {
                signals
                    .legacy_override(self.group)
                    .unwrap_or(SignalColor::Green)
            },
            |id| signals.color(id, self.group),
        )
    }

    fn green_expiring(&self, signals: &JunctionSignalController, distance: f64, pace: f64) -> bool {
        signals.legacy_override(self.group).is_none()
            && self
                .junction_id
                .and_then(|id| signals.remaining_s(id))
                .is_some_and(|remaining| remaining < (distance / pace + 0.5).max(3.0))
    }
}

fn turn_toward(from: f64, to: f64, dt: f64) -> f64 {
    normalize_angle(from + normalize_angle(to - from).clamp(-3.2 * dt, 3.2 * dt))
}

fn swept_walk_overlap(from: Pose3, to: Pose3, other: Pose3) -> bool {
    let a = from.position;
    let b = to.position;
    let c = other.position;
    let diameter = 2. * NetworkPedestrian::RADIUS;
    if c.x < a.x.min(b.x) - diameter
        || c.x > a.x.max(b.x) + diameter
        || c.y < a.y.min(b.y) - diameter
        || c.y > a.y.max(b.y) + diameter
    {
        return false;
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let t =
        (((c.x - a.x) * dx + (c.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0.0, 1.0);
    let q = blend_point(a, b, t);
    (q.x - c.x).hypot(q.y - c.y) < 2.0 * NetworkPedestrian::RADIUS
        && !are_vertically_separated(
            q.z,
            NetworkPedestrian::HEIGHT,
            c.z,
            NetworkPedestrian::HEIGHT,
        )
}

impl OpenWorldTraffic {
    /// Planned walking line, including the approaches and directional offset of each crossing.
    /// Local avoidance and waiting can change the pedestrian's actual position.
    pub fn pedestrian_route_preview(
        &self,
        from: super::SidewalkPosition,
        to: super::SidewalkPosition,
    ) -> Result<(super::WalkRoute, Vec<Vec3>), CoreError> {
        let route = self.pedestrian_route(from, to)?;
        let line = self.walking_line(&route.legs)?;
        Ok((route, line))
    }

    pub(super) fn walking_line(&self, legs: &[super::WalkLeg]) -> Result<Vec<Vec3>, CoreError> {
        let mut line = Vec::new();
        for (index, leg) in legs.iter().enumerate() {
            let sidewalk = &self.sidewalks[leg.from.sidewalk];
            let (a, b) = (leg.from.s, leg.to_s);
            let dir = if b < a { -1. } else { 1. };
            let first = line.len();
            let arrival =
                index > 0 && matches!(legs[index - 1].exit, super::WalkExit::Crosswalk(_));
            let departing = matches!(leg.exit, super::WalkExit::Crosswalk(_));
            line.push(sidewalk.walk_pose(a.min(b), dir)?.position);
            for &s in &sidewalk.stations {
                if a.min(b) < s && s < a.max(b) {
                    line.push(sidewalk.walk_pose(s, dir)?.position);
                }
            }
            line.push(sidewalk.walk_pose(a.max(b), dir)?.position);
            if b < a {
                line[first..].reverse();
            }
            // Keep one continuous approach to the directed landing. The graph
            // station is for routing only and can lie beyond the actual turn.
            if arrival || departing {
                let start = sidewalk.walk_pose(a, dir)?.position;
                let end = sidewalk.walk_pose(b, dir)?.position;
                let mut approach = line.split_off(first);
                approach.retain(|q| {
                    (!arrival || (q.x - start.x).hypot(q.y - start.y) > 1.2)
                        && (!departing || (q.x - end.x).hypot(q.y - end.y) > 1.2)
                });
                if !arrival && approach.is_empty() {
                    approach.push(start)
                }
                if !departing && approach.is_empty() {
                    approach.push(end)
                }
                line.extend(approach);
            }
            if let super::WalkExit::Crosswalk(id) = leg.exit {
                let crossing = self.pedestrian_crossings[id]
                    .as_ref()
                    .expect("walk graph contains only connected crossings");
                line.extend_from_slice(&crossing.path_from(leg.from.sidewalk).points);
            }
        }
        line.dedup();
        Ok(line)
    }

    /// Start one unsolicited crossing across a drivable lane.
    pub fn trigger_sudden_cross(&mut self) -> bool {
        let Some(ego) = self.vehicles.first() else {
            return false;
        };
        if self
            .pedestrians
            .iter()
            .chain(&self.sidewalk_cyclists)
            .any(|user| user.sudden_cross.is_some())
        {
            return false;
        }
        let selected = self
            .pedestrians
            .iter()
            .chain(&self.sidewalk_cyclists)
            .filter(|user| {
                matches!(
                    user.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                        | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                        | PedestrianBehaviorState::SidewalkRide { .. }
                )
            })
            .filter(|user| (user.pose.position.z - ego.pose.position.z).abs() <= 1.0)
            .filter_map(|user| {
                let route = self.sudden_cross_route(user)?;
                let (preferred, distance) = sudden_cross_priority(ego.pose, user.pose.position);
                Some((preferred, distance, user.id, route))
            })
            .min_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| a.1.total_cmp(&b.1))
                    .then(a.2.cmp(&b.2))
            });
        let Some((_, _, id, route)) = selected else {
            return false;
        };
        let user = self
            .pedestrians
            .iter_mut()
            .chain(&mut self.sidewalk_cyclists)
            .find(|user| user.id == id)
            .expect("selected sidewalk user exists");
        let mut rng = DeterministicRng::from_seed_and_entity(0xc2055, id);
        let speed = if user.cyclist {
            rng.next_range_f64(4.0, 5.2)
        } else {
            rng.next_range_f64(2.8, 3.5)
        };
        user.behavior = PedestrianBehaviorState::SuddenCross {
            target: route.end.xy(),
            speed,
        };
        user.sudden_cross = Some(route);
        user.walk.journey = None;
        user.running = !user.cyclist;
        true
    }

    pub(super) fn sudden_cross_route(&self, user: &NetworkPedestrian) -> Option<SuddenCrossing> {
        let start = user.pose.position;
        let (sin, cos) = user.pose.yaw.sin_cos();
        // Intersect the road-normal line with sampled polylines.
        let intersect = |a: Vec3, b: Vec3| {
            let forward = |point: Vec3| (point.x - start.x) * cos + (point.y - start.y) * sin;
            let (fa, fb) = (forward(a), forward(b));
            let t = -fa / (fb - fa);
            if !(0.0..=1.0).contains(&t) {
                return None;
            }
            let point = blend_point(a, b, t);
            let across = (point.y - start.y) * cos - (point.x - start.x) * sin;
            ((point.z - start.z).abs() <= 1.0).then_some((t, point, across))
        };
        let mut road = [f64::INFINITY; 2];
        for lane in self
            .network
            .driving_lanes
            .iter()
            .filter(|lane| !lane.bicycle_only && !lane.is_junction_lane)
        {
            for pair in lane.polyline.windows(2) {
                if let Some((_, _, across)) = intersect(pair[0], pair[1])
                    && across.abs() >= 0.7
                {
                    let side = usize::from(across > 0.0);
                    road[side] = road[side].min(across.abs());
                }
            }
        }
        let mut best = None;
        let mut best_width = 24.0;
        for (sidewalk, path) in self
            .sidewalks
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != user.sidewalk_index)
        {
            for (i, pair) in path.points.windows(2).enumerate() {
                let Some((t, end, across)) = intersect(pair[0], pair[1]) else {
                    continue;
                };
                let width = across.abs();
                let dx = pair[1].x - pair[0].x;
                let dy = pair[1].y - pair[0].y;
                if width >= best_width
                    || width <= road[usize::from(across > 0.0)] + 0.7
                    || (dx * cos + dy * sin).abs() < 0.8 * dx.hypot(dy)
                {
                    continue;
                }
                let station = path.stations[i] + t * (path.stations[i + 1] - path.stations[i]);
                if station < 1.0 || path.length() - station < 1.0 {
                    continue;
                }
                best_width = width;
                best = Some(SuddenCrossing {
                    start,
                    start_yaw: user.pose.yaw,
                    end,
                    sidewalk,
                    station,
                    length: width.hypot(end.z - start.z),
                    progress: 0.0,
                });
            }
        }
        best
    }

    pub(super) fn advance_sudden_cross(
        &self,
        user: &mut NetworkPedestrian,
        other_users: &[NetworkPedestrian],
        dt: f64,
    ) -> Result<(), CoreError> {
        let PedestrianBehaviorState::SuddenCross { speed, .. } = user.behavior else {
            unreachable!("crossing user has a crossing state");
        };
        let mut route = user.sudden_cross.expect("crossing user has a route");
        let path = &self.sidewalks[route.sidewalk];
        let direction = if route.station < path.length() * 0.5 {
            1.0
        } else {
            -1.0
        };
        let landing = path.pose(route.station, direction)?;
        let ease = |distance: f64| {
            let t = (distance / (route.length * 0.25).min(1.0)).min(1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let travel = (speed * dt).min(route.length - route.progress);
        let samples = (travel / 0.15).ceil().max(1.0) as usize;
        let before = route.progress;
        for step in 1..=samples {
            let next = (before + travel * (step as f64 / samples as f64)).min(route.length);
            let mut pose = sample_segment_pose(&[route.start, route.end], 0, next / route.length)
                .expect("crossing has distinct endpoints");
            let landed = next == route.length;
            if landed {
                pose = landing;
            } else {
                pose.yaw = normalize_angle(
                    pose.yaw
                        + (1.0 - ease(next)) * normalize_angle(route.start_yaw - pose.yaw)
                        + (1.0 - ease(route.length - next))
                            * normalize_angle(landing.yaw - pose.yaw),
                );
            }
            if self.crossing_body_blocked(user, pose)
                || other_users
                    .iter()
                    .any(|other| other.id != user.id && user.overlaps_user(pose, other))
            {
                break;
            }
            user.pose = pose;
            route.progress = next;
            if landed {
                user.sidewalk_index = route.sidewalk;
                user.s_along_path = route.station;
                user.direction = direction;
                user.running = false;
                user.behavior = if user.cyclist {
                    PedestrianBehaviorState::SidewalkRide {
                        waypoint_index: route.sidewalk,
                    }
                } else {
                    PedestrianBehaviorState::SidewalkWalk {
                        waypoint_index: route.sidewalk,
                    }
                };
                user.sudden_cross = None;
                break;
            }
        }
        user.speed = (route.progress - before) / dt;
        if user.sudden_cross.is_some() {
            user.sudden_cross = Some(route);
        }
        Ok(())
    }

    pub(super) fn crossing_body_blocked(&self, user: &NetworkPedestrian, pose: Pose3) -> bool {
        self.road_users()
            .any(|vehicle| user.overlaps_vehicle(pose, vehicle, self.config))
            || self.hazards.iter().any(|hazard| {
                hazard.kind.is_blocking() && hazard.overlaps(pose, user.footprint(), user.height())
            })
    }

    fn advance_on_sidewalk(
        &self,
        person: &mut NetworkPedestrian,
        dt: f64,
        group: &[usize],
    ) -> Result<(), CoreError> {
        use super::WalkExit;
        if person.has_arrived() {
            return Ok(());
        }
        let sidewalk = &self.sidewalks[person.sidewalk_index];
        let s = person.s_along_path;
        let planned = person.walk.journey.as_ref().map(|route| route.current());
        if let Some(leg) = planned {
            debug_assert_eq!(leg.from.sidewalk, person.sidewalk_index);
            if person
                .walk
                .journey
                .as_ref()
                .is_some_and(|j| j.surface.is_some())
            {
                if self.advance_on_surface(person, dt)? {
                    person.s_along_path = leg.to_s;
                    self.finish_walk_leg(person, leg.exit)?;
                }
                return Ok(());
            }
            if leg.to_s != s {
                person.direction = (leg.to_s - s).signum();
            }
        }
        let dir = person.direction;
        let free = (person.speed - NetworkPedestrian::GAIT_ACCEL * dt).max(person.preferred_pace());
        let pace = self.walk_speed(person, free, dt, group);
        let travel = pace * dt;
        let (stop, exit) = if let Some(leg) = planned {
            (leg.to_s, leg.exit)
        } else {
            // Decide once, early enough to steer towards the actual landing.
            if person
                .walk
                .next_crossing
                .is_some_and(|(_, at, _)| (at - s) * dir <= 1e-8)
            {
                person.walk.next_crossing = None;
            }
            if person.walk.next_crossing.is_none() {
                let candidate = self
                    .pedestrian_crossings
                    .iter()
                    .enumerate()
                    .filter_map(|(id, c)| {
                        if person
                            .walk
                            .last_crossing
                            .is_some_and(|(last, _)| last as usize == id)
                        {
                            return None;
                        }
                        let station = c
                            .as_ref()?
                            .sidewalks
                            .iter()
                            .find(|&&(index, _)| index == person.sidewalk_index)?
                            .1;
                        let distance = (station - s) * dir;
                        (distance > 1e-8 && distance <= travel + 2.5)
                            .then_some((id, station, distance))
                    })
                    .min_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((id, station, _)) = candidate {
                    let remaining = if dir > 0. {
                        sidewalk.length() - station
                    } else {
                        station
                    };
                    let take = (remaining < 1. && sidewalk.exits[usize::from(dir > 0.)].is_empty())
                        || person
                            .walk
                            .roaming
                            .as_mut()
                            .is_none_or(|rng| rng.next_f64() < 0.5);
                    person.walk.next_crossing = Some((id, station, take));
                }
            }
            match person.walk.next_crossing {
                Some((id, at, true)) => (at, WalkExit::Crosswalk(id)),
                _ => (
                    if dir > 0. { sidewalk.length() } else { 0. },
                    WalkExit::Join,
                ),
            }
        };
        // Walkers from either side share the same departure point. Queue
        // behind the nearest arrival before either can occupy its approach.
        if let WalkExit::Crosswalk(id) = exit
            && self.pedestrian_model() == super::PedestrianModel::MovaraNative
            && let Some(crossing) = &self.pedestrian_crossings[id]
            && (stop - s).abs() <= 2. * NetworkPedestrian::RADIUS + crossing.offset + 0.12 + travel
            && group.iter().any(|&i| {
                let other = &self.pedestrians[i];
                if other.id == person.id
                    || other.sidewalk_index != person.sidewalk_index
                    || other.walk.instruction == super::PedestrianPace::Hold
                {
                    return false;
                }
                match other.behavior {
                    PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                        crosswalk_id as usize == id
                    }
                    PedestrianBehaviorState::SidewalkWalk { .. } => {
                        matches!(other.walk.next_crossing, Some((next, _, true)) if next == id)
                            && ((stop - other.s_along_path).abs(), other.id)
                                < ((stop - s).abs(), person.id)
                    }
                    _ => false,
                }
            })
        {
            person.speed = 0.;
            return Ok(());
        }
        let next = if dir > 0. {
            (s + travel).min(stop)
        } else {
            (s - travel).max(stop)
        };
        person.s_along_path = next;
        person.speed = ((next - s).abs() / dt).min(pace);
        if self.pedestrian_model() == super::PedestrianModel::MovaraNative {
            let entering = if let WalkExit::Crosswalk(id) = exit {
                Some(
                    self.pedestrian_crossings[id]
                        .as_ref()
                        .expect("connected crossing")
                        .entrance(person.sidewalk_index)?,
                )
            } else {
                None
            };
            self.steer_sidewalk(person, sidewalk, s, stop, entering, travel)?;
        } else {
            person.pose = sidewalk.walk_pose(next, dir)?;
        }
        if let Some((last, remaining)) = person.walk.last_crossing {
            let remaining = remaining - (next - s).abs();
            person.walk.last_crossing = (remaining > 0.).then_some((last, remaining));
        }
        if person.s_along_path != stop {
            return Ok(());
        }
        self.finish_walk_leg(person, exit)
    }

    fn finish_walk_leg(
        &self,
        person: &mut NetworkPedestrian,
        exit: super::WalkExit,
    ) -> Result<(), CoreError> {
        use super::WalkExit;
        let sidewalk = &self.sidewalks[person.sidewalk_index];
        let dir = person.direction;
        person.walk.next_crossing = None;
        person.walk.bypass = None;
        match exit {
            WalkExit::Destination => {
                // Reaching the graph station does not guarantee that the
                // final step has reached the actual point. The step budget
                // below keeps arrival pending until the remaining gap closes.
                if person
                    .walk
                    .journey
                    .as_ref()
                    .is_none_or(|j| j.surface.is_none())
                {
                    person.pose = sidewalk.walk_pose(person.s_along_path, dir)?;
                }
                person.speed = 0.;
                if let Some(route) = &mut person.walk.journey {
                    route.arrived = true;
                }
            }
            WalkExit::Crosswalk(id) => {
                person.pose = self.pedestrian_crossings[id]
                    .as_ref()
                    .expect("connected crossing")
                    .entrance(person.sidewalk_index)?;
                person.speed = 0.;
                person.walk.enter_delay_s = 0.2 + 0.5 * (1.45 - person.walk.pace);
                person.behavior = PedestrianBehaviorState::WaitingAtCrosswalk {
                    crosswalk_id: id as u32,
                };
            }
            WalkExit::Join => {
                let (index, out) = if let Some(route) = &mut person.walk.journey {
                    let start = route.advance().from;
                    (start.sidewalk, if start.s == 0. { 1. } else { -1. })
                } else {
                    let exits = &sidewalk.exits[usize::from(dir > 0.)];
                    if exits.is_empty() {
                        person.direction = -dir;
                        person.speed = 0.;
                        person.walk.turn_s = 1.2;
                        return Ok(());
                    }
                    let choice = person.id.wrapping_add(person.walk.branch) % exits.len() as u64;
                    if exits.len() > 1 {
                        person.walk.branch = person.walk.branch.wrapping_add(1);
                    }
                    exits[choice as usize]
                };
                person.sidewalk_index = index;
                person.direction = out;
                person.s_along_path = if out > 0. {
                    0.
                } else {
                    self.sidewalks[index].length()
                };
                person.behavior = PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: index,
                };
            }
        }
        Ok(())
    }

    /// Keep shared corners clear for walkers leaving a crossing, then serve the
    /// adjacent queue in physical order. The normal swept-body check still applies.
    fn curb_reserved(
        &self,
        walker: &NetworkPedestrian,
        other: &NetworkPedestrian,
        id: u32,
        curb: Pose3,
    ) -> bool {
        let diameter = 2. * NetworkPedestrian::RADIUS;
        let other_id = match other.behavior {
            PedestrianBehaviorState::Crossing { crosswalk_id, .. } => crosswalk_id,
            PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } if crosswalk_id == id => {
                id
            }
            _ => return false,
        };
        if other_id == id && other.sidewalk_index == walker.sidewalk_index {
            let p = walker.pose.position;
            let q = other.pose.position;
            let (sin, cos) = curb.yaw.sin_cos();
            let ahead = (q.x - p.x) * cos + (q.y - p.y) * sin;
            return ahead > 0. && (q.x - curb.position.x).hypot(q.y - curb.position.y) < diameter;
        }
        let route = self.pedestrian_crossings[other_id as usize]
            .as_ref()
            .expect("connected crossing");
        let forward = route.sidewalks[0].0 == other.sidewalk_index;
        let path = route.path_from(other.sidewalk_index);
        if route.sidewalks[usize::from(forward)].0 != walker.sidewalk_index
            || path.length() - other.s_along_path > 3.0
        {
            return false;
        }
        let landing = path.points.last().unwrap();
        // An oncoming walker may be passing a stopped car on the
        // departure side of this crossing. Leave their actual path clear.
        if other_id == id {
            let q = other.pose.position;
            let (sin, cos) = curb.yaw.sin_cos();
            let lateral = (q.x - curb.position.x) * sin - (q.y - curb.position.y) * cos;
            return lateral.abs() < diameter && other.walk.crossing_shift.abs() > 0.08;
        }
        (curb.position.x - landing.x).hypot(curb.position.y - landing.y) < diameter
    }

    // A passer-by must leave room for a waiting walker's first step. On
    // an oblique sidewalk it can be sideways, into the approaching queue.
    fn blocks_departure(
        &self,
        walker: &NetworkPedestrian,
        from: &NetworkPedestrian,
        other: &NetworkPedestrian,
    ) -> bool {
        if walker.sidewalk_index != other.sidewalk_index
            || !matches!(from.behavior, PedestrianBehaviorState::SidewalkWalk { .. })
            || are_vertically_separated(
                walker.pose.position.z,
                walker.height(),
                other.pose.position.z,
                other.height(),
            )
        {
            return false;
        }
        let (crosswalk_id, progress) = match other.behavior {
            PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => (crosswalk_id, 0.),
            PedestrianBehaviorState::Crossing { crosswalk_id, .. }
                if other.s_along_path < 2. * NetworkPedestrian::RADIUS =>
            {
                (crosswalk_id, other.s_along_path)
            }
            _ => return false,
        };
        let crossing = self.pedestrian_crossings[crosswalk_id as usize]
            .as_ref()
            .expect("connected crossing");
        // An arriving walker may initially occupy this space at a narrow
        // crossing. Keep the exit clear before serving its opposite queue.
        let side = usize::from(crossing.sidewalks[1].0 == walker.sidewalk_index);
        if (crossing.sidewalks[side].1 - from.s_along_path) * walker.direction <= 0. {
            return false;
        }
        crossing.path_from(other.sidewalk_index).enters_departure(
            other.pose.position,
            progress,
            from.pose.position,
            walker.pose.position,
        )
    }

    #[cfg(test)]
    pub(super) fn advance_pedestrians(
        &self,
        signals: &JunctionSignalController,
        dt: f64,
    ) -> Result<Vec<NetworkPedestrian>, CoreError> {
        self.move_walkers(signals, dt, &Neighborhood::new(self))
    }

    pub(super) fn move_walkers(
        &self,
        signals: &JunctionSignalController,
        dt: f64,
        near: &Neighborhood,
    ) -> Result<Vec<NetworkPedestrian>, CoreError> {
        let blocked_by_body = |user: &NetworkPedestrian, pose: Pose3| {
            near.vehicles
                .within(pose.position, near.radius + NetworkPedestrian::RADIUS)
                .any(|i| user.overlaps_vehicle(pose, self.road_user_at(i), self.config))
                || self.hazards.iter().any(|h| {
                    h.kind.is_blocking() && h.overlaps(pose, user.footprint(), user.height())
                })
        };
        let mut pedestrians = self.pedestrians.clone();
        let mut groups = std::collections::BTreeMap::<usize, Vec<usize>>::new();
        for (i, p) in pedestrians.iter().enumerate() {
            groups.entry(p.sidewalk_index).or_default().push(i);
        }
        let mut max_displacement = 0_f64;
        let count = pedestrians.len();
        // Compute preferences against step-start positions. Reserve accepted
        // footfalls in stable actor order, including actors about to leave a crossing.
        for i in 0..pedestrians.len() {
            let (moved, rest) = pedestrians.split_at_mut(i);
            let (pedestrian, pending) = rest.split_first_mut().unwrap();
            if pedestrian.accident.is_some() {
                continue;
            }
            if pedestrian.walk.instruction == super::PedestrianPace::Hold
                && pedestrian.sudden_cross.is_none()
            {
                pedestrian.speed = 0.;
                continue;
            }
            if matches!(
                pedestrian.behavior,
                PedestrianBehaviorState::SidewalkWalk { .. }
                    | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
            ) && !self.walk_ready(pedestrian)?
            {
                pedestrian.speed = 0.;
                continue;
            }
            let previous = pedestrian.clone();
            let group = groups
                .get(&pedestrian.sidewalk_index)
                .map_or(&[][..], Vec::as_slice);
            let sidewalk = &self.sidewalks[pedestrian.sidewalk_index];
            match pedestrian.behavior {
                PedestrianBehaviorState::SuddenCross { .. } => {
                    let others: Vec<_> = self
                        .pedestrians
                        .iter()
                        .chain(&self.sidewalk_cyclists)
                        .cloned()
                        .collect();
                    self.advance_sudden_cross(pedestrian, &others, dt)?;
                }
                PedestrianBehaviorState::SidewalkWalk { .. } => {
                    if pedestrian.walk.turn_s > 0.0 {
                        pedestrian.walk.turn_s = (pedestrian.walk.turn_s - dt).max(0.0);
                        let goal = sidewalk
                            .pose(pedestrian.s_along_path, pedestrian.direction)?
                            .yaw;
                        pedestrian.pose.yaw = turn_toward(pedestrian.pose.yaw, goal, dt);
                        pedestrian.speed = 0.0;
                        continue;
                    }
                    self.advance_on_sidewalk(pedestrian, dt, group)?;
                }
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                    let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    // Stand on the right of the crossing entrance. Even at a
                    // single-file crossing leave the opposite landing free.
                    let yaw = crossing.heading(from_start, true);
                    let mut curb = crossing.entrance(pedestrian.sidewalk_index)?;
                    if crossing.offset < NetworkPedestrian::RADIUS + 0.03 {
                        let tangent = sidewalk.pose(pedestrian.s_along_path, 1.)?.yaw;
                        let station = (pedestrian.s_along_path + 0.80 * (yaw - tangent).sin())
                            .clamp(0., sidewalk.length());
                        curb = sidewalk.pose(station, 1.)?;
                        curb.yaw = yaw;
                    }
                    let (sin, cos) = yaw.sin_cos();
                    let yield_curb = moved
                        .iter()
                        .chain(pending.iter())
                        .any(|other| self.curb_reserved(pedestrian, other, crosswalk_id, curb));
                    if yield_curb {
                        let space = (0.5 * self.network.sidewalk_widths[pedestrian.sidewalk_index]
                            - NetworkPedestrian::RADIUS)
                            .max(0.);
                        curb.position.x -= cos * space;
                        curb.position.y -= sin * space;
                    }
                    if pedestrian.walk.enter_delay_s > 0.0
                        && crossing.color(signals) == SignalColor::Green
                    {
                        pedestrian.walk.enter_delay_s =
                            (pedestrian.walk.enter_delay_s - dt).max(0.0);
                    }
                    let entry_blocked = |other: &NetworkPedestrian| {
                        if !matches!(other.behavior, PedestrianBehaviorState::Crossing { crosswalk_id:id, .. } if id==crosswalk_id)
                        {
                            return false;
                        }
                        if pedestrian.sidewalk_index == other.sidewalk_index {
                            other.s_along_path < 1.05
                        } else {
                            crossing.offset < NetworkPedestrian::RADIUS + 0.03
                        }
                    };
                    let unsignalized = crossing.junction_id.is_none()
                        && signals.legacy_override(crossing.group).is_none();
                    if pedestrian.pose.position != curb.position
                        || normalize_angle(pedestrian.pose.yaw - yaw).abs() > 1e-6
                    {
                        pedestrian.pose = curb;
                    } else if yield_curb
                        || pedestrian.walk.enter_delay_s > 0.0
                        || crossing.color(signals) != SignalColor::Green
                        || !self.crosswalk_clear(crosswalk_id, near)
                        || (unsignalized && !self.accepts_gap(pedestrian, crossing, near))
                        || moved.iter().chain(pending.iter()).any(entry_blocked)
                    {
                        continue;
                    } else {
                        let target = crossing
                            .path_from(pedestrian.sidewalk_index)
                            .points
                            .last()
                            .expect("crossing has endpoints")
                            .xy();
                        pedestrian.s_along_path = 0.0;
                        pedestrian.walk.crossing_shift = 0.;
                        pedestrian.walk.crossing_side_mps = 0.;
                        pedestrian.behavior = PedestrianBehaviorState::Crossing {
                            crosswalk_id,
                            target,
                        };
                    }
                }
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => {
                    let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    let path = crossing.path_from(pedestrian.sidewalk_index);
                    let end = path.length();
                    let start = pedestrian.s_along_path;

                    pedestrian.running |= crossing.color(signals) != SignalColor::Green
                        || crossing.green_expiring(
                            signals,
                            end - start,
                            pedestrian.preferred_pace(),
                        )
                        || self.crossing_threat(pedestrian);
                    let run = match pedestrian.walk.instruction {
                        super::PedestrianPace::Run => true,
                        super::PedestrianPace::Walk => false,
                        _ => pedestrian.running,
                    };
                    let free = if pedestrian.walk.instruction != super::PedestrianPace::Auto {
                        pedestrian.preferred_pace()
                    } else if run {
                        (pedestrian.speed.max(pedestrian.walk.pace)
                            + NetworkPedestrian::GAIT_ACCEL * dt)
                            .min(NetworkPedestrian::RUN_SPEED)
                    } else {
                        pedestrian.walk.pace
                    };
                    let pace = self.walk_speed(pedestrian, free, dt, group);
                    let (forward, side) =
                        self.crossing_velocity(pedestrian, crossing, pace, dt, near)?;
                    let travel = (forward * dt).min(end - start);
                    let shift = pedestrian.walk.crossing_shift;
                    let pose_at =
                        |s, fraction| avoidance::shifted(path, s, shift + side * dt * fraction);
                    let samples = (travel / 0.2).ceil().max(1.0) as usize;
                    let mut progress = start;
                    let mut fraction = 0.;
                    for step in 1..=samples {
                        let next = if step == samples {
                            (start + travel).min(end)
                        } else {
                            start + travel * (step as f64 / samples as f64)
                        };
                        let f = step as f64 / samples as f64;
                        if blocked_by_body(pedestrian, pose_at(next, f)?) {
                            break;
                        }
                        progress = next;
                        fraction = f;
                    }
                    pedestrian.walk.crossing_shift = shift + side * dt * fraction;
                    pedestrian.walk.crossing_side_mps = side * fraction;
                    pedestrian.speed = ((progress - start) / dt).hypot(side * fraction).min(pace);
                    if progress == end {
                        let (index, station) = crossing.sidewalks[usize::from(from_start)];
                        let sidewalk = &self.sidewalks[index];
                        pedestrian.running = false;
                        if let Some(route) = &mut pedestrian.walk.journey {
                            let next = route.advance();
                            debug_assert_eq!(next.from.sidewalk, index);
                        }
                        pedestrian.walk.last_crossing = Some((crosswalk_id, 8.0));
                        pedestrian.sidewalk_index = index;
                        pedestrian.pose = pose_at(end, fraction)?;
                        let landed_off_axis = pedestrian.walk.crossing_shift.abs() > 0.08;
                        pedestrian.walk.crossing_shift = 0.;
                        pedestrian.walk.crossing_side_mps = 0.;
                        let tangent = sidewalk.pose(station, 1.0)?.yaw;
                        let heading = crossing.heading(from_start, false);
                        let along = (heading - tangent).sin();
                        pedestrian.s_along_path = if landed_off_axis {
                            sidewalk.station_at(pedestrian.pose.position.xy())
                        } else {
                            (station + crossing.offset * along).clamp(0.0, sidewalk.length())
                        };
                        pedestrian.direction = if station < 0.8 {
                            1.0
                        } else if sidewalk.length() - station < 0.8 {
                            -1.0
                        } else {
                            along.signum()
                        };
                        pedestrian.behavior = PedestrianBehaviorState::SidewalkWalk {
                            waypoint_index: index,
                        };
                    } else {
                        pedestrian.s_along_path = progress;
                        pedestrian.pose = pose_at(progress, fraction)?;
                        if pedestrian.speed > 0.05 {
                            pedestrian.pose.yaw += side.atan2(forward);
                        }
                    }
                }
                PedestrianBehaviorState::Jaywalking { .. }
                | PedestrianBehaviorState::SidewalkRide { .. } => {
                    unreachable!("invalid OpenDRIVE pedestrian state")
                }
            }
            let other_at = |j: usize| {
                if j < i {
                    &moved[j]
                } else {
                    &pending[j - i - 1]
                }
            };
            // A waiting walker can graze a neighbour on the last step
            // to the curb. A passer-by can also block someone arriving
            // from another strip. Slide along the tangent in both cases.
            if previous.sudden_cross.is_none()
                && self.pedestrian_model() == super::PedestrianModel::MovaraNative
                && previous.sidewalk_index == pedestrian.sidewalk_index
                && let Some(area) = sidewalk.surface
            {
                let waiting = matches!(
                    previous.behavior,
                    PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                );
                let passing = matches!(
                    previous.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                ) && matches!(
                    pedestrian.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                );
                if (waiting || passing)
                    && previous.pose.position != pedestrian.pose.position
                    && let Some(other) = near
                        .walkers
                        .within(
                            previous.pose.position,
                            max_displacement + 4. * NetworkPedestrian::RADIUS,
                        )
                        .filter(|&j| j != i && j < count)
                        .filter(|&j| {
                            let q = other_at(j);
                            (waiting
                                || matches!(q.behavior, PedestrianBehaviorState::Crossing { .. }))
                                && swept_walk_overlap(previous.pose, pedestrian.pose, q.pose)
                        })
                        .min()
                        .map(other_at)
                    && let Some(probe) = avoidance::curb_step(
                        previous.pose.position,
                        pedestrian.pose.position,
                        other.pose.position,
                    )
                {
                    let surface = &self.network.road_surfaces[area];
                    if surface.ground(probe.xy()).is_some()
                        && surface.clear_step(previous.pose.position.xy(), probe.xy())
                    {
                        pedestrian.pose.position = probe;
                        if passing {
                            pedestrian.s_along_path = sidewalk.station_at(probe.xy());
                        }
                    }
                }
            }
            if previous.sudden_cross.is_none() {
                let mut destination = pedestrian.pose;
                let from = previous.pose.position;
                let to = destination.position;
                let delta = (to.x - from.x).hypot(to.y - from.y).hypot(to.z - from.z);
                let budget = pedestrian
                    .speed
                    .max(previous.speed)
                    .max(pedestrian.preferred_pace())
                    * dt;
                if delta > budget {
                    destination.position = blend_point(from, to, budget / delta);
                    // The physical pose may still be catching up to the path station.
                    if let Some(route) = &mut pedestrian.walk.journey {
                        route.arrived = false;
                    }
                }
                destination.yaw = turn_toward(previous.pose.yaw, destination.yaw, dt);
                pedestrian.pose = destination;
            }
            // The index contains original poses. Expand the swept query by
            // the largest accepted displacement so it includes moved walkers
            // even across a strip boundary or on a long integration step.
            let from = previous.pose.position;
            let to = pedestrian.pose.position;
            let displacement = (to.x - from.x).abs().max((to.y - from.y).abs());
            let reach = displacement + max_displacement + 2. * NetworkPedestrian::RADIUS;
            let blocked = near
                .walkers
                .within(from, reach)
                .filter(|&j| j != i && j < count)
                .any(|j| swept_walk_overlap(previous.pose, pedestrian.pose, other_at(j).pose))
                || self
                    .sidewalk_cyclists
                    .iter()
                    .any(|other| pedestrian.overlaps_user(pedestrian.pose, other))
                || group
                    .iter()
                    .copied()
                    .filter(|&j| j != i)
                    .any(|j| self.blocks_departure(pedestrian, &previous, other_at(j)));
            if blocked
                || (previous.sudden_cross.is_none()
                    && blocked_by_body(pedestrian, pedestrian.pose)
                    && !blocked_by_body(&previous, previous.pose))
            {
                *pedestrian = previous;
                pedestrian.speed = 0.0;
            } else {
                max_displacement = max_displacement.max(displacement);
                if pedestrian.sidewalk_index != previous.sidewalk_index {
                    groups.entry(pedestrian.sidewalk_index).or_default().push(i);
                }
            }
        }
        Ok(pedestrians)
    }

    /// Compare occupancy intervals at the actual intersection of the two
    /// paths. A slowing vehicle must be able to stop before the crossing.
    fn accepts_gap(
        &self,
        p: &NetworkPedestrian,
        crossing: &PedestrianCrossing,
        near: &Neighborhood,
    ) -> bool {
        if self.pedestrian_model() != super::PedestrianModel::MovaraNative {
            return true;
        }
        let path = crossing.path_from(p.sidewalk_index);
        for i in near.vehicles.within(
            path.points[0],
            path.length() + 80. + near.radius + NetworkPedestrian::RADIUS,
        ) {
            let car = self.road_user_at(i);
            if car.speed < 0.15 {
                continue;
            }
            let (length, width, height) = car.dimensions(self.config);
            let (sin, cos) = car.pose.yaw.sin_cos();
            let braking = -(cos * car.realized_acceleration.x + sin * car.realized_acceleration.y);
            for (k, pair) in path.points.windows(2).enumerate() {
                let (a, b) = (pair[0], pair[1]);
                let side =
                    |q: Vec3| (q.y - car.pose.position.y) * cos - (q.x - car.pose.position.x) * sin;
                let (u, v) = (side(a), side(b));
                if u * v > 0.0 || (u - v).abs() < 1e-6 {
                    continue;
                }
                let t = u / (u - v);
                let point = blend_point(a, b, t);
                if are_vertically_separated(
                    point.z,
                    NetworkPedestrian::HEIGHT,
                    car.pose.position.z,
                    height,
                ) {
                    continue;
                }
                let distance =
                    (point.x - car.pose.position.x) * cos + (point.y - car.pose.position.y) * sin;
                let front = distance - length * 0.5 - NetworkPedestrian::RADIUS;
                if distance < -0.5 * length || front > 80.0 {
                    continue;
                }
                if braking > 0.8 && car.speed * car.speed / (2.0 * braking) + 1.0 < front {
                    continue;
                }
                let walk = path.stations[k] + t * (path.stations[k + 1] - path.stations[k]);
                let radius = width * 0.5 + NetworkPedestrian::RADIUS;
                let enter = ((walk - radius) / p.preferred_pace()).max(0.0);
                let leave = (walk + radius) / p.preferred_pace() + 0.5;
                if front / car.speed < leave + 0.8
                    && (distance + length * 0.5) / car.speed + 0.6 > enter
                {
                    return false;
                }
            }
        }
        true
    }

    fn crossing_threat(&self, pedestrian: &NetworkPedestrian) -> bool {
        self.road_users().any(|vehicle| {
            let (_, width, height) = vehicle.dimensions(self.config);
            if vehicle.speed < 1.0
                || are_vertically_separated(
                    pedestrian.pose.position.z,
                    NetworkPedestrian::HEIGHT,
                    vehicle.pose.position.z,
                    height,
                )
            {
                return false;
            }
            let (sin, cos) = vehicle.pose.yaw.sin_cos();
            let dx = pedestrian.pose.position.x - vehicle.pose.position.x;
            let dy = pedestrian.pose.position.y - vehicle.pose.position.y;
            let (walk_sin, walk_cos) = pedestrian.pose.yaw.sin_cos();
            let vx = vehicle.speed * cos - pedestrian.speed * walk_cos;
            let vy = vehicle.speed * sin - pedestrian.speed * walk_sin;
            let closing = dx * vx + dy * vy;
            let time = closing / (vx * vx + vy * vy).max(0.01);
            (0.0..=2.3).contains(&time)
                && dx.hypot(dy) <= 13.0
                && (dx - time * vx).hypot(dy - time * vy) <= width / 2.0 + 1.8
        })
    }

    fn crosswalk_clear(&self, crosswalk_id: u32, near: &Neighborhood) -> bool {
        let crossing = self.pedestrian_crossings[crosswalk_id as usize]
            .as_ref()
            .expect("pedestrian crosses only connected routes");
        !near
            .vehicles
            .within(
                crossing.path.points[0],
                crossing.path.length()
                    + 2. * NetworkPedestrian::RADIUS
                    + crossing.offset
                    + near.radius,
            )
            .any(|i| {
                crossing.occupied_by(super::lateral::Body::observed(
                    self.road_user_at(i),
                    self.config,
                ))
            })
    }

    /// A clear gap between vehicles is not enough to start a lateral
    /// movement. A pedestrian at the flank can resume crossing as soon as
    /// the front passes, while the rear corner still sweeps towards them.
    pub(super) fn pedestrian_blocks_change(
        &self,
        car: &NetworkVehicle,
        change: super::LaneChange,
        frame: &super::native::Frame,
        accel: f64,
    ) -> Result<bool, CoreError> {
        let mut active = std::collections::BTreeSet::new();
        for p in &frame.pedestrians {
            match p.behavior {
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => {
                    active.insert(crosswalk_id);
                }
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id }
                    if frame.crossing_permitted.contains(&crosswalk_id) =>
                {
                    active.insert(crosswalk_id);
                }
                _ => {}
            }
        }
        if active.is_empty() {
            return Ok(false);
        }
        let mut body = super::lateral::Body::observed(car, self.config);
        let lane = &self.network.driving_lanes[car.lane_index];
        let horizon = change.signal_lead_s + change.duration_s;
        let travel = (car.speed * horizon + 0.5 * accel * horizon * horizon)
            .min(lane.length - car.s_along_lane)
            .max(0.);
        // Cover both limits of the swept strip even if the driver brakes
        // or accelerates during signalling. Include the current rear bumper.
        let samples = travel.ceil().max(1.) as usize;
        for id in active {
            let Some(crossing) = &self.pedestrian_crossings[id as usize] else {
                continue;
            };
            for i in 0..=samples {
                let station = car.s_along_lane + travel * i as f64 / samples as f64;
                for (index, s) in [
                    (lane.index, station),
                    (
                        change.target_lane,
                        change.target_station(&self.network, station),
                    ),
                ] {
                    body.pose = self
                        .network
                        .sample_lane_pose(index, s.min(self.network.driving_lanes[index].length))?;
                    if crossing.occupied_by(body) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    pub(super) fn pedestrian_yield_distance_within<'a>(
        &self,
        vehicle: &NetworkVehicle,
        pedestrians: impl IntoIterator<Item = &'a NetworkPedestrian>,
        range_m: f64,
        view: Option<&super::native::Frame>,
    ) -> (f64, Option<u64>) {
        let position = vehicle.pose.position;
        let (sin, cos) = vehicle.pose.yaw.sin_cos();
        let (length, width, height) = vehicle.dimensions(self.config);
        let half_length = length * 0.5;
        let half_width = width * 0.5;
        let mut nearest = (f64::INFINITY, None);
        let mut consider = |d: f64, id: u64| {
            if d < nearest.0 {
                nearest = (d, Some(id));
            }
        };
        let native = view.is_some();
        for pedestrian in pedestrians {
            if are_vertically_separated(
                position.z,
                height,
                pedestrian.pose.position.z,
                pedestrian.height(),
            ) {
                continue;
            }
            let dx = pedestrian.pose.position.x - position.x;
            let dy = pedestrian.pose.position.y - position.y;
            let forward = dx * cos + dy * sin;
            let lateral = dy * cos - dx * sin;
            // If a pedestrian has stopped against the side of a vehicle already on
            // the crosswalk, keeping that vehicle stopped also blocks every step
            // of the pedestrian. Only release straight, low-speed clearance past
            // the flank. A person in front, or a bend sweeping into them, still
            // commands braking.
            if native
                && pedestrian.speed < 0.05
                && matches!(
                    pedestrian.behavior,
                    PedestrianBehaviorState::Crossing { .. }
                )
                && forward.abs() < half_length
                && lateral.abs() >= half_width + NetworkPedestrian::RADIUS - 1e-6
                && vehicle.lane_change.is_none()
                && vehicle.speed < 1.6
            {
                let lane = &self.network.driving_lanes[vehicle.lane_index];
                let distance = (forward + half_length + NetworkPedestrian::RADIUS).max(0.);
                // The distance to the flank depends on the walker's stopping
                // horizon. Check the whole sweep until the rear has passed.
                let samples = (distance / 0.15).ceil().max(1.);
                if (1..=samples as usize).all(|i| {
                    let s = vehicle.s_along_lane + distance * i as f64 / samples;
                    let (index, station) = if s <= lane.length {
                        (lane.index, s)
                    } else if let Some(next) =
                        vehicle
                            .planned_successor
                            .or(match lane.successors.as_slice() {
                                [n] => Some(*n),
                                _ => None,
                            })
                    {
                        (next, s - lane.length)
                    } else {
                        return false;
                    };
                    self.network
                        .sample_lane_pose(index, station)
                        .is_ok_and(|mut pose| {
                            if let Some(path) = vehicle.lateral
                                && path.active(index, station)
                            {
                                path.apply(&mut pose, station);
                            }
                            !footprints_overlap(
                                Footprint::Rectangle { length, width },
                                pose,
                                pedestrian.footprint(),
                                pedestrian.pose,
                            )
                        })
                }) {
                    continue;
                }
            }
            let buffer = half_length + NetworkPedestrian::RADIUS + CROSS_LANE_MARGIN_M;
            if (0.0..range_m).contains(&forward) && lateral.abs() <= half_width + 0.6 {
                consider((forward - buffer).max(0.0), pedestrian.id);
            }
            if let Some(route) = pedestrian.sudden_cross {
                let across =
                    (route.end.y - route.start.y) * cos - (route.end.x - route.start.x) * sin;
                if across.abs() > 0.35 * route.length {
                    let fraction = -lateral / across;
                    let station = forward
                        + fraction
                            * ((route.end.x - route.start.x) * cos
                                + (route.end.y - route.start.y) * sin);
                    let lookahead = if range_m == CROSS_LANE_RANGE_M {
                        range_m.max((vehicle.speed.powi(2) / 6.0 + buffer).min(48.0))
                    } else {
                        range_m
                    };
                    // Native projects the sampled walking direction, without
                    // using the scripted landing point as a future observation.
                    let approaches = if native {
                        fraction >= 0.0 && -lateral / across.signum() <= lookahead
                    } else {
                        (0.0..=1.0 - route.progress / route.length).contains(&fraction)
                    };
                    if approaches && (0.0..lookahead).contains(&station) {
                        consider((station - buffer - 0.6).max(0.0), pedestrian.id);
                    }
                }
                continue;
            }
            let (crosswalk_id, waiting) = match pedestrian.behavior {
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => (crosswalk_id, false),
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } if native => {
                    (crosswalk_id, true)
                }
                _ => continue,
            };
            let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                .as_ref()
                .expect("pedestrian crosses only connected routes");
            let path = crossing.path_from(pedestrian.sidewalk_index);
            if waiting && view.is_none_or(|v| !v.crossing_permitted.contains(&crosswalk_id)) {
                continue;
            }
            let progress = if waiting {
                0.0
            } else {
                pedestrian.s_along_path
            };
            let range_m = if native && range_m == CROSS_LANE_RANGE_M {
                range_m.max((vehicle.speed * 1.2 + vehicle.speed.powi(2) / 5.6 + buffer).min(65.0))
            } else {
                range_m
            };
            for (index, pair) in path.points.windows(2).enumerate() {
                if path.stations[index + 1] <= progress {
                    continue;
                }
                let a = if path.stations[index] <= progress {
                    pedestrian.pose.position
                } else {
                    pair[0]
                };
                let b = pair[1];
                let walk_length = (b.x - a.x).hypot(b.y - a.y);
                if walk_length == 0.0 {
                    continue;
                }
                let (walk_cos, walk_sin) = ((b.x - a.x) / walk_length, (b.y - a.y) / walk_length);
                let across = cos * walk_sin - sin * walk_cos;
                if across.abs() <= 0.35 {
                    continue;
                }
                let (dx, dy) = (a.x - position.x, a.y - position.y);
                let lateral = dy * cos - dx * sin;
                let walk_station = -lateral / across;
                let station =
                    dx * cos + dy * sin + walk_station * (cos * walk_cos + sin * walk_sin);
                if (0.0..range_m).contains(&station) && (0.0..=walk_length).contains(&walk_station)
                {
                    // Never demand a last-instant stop from a vehicle too close
                    // to yield comfortably to someone still on the pavement.
                    if !waiting || station - buffer >= vehicle.speed.powi(2) / (2.0 * 3.5) {
                        consider((station - buffer).max(0.0), pedestrian.id);
                    }
                }
            }
        }
        nearest
    }
}

pub(super) fn spawn_pedestrians(
    sidewalks: &[WalkingPath],
    crossings: &[Option<PedestrianCrossing>],
    seed: u64,
    next_id: &mut u64,
    requested: Option<usize>,
    ambient: bool,
    mut people: Vec<NetworkPedestrian>,
) -> Result<Vec<NetworkPedestrian>, CoreError> {
    if u32::try_from(crossings.len()).is_err() {
        return Err(map_error("too many crosswalks"));
    }
    let mut rng = DeterministicRng::from_seed_and_entity(seed, u64::MAX);
    let mut candidates = Vec::new();
    for (index, sidewalk) in sidewalks.iter().enumerate() {
        if sidewalk.length() >= 6.0 {
            let entrance = crossings
                .iter()
                .flatten()
                .flat_map(|crossing| crossing.sidewalks)
                .find(|&(sidewalk_index, _)| sidewalk_index == index)
                .map(|(_, station)| station);
            // Distribute ambient pedestrians along the whole network. Scripted
            // populations retain the preferred crossing entrances for scenarios.
            let entrance = entrance.filter(|_| !ambient || rng.next_f64() < 0.25);
            candidates.push((
                !ambient && entrance.is_none(),
                rng.next_u64(),
                index,
                entrance,
            ));
        }
    }
    candidates.sort_unstable_by_key(|&(unconnected, rank, index, _)| (unconnected, rank, index));
    // Keep the original preference for crossings, then populate long paths
    // in rounds. Disjoint slots permit more than one person on a sidewalk.
    let length: f64 = candidates
        .iter()
        .map(|&(_, _, i, _)| sidewalks[i].length())
        .sum();
    let target = requested
        .unwrap_or_else(|| ((length / 120.0).ceil() as usize).max(candidates.len().min(10)));
    let reserved = people.len();
    let mut round = 0usize;
    while people.len() - reserved < target {
        let mut has_room = false;
        for &(_, _, index, entrance) in &candidates {
            if people.len() - reserved >= target {
                break;
            }
            let path = &sidewalks[index];
            let length = path.length();
            if (round as f64) * 1.6 + 1.0 >= length {
                continue;
            }
            has_room = true;
            let prefer_forward = rng.next_f64() < 0.5;
            let (station, direction) = if let Some(stop) = entrance.filter(|_| round == 0) {
                let dir = if length - stop < 1.0 || (stop >= 1.0 && prefer_forward) {
                    1.0
                } else {
                    -1.0
                };
                let space = if dir > 0.0 { stop } else { length - stop };
                (stop - dir * rng.next_range_f64(1.0, 4.0).min(space), dir)
            } else {
                let station = if round == 0 {
                    rng.next_range_f64(0.5, length - 0.5)
                } else {
                    round as f64 * 1.6
                };
                (
                    station,
                    if prefer_forward || path.offset < NetworkPedestrian::RADIUS {
                        1.0
                    } else {
                        -1.0
                    },
                )
            };
            let pose = path.walk_pose(station, direction)?;
            let mut person = NetworkPedestrian {
                planned: None,
                accident: None,
                id: *next_id,
                pose,
                speed: 0.0,
                running: false,
                behavior: PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: index,
                },
                sidewalk_index: index,
                s_along_path: station,
                direction,
                sudden_cross: None,
                cyclist: false,
                walk: Default::default(),
            };
            if people.iter().any(|other| person.overlaps_user(pose, other)) {
                continue;
            }
            let mut profile = DeterministicRng::from_seed_and_entity(seed ^ 0x7761_6c6b, person.id);
            person.walk.pace = profile.next_range_f64(1.20, 1.45);
            if ambient {
                person.walk.roaming = Some(profile);
            }
            person.speed = person.walk.pace;
            people.push(person);
            *next_id += 1;
        }
        if !has_room {
            break;
        }
        round += 1;
    }
    if requested.is_some() && people.len() - reserved < target {
        return Err(map_error(format!(
            "only {} safe pedestrian slots for {target} requested walkers",
            people.len() - reserved
        )));
    }
    Ok(people)
}
