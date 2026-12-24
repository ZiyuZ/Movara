use std::collections::BTreeSet;

use crate::contact::footprints_overlap;
use crate::entity::{
    CYCLIST_HEIGHT as HEIGHT, CYCLIST_LENGTH as LENGTH, CYCLIST_MAX_SPEED as MAX_SPEED,
    CYCLIST_WIDTH as WIDTH, EntityKind, Footprint, PedestrianBehaviorState,
};
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, normalize_angle};
use crate::simulation::models::{DriverProfile, TrafficModelParams};

use super::geometry::curve_approach_speed_with_decel;
use super::traffic::{spawn_is_clear, spawn_vehicle};
use super::{Pedestrian, RoadNetwork, Vehicle, World, are_vertically_separated};

const MIN_SPEED: f64 = 4.2;
const EDGE_OFFSET: f64 = 0.75;
const OFFSET_RAMP: f64 = 7.0;
const COMFORT_DECEL: f64 = 1.6;

impl Vehicle {
    pub(super) fn is_cyclist(&self) -> bool {
        self.kind == EntityKind::Cyclist
    }

    pub(super) fn dimensions(&self, config: super::WorldConfig) -> (f64, f64, f64) {
        if self.is_cyclist() {
            (LENGTH, WIDTH, HEIGHT)
        } else {
            (
                config.vehicle_length,
                config.vehicle_width,
                config.vehicle_height,
            )
        }
    }

    pub(super) fn lane_pose(
        &self,
        network: &RoadNetwork,
        index: usize,
        s: f64,
    ) -> Result<Pose3, CoreError> {
        let mut pose = network.sample_lane_pose(index, s)?;
        let lane = &network.driving_lanes[index];
        if self.is_cyclist() && !lane.bicycle_only && !lane.is_junction_lane {
            let ramp = OFFSET_RAMP.min(0.5 * lane.length);
            if ramp > 0.0 {
                let distance = s.min(lane.length - s).max(0.0);
                let t = (distance / ramp).clamp(0.0, 1.0);
                let half_width = lane.widths.iter().copied().reduce(f64::min).unwrap_or(0.0) * 0.5;
                let offset = EDGE_OFFSET.min((half_width - WIDTH / 2.0 - 0.1).max(0.0));
                let shift = offset * t * t * (3.0 - 2.0 * t);
                let (sin, cos) = pose.yaw.sin_cos();
                pose.position.x += shift * sin;
                pose.position.y -= shift * cos;
                let derivative = offset * 6.0 * t * (1.0 - t) / ramp;
                let direction = if s <= lane.length / 2.0 { -1.0 } else { 1.0 };
                pose.yaw = normalize_angle(pose.yaw + direction * derivative.atan());
            }
        }
        Ok(pose)
    }
}

pub(super) fn spawn_slots(
    network: &RoadNetwork,
    seed: u64,
    explicit_count: bool,
) -> Vec<(usize, f64)> {
    let mut rng = DeterministicRng::from_seed_and_entity(seed, u64::MAX - 1);
    let mut eligible = Vec::new();
    for lane in &network.driving_lanes {
        if lane.is_junction_lane || lane.merge_into.is_some() || lane.taper_lane.is_some() {
            continue;
        }
        let fits = if lane.bicycle_only {
            lane.length >= 12.0 && lane.widths.iter().all(|&width| width >= 1.0)
        } else {
            lane.length >= if explicit_count { 26.0 } else { 50.0 }
                && (explicit_count || !lane.predecessors.is_empty() || !lane.successors.is_empty())
                && lane.right_adjacent_lane.is_none()
                && lane.widths.iter().all(|&width| width >= 2.9)
        };
        if fits {
            eligible.push((!lane.bicycle_only, rng.next_u64(), lane.index));
        }
    }
    eligible.sort_unstable();
    let mut slots = Vec::new();
    for shared in [false, true] {
        for fraction in [0.15, 0.4, 0.65] {
            for &(_, _, index) in eligible.iter().filter(|item| item.0 == shared) {
                let lane = &network.driving_lanes[index];
                let s = (lane.length * fraction).clamp(3.0, lane.length - 3.0);
                if lane.speed_limit_at(s) >= 4.2 && lane.can_traverse_as(s, true) {
                    slots.push((index, s));
                }
            }
        }
    }
    slots
}

pub(super) fn automatic_count(network: &RoadNetwork, slots: &[(usize, f64)]) -> usize {
    let roads: BTreeSet<_> = slots
        .iter()
        .map(|&(index, _)| network.driving_lanes[index].key.road_id.as_str())
        .collect();
    let dedicated = slots
        .iter()
        .any(|&(index, _)| network.driving_lanes[index].bicycle_only);
    if dedicated || roads.len() >= 4 {
        (3 + roads.len() / 12).min(6)
    } else {
        0
    }
}

pub(super) fn desired_speed(vehicle: &Vehicle) -> f64 {
    DeterministicRng::from_seed_and_entity(u64::MAX - 1, vehicle.id)
        .next_range_f64(MIN_SPEED, MAX_SPEED)
}

pub(super) fn parameters() -> TrafficModelParams {
    TrafficModelParams {
        time_headway_s: 0.9,
        min_gap_m: 1.2,
        max_accel: 1.35,
        comfort_decel: COMFORT_DECEL,
        keep_clear: true,
        ..TrafficModelParams::default()
    }
}

impl World {
    pub(super) fn spawn_sidewalk_cyclists(
        &self,
        next_id: &mut u64,
    ) -> Result<Vec<Pedestrian>, CoreError> {
        let count = if self.config.target_cyclist_count.is_some() {
            (self.traffic.cyclist_target / 2).min(2)
        } else {
            usize::from(self.traffic.cyclist_target > 0)
        };
        let mut bikes = Vec::new();
        for (index, path) in self
            .map
            .sidewalks
            .iter()
            .take(self.map.network.view.sidewalks.len())
            .enumerate()
            .filter(|(_, path)| path.length() >= 24.0)
        {
            if bikes.len() == count {
                break;
            }
            for fraction in [0.2, 0.5, 0.8] {
                let station = path.length() * fraction;
                let pose = path.pose(station, 1.0)?;
                let bike = Pedestrian {
                    planned: None,
                    accident: None,
                    id: *next_id,
                    pose,
                    speed: 2.8,
                    behavior: PedestrianBehaviorState::SidewalkRide {
                        waypoint_index: index,
                    },
                    running: false,
                    sidewalk_index: index,
                    s_along_path: station,
                    direction: 1.0,
                    cyclist: true,
                    sudden_cross: None,
                    walk: Default::default(),
                };
                if self.crossing_body_blocked(&bike, pose)
                    || self.pedestrians.walkers.iter().chain(&bikes).any(|other| {
                        bike.overlaps_user(pose, other)
                            || (other.sidewalk_index == index
                                && (other.s_along_path - station).abs() < 3.0)
                    })
                {
                    continue;
                }
                bikes.push(bike);
                *next_id += 1;
                break;
            }
        }
        Ok(bikes)
    }

    pub(super) fn advance_sidewalk_cyclists(
        &self,
        pedestrians: &[Pedestrian],
        dt: f64,
    ) -> Result<Vec<Pedestrian>, CoreError> {
        let mut bikes = self.pedestrians.sidewalk_cyclists.clone();
        for index in 0..bikes.len() {
            let (earlier, rest) = bikes.split_at_mut(index);
            let (bike, later) = rest.split_first_mut().expect("valid bike index");
            if bike.accident.is_some() {
                continue;
            }
            let others: Vec<_> = pedestrians
                .iter()
                .chain(earlier.iter())
                .chain(later.iter())
                .cloned()
                .collect();
            if bike.sudden_cross.is_some() {
                self.advance_sudden_cross(bike, &others, dt)?;
                continue;
            }
            let path = &self.map.sidewalks[bike.sidewalk_index];
            let station = bike.s_along_path;
            let mut direction = bike.direction;
            let pace =
                DeterministicRng::from_seed_and_entity(0xb1ce, bike.id).next_range_f64(2.8, 4.6);
            let nearby = |other: &&Pedestrian| {
                other.sidewalk_index == bike.sidewalk_index
                    && matches!(
                        other.behavior,
                        PedestrianBehaviorState::SidewalkWalk { .. }
                            | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                            | PedestrianBehaviorState::SidewalkRide { .. }
                    )
            };
            let approaching = others.iter().filter(nearby).any(|other| {
                (0.0..4.0).contains(&((other.s_along_path - station) * direction))
                    && other.direction != direction
                    && other.speed > 0.0
            });
            if approaching
                || (direction > 0.0 && station == path.length())
                || (direction < 0.0 && station == 0.0)
            {
                direction = -direction;
            }
            let room = others
                .iter()
                .filter(nearby)
                .filter_map(|other| {
                    let gap = (other.s_along_path - station) * direction;
                    (gap >= 0.0).then(|| (gap - 2.0).max(0.0))
                })
                .fold(f64::INFINITY, f64::min);
            let travel = (pace * dt).min(room).min(if direction > 0.0 {
                path.length() - station
            } else {
                station
            });
            let samples = (travel / 0.15).ceil().max(1.0) as usize;
            for step in 1..=samples {
                let next = (station + direction * travel * (step as f64 / samples as f64))
                    .clamp(0.0, path.length());
                let pose = path.pose(next, direction)?;
                if self.crossing_body_blocked(bike, pose)
                    || others.iter().any(|other| bike.overlaps_user(pose, other))
                {
                    break;
                }
                bike.pose = pose;
                bike.s_along_path = next;
            }
            bike.direction = direction;
            bike.speed = (bike.s_along_path - station).abs() / dt;
        }
        Ok(bikes)
    }

    pub(super) fn cyclist_curve_speed(&self, index: usize, station: f64, offset: f64) -> f64 {
        curve_approach_speed_with_decel(
            &self.map.network.driving_lanes[index],
            &self.map.cyclist_curve_limits[index],
            station,
            offset,
            COMFORT_DECEL,
        )
    }

    pub(super) fn replenish_cyclists(
        &self,
        next_id: &mut u64,
        vehicles: &[Vehicle],
        mut cyclists: Vec<Vehicle>,
        pedestrians: &[Pedestrian],
    ) -> Result<Vec<Vehicle>, CoreError> {
        let footprint = Footprint::Rectangle {
            length: LENGTH,
            width: WIDTH,
        };
        if cyclists.len() >= self.traffic.cyclist_target {
            return Ok(cyclists);
        }
        // A replacement starts at rest. Reserve reaction and braking distance even
        // when a follower is still on an upstream connector or changing lanes.
        let margins: Vec<_> = vehicles
            .iter()
            .chain(&cyclists)
            .map(|other| {
                let driver = if other.is_cyclist() {
                    parameters()
                } else {
                    super::lane_change::driver_parameters(
                        self.traffic_model_params(),
                        other.driver_profile,
                    )
                };
                let speed = other.speed.max(0.);
                let brake = driver.comfort_decel * self.effective_friction_at(other.pose.position);
                let gap = 3. + (LENGTH + other.dimensions(self.config).0) / 2.;
                (
                    gap,
                    gap + speed * driver.time_headway_s
                        + speed * speed / (2. * brake.max(f64::EPSILON)),
                )
            })
            .collect();
        let range = margins.iter().map(|m| m.1).fold(0., f64::max);
        let network = &self.map.network;
        for &(index, station) in &self.traffic.cyclist_spawn_slots {
            if cyclists.len() >= self.traffic.cyclist_target {
                break;
            }
            let mut candidate = spawn_vehicle(
                &self.map.network,
                &self.map.curve_limits,
                self.rules_for(true),
                self.config,
                (*next_id, DriverProfile::default()),
                index,
                station,
            )?;
            candidate.kind = EntityKind::Cyclist;
            candidate.driver_profile = DriverProfile::default();
            candidate.speed = 0.0;
            candidate.perceived_accel_timer = 0.0;
            candidate.pose = candidate.lane_pose(&self.map.network, index, station)?;
            let upstream = if range > station {
                super::lane_change::approaches(
                    network,
                    &network.driving_lanes[index],
                    range - station,
                )
            } else {
                Vec::new()
            };
            let unsafe_gap = vehicles
                .iter()
                .chain(&cyclists)
                .enumerate()
                .any(|(i, other)| {
                    // Cyclists added during this pass are stationary.
                    let (front, rear) = margins
                        .get(i)
                        .copied()
                        .unwrap_or((LENGTH + 3., LENGTH + 3.));
                    other
                        .occupied_station(network, index)
                        .is_some_and(|s| s - station < front && station - s < rear)
                        || (rear > station
                            && upstream.iter().any(|(lane, offset)| {
                                other
                                    .occupied_station(network, lane.index)
                                    .is_some_and(|s| station + offset - s < rear)
                            }))
                });
            if unsafe_gap
                || !spawn_is_clear(self.config, &candidate, vehicles.iter().chain(&cyclists))
                || pedestrians.iter().any(|pedestrian| {
                    !are_vertically_separated(
                        candidate.pose.position.z,
                        HEIGHT,
                        pedestrian.pose.position.z,
                        pedestrian.height(),
                    ) && footprints_overlap(
                        footprint,
                        candidate.pose,
                        pedestrian.footprint(),
                        pedestrian.pose,
                    )
                })
                || self
                    .environment
                    .hazards
                    .iter()
                    .any(|hazard| hazard.overlaps(candidate.pose, footprint, HEIGHT))
            {
                continue;
            }
            cyclists.push(candidate);
            *next_id += 1;
        }
        Ok(cyclists)
    }
}
