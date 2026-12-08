//! Sidewalk and crosswalk topology, pedestrian navigation, and crossing clearance.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use crate::contact::footprints_overlap;
use crate::entity::{Footprint, PedestrianBehaviorState};
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, Vec3, normalize_angle};
use crate::opendrive::map_error;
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
    pub const RADIUS: f64 = 0.35;
    pub const HEIGHT: f64 = 1.7;
    const WALK_SPEED: f64 = 1.45;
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
        Ok(Self { points, stations })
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
    sidewalks: [(usize, f64); 2],
    path: WalkingPath,
    group: SignalGroup,
    junction_id: Option<u64>,
}

impl PedestrianCrossing {
    fn color(&self, signals: &JunctionSignalController) -> SignalColor {
        self.junction_id.map_or_else(
            || {
                signals
                    .legacy_override(self.group)
                    .unwrap_or(SignalColor::Green)
            },
            |id| signals.color(id, self.group),
        )
    }

    fn green_expiring(&self, signals: &JunctionSignalController) -> bool {
        signals.legacy_override(self.group).is_none()
            && self
                .junction_id
                .and_then(|id| signals.remaining_s(id))
                .is_some_and(|remaining| remaining < 3.0)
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
    Ok(Some(PedestrianCrossing {
        sidewalks: [(a, s_a), (b, s_b)],
        path: WalkingPath::new(&[point_a, edge(-1.0), edge(1.0), point_b])?,
        group: signal_group_for_direction(cos, sin),
        junction_id: junctions
            .iter()
            .filter_map(|junction| {
                let distance = (junction.center.x - crosswalk.center.x)
                    .hypot(junction.center.y - crosswalk.center.y);
                (distance <= 35.0 && (junction.center.z - crosswalk.center.z).abs() <= 2.0)
                    .then_some((junction.junction_id, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id),
    }))
}

impl OpenWorldTraffic {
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

    pub(super) fn advance_pedestrians(
        &self,
        signals: &JunctionSignalController,
        dt: f64,
    ) -> Result<Vec<NetworkPedestrian>, CoreError> {
        let mut pedestrians = self.pedestrians.clone();
        let mut occupied_crosswalks: BTreeSet<_> = pedestrians
            .iter()
            .filter_map(|pedestrian| {
                if let PedestrianBehaviorState::Crossing { crosswalk_id, .. } = pedestrian.behavior
                {
                    Some(crosswalk_id)
                } else {
                    None
                }
            })
            .collect();
        for pedestrian in &mut pedestrians {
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
                    let pace = (pedestrian.speed - NetworkPedestrian::GAIT_ACCEL * dt)
                        .max(NetworkPedestrian::WALK_SPEED);
                    let travel = pace * dt;
                    let s = pedestrian.s_along_path;
                    let direction = pedestrian.direction;
                    let next = self
                        .pedestrian_crossings
                        .iter()
                        .enumerate()
                        .filter_map(|(id, crossing)| {
                            let station = crossing
                                .as_ref()?
                                .sidewalks
                                .iter()
                                .find(|&&(index, _)| index == pedestrian.sidewalk_index)?
                                .1;
                            let distance = (station - s) * direction;
                            (distance > 1e-8 && distance <= travel)
                                .then_some((id, station, distance))
                        })
                        .min_by(|a, b| a.2.total_cmp(&b.2));
                    if let Some((id, station, _)) = next {
                        pedestrian.s_along_path = station;
                        pedestrian.pose = sidewalk.pose(station, direction)?;
                        pedestrian.speed = 0.0;
                        pedestrian.behavior = PedestrianBehaviorState::WaitingAtCrosswalk {
                            crosswalk_id: id as u32,
                        };
                    } else {
                        let next = (s + direction * travel).clamp(0.0, sidewalk.length());
                        if next == 0.0 || next == sidewalk.length() {
                            pedestrian.direction = -direction;
                        }
                        pedestrian.s_along_path = next;
                        pedestrian.pose = sidewalk.pose(next, pedestrian.direction)?;
                        pedestrian.speed = ((next - s).abs() / dt).min(pace);
                    }
                }
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                    let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    if crossing.color(signals) != SignalColor::Green
                        || occupied_crosswalks.contains(&crosswalk_id)
                        || !self.crosswalk_clear(crosswalk_id)
                    {
                        continue;
                    }
                    occupied_crosswalks.insert(crosswalk_id);
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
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
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => {
                    let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    let end = crossing.path.length();
                    let start = pedestrian.s_along_path;
                    let direction = if from_start { 1.0 } else { -1.0 };
                    let pose_at = |progress| {
                        crossing.path.pose(
                            if from_start { progress } else { end - progress },
                            direction,
                        )
                    };
                    pedestrian.running |= crossing.color(signals) != SignalColor::Green
                        || crossing.green_expiring(signals)
                        || self.crossing_threat(pedestrian);
                    let pace = if pedestrian.running {
                        (pedestrian.speed.max(NetworkPedestrian::WALK_SPEED)
                            + NetworkPedestrian::GAIT_ACCEL * dt)
                            .min(NetworkPedestrian::RUN_SPEED)
                    } else {
                        NetworkPedestrian::WALK_SPEED
                    };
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
                        pedestrian.sidewalk_index = index;
                        pedestrian.s_along_path = station;
                        pedestrian.direction = if station <= 0.5 * sidewalk.length() {
                            1.0
                        } else {
                            -1.0
                        };
                        pedestrian.pose = sidewalk.pose(station, pedestrian.direction)?;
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
            if self
                .sidewalk_cyclists
                .iter()
                .any(|bike| pedestrian.overlaps_user(pedestrian.pose, bike))
            {
                *pedestrian = previous;
                pedestrian.speed = 0.0;
            }
        }
        Ok(pedestrians)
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
                width: 2.0 * NetworkPedestrian::RADIUS,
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

    pub(super) fn pedestrian_yield_distance(
        &self,
        vehicle: &NetworkVehicle,
        pedestrians: &[NetworkPedestrian],
    ) -> f64 {
        self.pedestrian_yield_distance_within(vehicle, pedestrians, CROSS_LANE_RANGE_M)
    }

    pub(super) fn pedestrian_yield_distance_within(
        &self,
        vehicle: &NetworkVehicle,
        pedestrians: &[NetworkPedestrian],
        range_m: f64,
    ) -> f64 {
        let position = vehicle.pose.position;
        let (sin, cos) = vehicle.pose.yaw.sin_cos();
        let (length, width, height) = vehicle.dimensions(self.config);
        let half_length = length * 0.5;
        let half_width = width * 0.5;
        let mut distance = f64::INFINITY;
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
                distance = distance.min((forward - buffer).max(0.0));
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
                    if (0.0..=1.0 - route.progress / route.length).contains(&fraction)
                        && (0.0..lookahead).contains(&station)
                    {
                        distance = distance.min((station - buffer - 0.6).max(0.0));
                    }
                }
                continue;
            }
            let PedestrianBehaviorState::Crossing { crosswalk_id, .. } = pedestrian.behavior else {
                continue;
            };
            let crossing = self.pedestrian_crossings[crosswalk_id as usize]
                .as_ref()
                .expect("pedestrian crosses only connected routes");
            let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
            let progress = pedestrian.s_along_path;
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
                    a
                };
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
                    distance = distance.min((station - buffer).max(0.0));
                }
            }
        }
        distance
    }
}

pub(super) fn spawn_pedestrians(
    sidewalks: &[WalkingPath],
    crossings: &[Option<PedestrianCrossing>],
    seed: u64,
    next_id: &mut u64,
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
    candidates
        .into_iter()
        .take(10)
        .map(|(_, _, index, entrance)| {
            let sidewalk = &sidewalks[index];
            let length = sidewalk.length();
            let prefer_forward = rng.next_f64() < 0.5;
            let (s, direction) = if let Some(entrance) = entrance {
                let direction = if length - entrance < 1.0 || (entrance >= 1.0 && prefer_forward) {
                    1.0
                } else {
                    -1.0
                };
                let space = if direction > 0.0 {
                    entrance
                } else {
                    length - entrance
                };
                let distance = rng.next_range_f64(1.0, 4.0).min(space);
                (entrance - direction * distance, direction)
            } else {
                (
                    rng.next_range_f64(0.0, length),
                    if prefer_forward { 1.0 } else { -1.0 },
                )
            };
            let pose = sidewalk.pose(s, direction)?;
            let id = *next_id;
            *next_id += 1;
            Ok(NetworkPedestrian {
                id,
                pose,
                speed: NetworkPedestrian::WALK_SPEED,
                running: false,
                behavior: PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: index,
                },
                sidewalk_index: index,
                s_along_path: s,
                direction,
                sudden_cross: None,
                cyclist: false,
            })
        })
        .collect()
}
