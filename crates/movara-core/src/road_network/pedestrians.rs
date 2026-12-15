//! Sidewalk and crosswalk topology, pedestrian navigation, and crossing clearance.

use std::f64::consts::PI;

use crate::contact::footprints_overlap;
use crate::entity::{Footprint, PedestrianBehaviorState};
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, Vec3, normalize_angle};
use crate::road_layout::map_error;
use crate::signal::{SignalColor, SignalGroup};

use super::SignalizedJunction;
use super::geometry::{blend_point, sample_segment_pose, signal_group_for_direction};
use super::{
    CROSS_LANE_RANGE_M, Crosswalk3D, NetworkPedestrian, NetworkVehicle, OpenWorldTraffic,
    are_vertically_separated,
};
use crate::signal_control::JunctionSignalController;

pub(super) const CROSS_LANE_MARGIN_M: f64 = 1.8;

impl NetworkPedestrian {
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
    points: Vec<Vec3>,
    stations: Vec<f64>,
    pub(super) offset: f64,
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
    pub(super) path: WalkingPath,
    offset: f64,
    heading: f64,
    group: SignalGroup,
    junction_id: Option<u64>,
}

impl PedestrianCrossing {
    fn shifted(&self, mut point: Vec3, from_start: bool) -> Vec3 {
        let (sin, cos) = self.heading.sin_cos();
        let offset = if from_start {
            self.offset
        } else {
            -self.offset
        };
        point.x += offset * sin;
        point.y -= offset * cos;
        point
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

pub(super) fn connect_crosswalk(
    crosswalk: &Crosswalk3D,
    sidewalks: &[WalkingPath],
    junctions: &[SignalizedJunction],
) -> Result<Option<PedestrianCrossing>, CoreError> {
    let (sin, cos) = crosswalk.heading.sin_cos();
    let edge = |sign: f64| {
        Vec3::new(
            crosswalk.center.x + sign * 0.5 * crosswalk.length * cos,
            crosswalk.center.y + sign * 0.5 * crosswalk.length * sin,
            crosswalk.center.z,
        )
    };
    let connect = |sign: f64| {
        let edge = edge(sign);
        let mut best = None;
        let mut best_distance = 4.0;
        for (sidewalk_index, sidewalk) in sidewalks
            .iter()
            .enumerate()
            .filter(|(_, path)| path.length() >= 6.0)
        {
            for (index, points) in sidewalk.points.windows(2).enumerate() {
                let [a, b] = [points[0], points[1]];
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let length = dx.hypot(dy);
                if length == 0.0 {
                    continue;
                }
                let fraction = (((edge.x - a.x) * (dx / length) + (edge.y - a.y) * (dy / length))
                    / length)
                    .clamp(0.0, 1.0);
                let point = blend_point(a, b, fraction);
                let side =
                    (point.x - crosswalk.center.x) * cos + (point.y - crosswalk.center.y) * sin;
                let distance = (point.x - edge.x).hypot(point.y - edge.y);
                if side * sign >= 0.25 * crosswalk.length
                    && (point.z - edge.z).abs() <= 1.0
                    && distance < best_distance
                {
                    best_distance = distance;
                    let s = sidewalk.stations[index]
                        + fraction * (sidewalk.stations[index + 1] - sidewalk.stations[index]);
                    best = Some((sidewalk_index, s, point));
                }
            }
        }
        best
    };
    let (Some((a, s_a, point_a)), Some((b, s_b, point_b))) = (connect(-1.0), connect(1.0)) else {
        return Ok(None);
    };
    if a == b {
        return Ok(None);
    }
    let junction = junctions
        .iter()
        .filter_map(|junction| {
            let distance = (junction.center.x - crosswalk.center.x)
                .hypot(junction.center.y - crosswalk.center.y);
            (distance <= 35.0 && (junction.center.z - crosswalk.center.z).abs() <= 2.0)
                .then_some((junction, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(j, _)| j);
    let (sin, cos) = (crosswalk.heading - junction.map_or(0., |j| j.signal_heading)).sin_cos();
    Ok(Some(PedestrianCrossing {
        sidewalks: [(a, s_a), (b, s_b)],
        path: WalkingPath::new(&[point_a, edge(-1.0), edge(1.0), point_b])?,
        heading: crosswalk.heading,
        offset: ((crosswalk.width - 0.8) * 0.5).clamp(0.0, 0.46),
        group: signal_group_for_direction(cos, sin),
        junction_id: junction.map(|j| j.junction_id),
    }))
}

fn turn_toward(from: f64, to: f64, dt: f64) -> f64 {
    normalize_angle(from + normalize_angle(to - from).clamp(-3.2 * dt, 3.2 * dt))
}

fn swept_walk_overlap(from: Pose3, to: Pose3, other: Pose3) -> bool {
    let a = from.position;
    let b = to.position;
    let c = other.position;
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
        let mut line = Vec::new();
        for leg in &route.legs {
            let sidewalk = &self.sidewalks[leg.from.sidewalk];
            let (a, b) = (leg.from.s, leg.to_s);
            let dir = if b < a { -1. } else { 1. };
            let first = line.len();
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
            if let super::WalkExit::Crosswalk(id) = leg.exit {
                let crossing = self.pedestrian_crossings[id]
                    .as_ref()
                    .expect("walk graph contains only connected crossings");
                let forward = crossing.sidewalks[0].0 == leg.from.sidewalk;
                let first = line.len();
                line.extend(
                    crossing
                        .path
                        .points
                        .iter()
                        .map(|&p| crossing.shifted(p, forward)),
                );
                if !forward {
                    line[first..].reverse();
                }
            }
        }
        line.dedup();
        Ok((route, line))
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
        self.road_users().any(|vehicle| {
            let (length, width, height) = vehicle.dimensions(self.config);
            !are_vertically_separated(
                pose.position.z,
                user.height(),
                vehicle.pose.position.z,
                height,
            ) && footprints_overlap(
                user.footprint(),
                pose,
                Footprint::Rectangle { length, width },
                vehicle.pose,
            )
        }) || self.hazards.iter().any(|hazard| {
            hazard.kind.is_blocking() && hazard.overlaps(pose, user.footprint(), user.height())
        })
    }

    fn advance_on_sidewalk(
        &self,
        person: &mut NetworkPedestrian,
        dt: f64,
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
            if leg.to_s != s {
                person.direction = (leg.to_s - s).signum();
            }
        }
        let dir = person.direction;
        let free = (person.speed - NetworkPedestrian::GAIT_ACCEL * dt).max(person.walk.pace);
        let pace = self.walk_speed(person, free, dt);
        let travel = pace * dt;
        let (stop, exit) = if let Some(leg) = planned {
            (leg.to_s, leg.exit)
        } else {
            // Free walking still takes the first crossing it encounters.
            self.pedestrian_crossings
                .iter()
                .enumerate()
                .filter_map(|(id, crossing)| {
                    if person
                        .walk
                        .last_crossing
                        .is_some_and(|(last, _)| last as usize == id)
                    {
                        return None;
                    }
                    let station = crossing
                        .as_ref()?
                        .sidewalks
                        .iter()
                        .find(|&&(index, _)| index == person.sidewalk_index)?
                        .1;
                    let distance = (station - s) * dir;
                    (distance > 1e-8 && distance <= travel).then_some((id, station, distance))
                })
                .min_by(|a, b| a.2.total_cmp(&b.2))
                .map(|(id, station, _)| (station, WalkExit::Crosswalk(id)))
                .unwrap_or((
                    if dir > 0. { sidewalk.length() } else { 0. },
                    WalkExit::Join,
                ))
        };
        let next = if dir > 0. {
            (s + travel).min(stop)
        } else {
            (s - travel).max(stop)
        };
        person.s_along_path = next;
        person.speed = ((next - s).abs() / dt).min(pace);
        person.pose = sidewalk.walk_pose(next, dir)?;
        if let Some((last, remaining)) = person.walk.last_crossing {
            let remaining = remaining - (next - s).abs();
            person.walk.last_crossing = (remaining > 0.).then_some((last, remaining));
        }
        if next != stop {
            return Ok(());
        }
        match exit {
            WalkExit::Destination => {
                person.speed = 0.;
                if let Some(route) = &mut person.walk.journey {
                    route.arrived = true;
                }
            }
            WalkExit::Crosswalk(id) => {
                person.pose = sidewalk.pose(stop, dir)?;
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
        if other_id == id {
            let p = walker.pose.position;
            let q = other.pose.position;
            let (sin, cos) = curb.yaw.sin_cos();
            let ahead = (q.x - p.x) * cos + (q.y - p.y) * sin;
            return other.sidewalk_index == walker.sidewalk_index
                && ahead > 0.
                && (q.x - curb.position.x).hypot(q.y - curb.position.y) < diameter;
        }
        let route = self.pedestrian_crossings[other_id as usize]
            .as_ref()
            .expect("connected crossing");
        let forward = route.sidewalks[0].0 == other.sidewalk_index;
        if route.sidewalks[usize::from(forward)].0 != walker.sidewalk_index
            || route.path.length() - other.s_along_path > 3.0
        {
            return false;
        }
        let end = if forward {
            route.path.points.last().unwrap()
        } else {
            &route.path.points[0]
        };
        let landing = route.shifted(*end, forward);
        (curb.position.x - landing.x).hypot(curb.position.y - landing.y) < diameter
    }

    pub(super) fn advance_pedestrians(
        &self,
        signals: &JunctionSignalController,
        dt: f64,
    ) -> Result<Vec<NetworkPedestrian>, CoreError> {
        let mut pedestrians = self.pedestrians.clone();
        // Compute preferences against step-start positions. Reserve accepted
        // footfalls in stable actor order, including actors about to leave a crossing.
        for i in 0..pedestrians.len() {
            let (moved, rest) = pedestrians.split_at_mut(i);
            let (pedestrian, pending) = rest.split_first_mut().unwrap();
            if pedestrian.accident.is_some() {
                continue;
            }
            let previous = pedestrian.clone();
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
                    self.advance_on_sidewalk(pedestrian, dt)?;
                }
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                    let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    // Stand on the right of the crossing entrance. Even at a
                    // single-file crossing leave the opposite landing free.
                    let heading = self.network.crosswalks[crosswalk_id as usize].heading;
                    let yaw = normalize_angle(
                        heading
                            + if from_start {
                                0.0
                            } else {
                                std::f64::consts::PI
                            },
                    );
                    let mut curb = sidewalk.pose(pedestrian.s_along_path, 1.0)?;
                    let offset = if crossing.offset < NetworkPedestrian::RADIUS + 0.03 {
                        0.80
                    } else {
                        crossing.offset
                    };
                    let station = (pedestrian.s_along_path + offset * (yaw - curb.yaw).sin())
                        .clamp(0.0, sidewalk.length());
                    curb = sidewalk.pose(station, 1.0)?;
                    curb.yaw = yaw;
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
                        || !self.crosswalk_clear(crosswalk_id)
                        || (unsignalized && !self.accepts_gap(pedestrian, crossing))
                        || moved.iter().chain(pending.iter()).any(entry_blocked)
                    {
                        continue;
                    } else {
                        let target = if from_start {
                            crossing.path.points.last()
                        } else {
                            crossing.path.points.first()
                        }
                        .expect("crossing has endpoints")
                        .xy();
                        pedestrian.s_along_path = 0.0;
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
                    let end = crossing.path.length();
                    let start = pedestrian.s_along_path;
                    let direction = if from_start { 1.0 } else { -1.0 };
                    let pose_at = |progress| {
                        let mut pose = crossing.path.pose(
                            if from_start { progress } else { end - progress },
                            direction,
                        )?;
                        pose.position = crossing.shifted(pose.position, from_start);
                        Ok::<_, CoreError>(pose)
                    };
                    pedestrian.running |= crossing.color(signals) != SignalColor::Green
                        || crossing.green_expiring(signals, end - start, pedestrian.walk.pace)
                        || self.crossing_threat(pedestrian);
                    let free = if pedestrian.running {
                        (pedestrian.speed.max(pedestrian.walk.pace)
                            + NetworkPedestrian::GAIT_ACCEL * dt)
                            .min(NetworkPedestrian::RUN_SPEED)
                    } else {
                        pedestrian.walk.pace
                    };
                    let pace = self.walk_speed(pedestrian, free, dt);
                    let travel = (pace * dt).min(end - start);
                    let samples = (travel / 0.2).ceil().max(1.0) as usize;
                    let mut progress = start;
                    for step in 1..=samples {
                        let next = if step == samples {
                            (start + travel).min(end)
                        } else {
                            start + travel * (step as f64 / samples as f64)
                        };
                        if self.crossing_pose_blocked(pose_at(next)?) {
                            break;
                        }
                        progress = next;
                    }
                    pedestrian.speed = ((progress - start) / dt).min(pace);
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
                        pedestrian.pose = pose_at(end)?;
                        let tangent = sidewalk.pose(station, 1.0)?.yaw;
                        let heading = self.network.crosswalks[crosswalk_id as usize].heading;
                        let along = direction * (heading - tangent).sin();
                        pedestrian.s_along_path =
                            (station + crossing.offset * along).clamp(0.0, sidewalk.length());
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
                        pedestrian.pose = pose_at(progress)?;
                    }
                }
                PedestrianBehaviorState::Jaywalking { .. }
                | PedestrianBehaviorState::SidewalkRide { .. } => {
                    unreachable!("invalid OpenDRIVE pedestrian state")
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
                    .max(pedestrian.walk.pace)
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
            let blocked = moved
                .iter()
                .chain(pending.iter())
                .chain(&self.sidewalk_cyclists)
                .any(|other| {
                    if other.is_sidewalk_cyclist() {
                        return pedestrian.overlaps_user(pedestrian.pose, other);
                    }
                    swept_walk_overlap(previous.pose, pedestrian.pose, other.pose)
                });
            if blocked
                || (previous.sudden_cross.is_none()
                    && self.crossing_pose_blocked(pedestrian.pose)
                    && !self.crossing_pose_blocked(previous.pose))
            {
                *pedestrian = previous;
                pedestrian.speed = 0.0;
            }
        }
        Ok(pedestrians)
    }

    /// Compare occupancy intervals at the actual intersection of the two
    /// paths. A slowing vehicle must be able to stop before the crossing.
    fn accepts_gap(&self, p: &NetworkPedestrian, crossing: &PedestrianCrossing) -> bool {
        if self.pedestrian_model() != super::PedestrianModel::MovaraNative {
            return true;
        }
        let forward = crossing.sidewalks[0].0 == p.sidewalk_index;
        for car in self.road_users() {
            if car.speed < 0.15 {
                continue;
            }
            let (length, width, height) = car.dimensions(self.config);
            let (sin, cos) = car.pose.yaw.sin_cos();
            let braking = -(cos * car.realized_acceleration.x + sin * car.realized_acceleration.y);
            for (k, pair) in crossing.path.points.windows(2).enumerate() {
                let (a, b) = (
                    crossing.shifted(pair[0], forward),
                    crossing.shifted(pair[1], forward),
                );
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
                let station = crossing.path.stations[k]
                    + t * (crossing.path.stations[k + 1] - crossing.path.stations[k]);
                let walk = if forward {
                    station
                } else {
                    crossing.path.length() - station
                };
                let radius = width * 0.5 + NetworkPedestrian::RADIUS;
                let enter = ((walk - radius) / p.walk.pace).max(0.0);
                let leave = (walk + radius) / p.walk.pace + 0.5;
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

    fn crossing_pose_blocked(&self, pose: Pose3) -> bool {
        let pedestrian_shape = Footprint::Circle {
            radius: NetworkPedestrian::RADIUS,
        };
        self.road_users().any(|vehicle| {
            let (length, width, height) = vehicle.dimensions(self.config);
            !are_vertically_separated(
                pose.position.z,
                NetworkPedestrian::HEIGHT,
                vehicle.pose.position.z,
                height,
            ) && footprints_overlap(
                pedestrian_shape,
                pose,
                Footprint::Rectangle { length, width },
                vehicle.pose,
            )
        })
    }

    fn crosswalk_clear(&self, crosswalk_id: u32) -> bool {
        let crossing = self.pedestrian_crossings[crosswalk_id as usize]
            .as_ref()
            .expect("pedestrian crosses only connected routes");
        // Check the sidewalk connectors as well as the painted part of the crossing.
        crossing.path.points.windows(2).all(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let strip = Footprint::Rectangle {
                length: dx.hypot(dy) + 2.0 * NetworkPedestrian::RADIUS,
                width: 2.0 * (NetworkPedestrian::RADIUS + crossing.offset),
            };
            let pose = Pose3 {
                position: blend_point(a, b, 0.5),
                yaw: dy.atan2(dx),
                ..Pose3::default()
            };
            !self.road_users().any(|vehicle| {
                let (length, width, height) = vehicle.dimensions(self.config);
                !are_vertically_separated(
                    a.z.min(b.z),
                    NetworkPedestrian::HEIGHT + (a.z - b.z).abs(),
                    vehicle.pose.position.z,
                    height,
                ) && footprints_overlap(
                    strip,
                    pose,
                    Footprint::Rectangle { length, width },
                    vehicle.pose,
                )
            })
        })
    }

    pub(super) fn pedestrian_yield_distance_within(
        &self,
        vehicle: &NetworkVehicle,
        pedestrians: &[NetworkPedestrian],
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
            let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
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
            let end = crossing.path.length();
            for (index, pair) in crossing.path.points.windows(2).enumerate() {
                let (a, b, start, finish) = if from_start {
                    (
                        pair[0],
                        pair[1],
                        crossing.path.stations[index],
                        crossing.path.stations[index + 1],
                    )
                } else {
                    (
                        pair[1],
                        pair[0],
                        end - crossing.path.stations[index + 1],
                        end - crossing.path.stations[index],
                    )
                };
                if finish <= progress {
                    continue;
                }
                let a = if start <= progress {
                    pedestrian.pose.position
                } else {
                    crossing.shifted(a, from_start)
                };
                let b = crossing.shifted(b, from_start);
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
            candidates.push((entrance.is_none(), rng.next_u64(), index, entrance));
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
    let mut people = Vec::<NetworkPedestrian>::new();
    let mut round = 0usize;
    while people.len() < target {
        let mut has_room = false;
        for &(_, _, index, entrance) in &candidates {
            if people.len() >= target {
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
            person.speed = person.walk.pace;
            people.push(person);
            *next_id += 1;
        }
        if !has_room {
            break;
        }
        round += 1;
    }
    if requested.is_some() && people.len() < target {
        return Err(map_error(format!(
            "only {} safe pedestrian slots for {target} requested walkers",
            people.len()
        )));
    }
    Ok(people)
}
