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

const COMFORT_DECEL: f64 = 1.6;

fn pivot_inset(length: f64, landing: f64) -> f64 {
    // A walker approaching from an adjoining path can reach the seam
    // before joining this strip. Leave the walker a radius beyond the
    // swept handlebars, even where there is no raised landing.
    (landing + LENGTH.hypot(WIDTH) * 0.5 + Pedestrian::RADIUS + 0.06).min(length * 0.35)
}

impl Vehicle {
    pub(super) fn on_path(&self) -> bool {
        self.rider.is_some_and(|r| r.path.is_some())
    }

    pub(super) fn path_user(&self) -> Option<Pedestrian> {
        let path = self.rider?.path?;
        Some(Pedestrian {
            id: self.id,
            pose: self.pose,
            speed: self.speed,
            accident: self.accident.map(|a| a.0),
            planned: None,
            behavior: path.behavior,
            running: false,
            sidewalk_index: path.index,
            s_along_path: self.s_along_lane,
            direction: path.direction,
            cyclist: true,
            sudden_cross: path.crossing,
            walk: Default::default(),
        })
    }

    pub(super) fn ride_sidewalk(&mut self, index: usize, s: f64, center: Pose3) {
        self.s_along_lane = s;
        let rider = self.rider.as_mut().expect("bicycle");
        rider.path = Some(super::riding::PathRide {
            index,
            direction: (self.pose.yaw - center.yaw).cos().signum(),
            crossing: None,
            behavior: PedestrianBehaviorState::SidewalkRide {
                waypoint_index: index,
            },
        });
        let mut oriented = center;
        if (self.pose.yaw - center.yaw).cos() < 0. {
            oriented.yaw += std::f64::consts::PI;
        }
        rider.align(oriented, self.pose);
    }

    pub(super) fn follow_path(&mut self, p: &Pedestrian) {
        let rider = self.rider.as_mut().expect("bicycle");
        if rider.path.is_some_and(|r| {
            r.index == p.sidewalk_index && r.direction == p.direction && r.crossing.is_none()
        }) && p.sudden_cross.is_none()
        {
            rider.advance_offset((p.s_along_path - self.s_along_lane).abs());
        } else {
            rider.align(p.pose, p.pose);
        }
        self.pose = p.pose;
        self.speed = p.speed;
        self.s_along_lane = p.s_along_path;
        rider.path = Some(super::riding::PathRide {
            index: p.sidewalk_index,
            direction: p.direction,
            behavior: p.behavior,
            crossing: p.sudden_cross,
        });
        rider.snapshot.companion_id = None;
        rider.snapshot.borrowing = false;
        rider.snapshot.action = if p.speed > 0. {
            super::riding::RidingAction::Riding
        } else {
            super::riding::RidingAction::Waiting
        };
    }

    pub(super) fn is_cyclist(&self) -> bool {
        self.kind == EntityKind::Cyclist
    }

    pub(super) fn dimensions(&self, config: super::WorldConfig) -> (f64, f64, f64) {
        if self.is_cyclist() {
            (LENGTH, WIDTH, HEIGHT)
        } else if let Some(model) = self.vehicle_model {
            let (l, w, h, _) = model.dimensions();
            (l, w, h)
        } else if let Some(body) = self.vehicle_body {
            body.dimensions()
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
        if let Some(r) = self.rider {
            r.apply(&mut pose);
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
    let side = |i: usize| {
        let l = &network.driving_lanes[i];
        (
            &l.key.road_id,
            l.key.section_index,
            l.road_s_direction.is_sign_positive(),
        )
    };
    let dedicated: BTreeSet<_> = network
        .driving_lanes
        .iter()
        .filter(|l| l.bicycle_only)
        .map(|l| side(l.index))
        .collect();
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
                && !dedicated.contains(&side(lane.index))
                && lane.widths.iter().all(|&width| width >= 2.9)
        };
        if fits {
            eligible.push((!lane.bicycle_only, rng.next_u64(), lane.index));
        }
    }
    eligible.sort_unstable();
    let mut slots = Vec::new();
    for shared in [false, true] {
        let start = slots.len();
        let max = eligible
            .iter()
            .filter(|x| x.0 == shared)
            .map(|x| network.driving_lanes[x.2].length)
            .fold(0., f64::max);
        for k in 0..(max / 7.).ceil().min(300.) as usize {
            for &(_, _, index) in eligible.iter().filter(|item| item.0 == shared) {
                let lane = &network.driving_lanes[index];
                let n = (lane.length / 7.).floor().max(1.) as usize;
                if k >= n {
                    continue;
                }
                let jitter = rng.next_range_f64(0.36, 0.64);
                let s = ((k as f64 + jitter) * lane.length / n as f64).clamp(3., lane.length - 3.);
                if lane.speed_limit_at(s) >= 4.2 && lane.can_traverse_as(s, true) {
                    slots.push((index, s));
                }
            }
        }
        // Shuffle within each class, retaining priority for dedicated paths.
        for i in (start + 1..slots.len()).rev() {
            slots.swap(
                i,
                start + (rng.next_u64() % (i - start + 1) as u64) as usize,
            );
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
        let available = slots
            .iter()
            .filter(|(i, _)| network.driving_lanes[*i].bicycle_only == dedicated)
            .count();
        if dedicated {
            (available / 4).clamp(6, 60)
        } else {
            (available / 14).clamp(4, 24)
        }
    } else {
        0
    }
}

pub(super) fn desired_speed(vehicle: &Vehicle) -> f64 {
    if let Some(r) = vehicle.rider {
        return r.pace();
    }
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
    pub(super) fn path_bike(&self, p: &Pedestrian) -> Vehicle {
        let mut b = Vehicle::at(
            p.id,
            p.pose,
            p.speed,
            0,
            p.s_along_path,
            DriverProfile::default(),
        );
        b.kind = EntityKind::Cyclist;
        b.rider = Some(super::riding::Rider::new(
            self.traffic.dawdle_seed,
            p.id,
            self.config.cycling_policy,
            None,
            p.s_along_path,
        ));
        b.follow_path(p);
        b
    }

    // Project onto the walking solver only for interaction on a shared path.
    pub(super) fn path_riders(&self) -> impl Iterator<Item = Pedestrian> {
        self.traffic.cyclists.iter().filter_map(Vehicle::path_user)
    }

    pub(super) fn spawn_sidewalk_cyclists(
        &self,
        next_id: &mut u64,
    ) -> Result<Vec<Vehicle>, CoreError> {
        let policy = self.config.cycling_policy;
        let count = (self.traffic.cyclist_target as f64 * policy.sidewalk).round() as usize;
        let mut rng = DeterministicRng::from_seed_and_entity(self.traffic.dawdle_seed, u64::MAX);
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
            for _ in 0..3 {
                let station = path.length() * rng.next_range_f64(0.1, 0.9);
                let direction = if rng.next_range_f64(0., 1.) < policy.sidewalk_reverse {
                    -1.
                } else {
                    1.
                };
                let pose = path.pose(station, direction)?;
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
                    direction,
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
        Ok(bikes.iter().map(|p| self.path_bike(p)).collect())
    }

    pub(super) fn advance_sidewalk_cyclists(
        &self,
        pedestrians: &[Pedestrian],
        dt: f64,
    ) -> Result<Vec<Pedestrian>, CoreError> {
        let mut bikes: Vec<_> = self.path_riders().collect();
        for index in 0..bikes.len() {
            let (earlier, rest) = bikes.split_at_mut(index);
            let (bike, later) = rest.split_first_mut().expect("valid bike index");
            if self.ego.drives(bike.id) || bike.accident.is_some() {
                continue;
            }
            if bike.sudden_cross.is_some() {
                let others: Vec<_> = pedestrians
                    .iter()
                    .chain(earlier.iter())
                    .chain(later.iter())
                    .cloned()
                    .collect();
                self.advance_sudden_cross(bike, &others, dt)?;
                continue;
            }
            let others = || pedestrians.iter().chain(earlier.iter()).chain(later.iter());
            let path = &self.map.sidewalks[bike.sidewalk_index];
            let station = bike.s_along_path;
            let direction = bike.direction;
            let rider = self
                .vehicle_by_id(bike.id)
                .and_then(|b| b.rider)
                .expect("path rider");
            let target = rider.snapshot.desired_speed_mps.min(4.2);
            let pace = bike.speed
                + (target - bike.speed)
                    .clamp(-COMFORT_DECEL * dt, rider.parameters().max_accel * dt);
            let nearby = |other: &&Pedestrian| {
                other.sidewalk_index == bike.sidewalk_index
                    && matches!(
                        other.behavior,
                        PedestrianBehaviorState::SidewalkWalk { .. }
                            | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                            | PedestrianBehaviorState::SidewalkRide { .. }
                    )
            };
            let remaining = if direction > 0. {
                path.length() - station
            } else {
                station
            };
            // Two consecutive strips can share the same endpoint. Stop
            // the front wheel short of that seam so two turning bicycles
            // cannot occupy each other's pivot, even on different strips.
            let landings = self.map.landing_insets[bike.sidewalk_index];
            let inset = pivot_inset(path.length(), landings[usize::from(direction > 0.)]);
            let departure = pivot_inset(path.length(), landings[usize::from(direction < 0.)]);
            let end = (remaining - inset).max(0.);
            // A narrow post beside the path can clear both handlebars
            // going straight and still be inside the front wheel's sweep
            // during a U-turn. Choose a reachable earlier pivot before
            // braking. Probe from the original landing so it stays put.
            let pivot_room = |room: f64| -> Result<f64, CoreError> {
                if room >= 12. {
                    return Ok(room);
                }
                let sweep = Footprint::Circle {
                    radius: LENGTH.hypot(WIDTH) * 0.5 + 0.055,
                };
                for i in 0..=16 {
                    let gap = (room - i as f64 * 0.25).max(0.);
                    let mut pose = path.pose(station + gap * direction, direction)?;
                    let mut predicted = rider;
                    predicted.advance_offset(gap);
                    predicted.apply(&mut pose);
                    if self.map.static_overlap(pose, sweep, HEIGHT).is_none() {
                        return Ok(gap);
                    }
                    if gap <= 0. {
                        break;
                    }
                }
                Ok(room)
            };
            let mut end = pivot_room(end)?;
            // For oncoming users reserve their travel during braking,
            // the half turn at 2 rad/s, and the first second of restart.
            let safe_speed = |room: f64, closing: f64| {
                let bias = COMFORT_DECEL * dt + closing;
                ((bias * bias + 2. * COMFORT_DECEL * room.max(0.)).sqrt() - bias).max(0.)
            };
            let mut safe = safe_speed(end, 0.);
            let mut oncoming = false;
            for other in others().filter(nearby) {
                let gap = (other.s_along_path - station) * direction;
                if gap < 0. {
                    continue;
                }
                // A walker may have already stepped out of the riding line
                // to pass a bicycle waiting at the end of the shared path.
                if !other.cyclist && gap < 5. {
                    let mut line = path.pose(other.s_along_path, direction)?;
                    rider.apply(&mut line);
                    let (sin, cos) = line.yaw.sin_cos();
                    let cross = (other.pose.position.y - line.position.y) * cos
                        - (other.pose.position.x - line.position.x) * sin;
                    if cross.abs() > WIDTH / 2. + Pedestrian::RADIUS + 0.095 {
                        continue;
                    }
                }
                let opposing = other.direction != direction;
                let closing = if opposing { other.speed } else { 0. };
                let room = gap - 2. - closing * (std::f64::consts::FRAC_PI_2 + 1.);
                // Don't turn back into the same dead end on every encounter.
                let speed = safe_speed(room, closing);
                if opposing && path.length() - remaining > departure + LENGTH {
                    oncoming |= room < 0.25;
                    // While we brake the oncoming user also advances. Check
                    // the point where we'd stop, not their current position.
                    let stop = (room - closing * speed / COMFORT_DECEL).max(0.);
                    if stop < end {
                        let clear = pivot_room(stop)?;
                        if clear < stop {
                            end = clear;
                            safe = safe.min(safe_speed(end, 0.));
                        }
                    }
                }
                safe = safe.min(speed);
            }
            // Brake before the end of a path. If two users cannot pass,
            // the rider can put a foot down and turn the bicycle around.
            // Keep the new direction while turning, checking the entire
            // swept rectangle before resuming forward motion.
            let mut aligned = path.pose(station, direction)?;
            rider.apply(&mut aligned);
            let turning =
                bike.speed < 0.2 && normalize_angle(aligned.yaw - bike.pose.yaw).abs() > 1e-6;
            if turning || (bike.speed < 0.2 && (end < 0.05 || oncoming)) {
                if !turning {
                    bike.direction = -direction;
                }
                let target = path.pose(station, bike.direction)?.yaw;
                self.turn_path_user(bike, target, dt, others());
                continue;
            }
            let travel = (pace.min(safe) * dt).min(end);
            let samples = (travel / 0.15).ceil().max(1.0) as usize;
            for step in 1..=samples {
                let next = (station + direction * travel * (step as f64 / samples as f64))
                    .clamp(0.0, path.length());
                let mut pose = path.pose(next, direction)?;
                let mut lateral = rider;
                lateral.advance_offset((next - station).abs());
                lateral.apply(&mut pose);
                if self.crossing_body_blocked(bike, pose)
                    || others().any(|other| bike.overlaps_user(pose, other))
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
        let slots = &self.traffic.cyclist_spawn_slots;
        // Rotate entries within the same class. Dedicated lanes fill before mixed ones.
        let split = slots.partition_point(|&(i, _)| network.driving_lanes[i].bicycle_only);
        let rotate = |a: usize, b: usize| {
            let pivot = a + (*next_id as usize) % (b - a).max(1);
            (pivot..b).chain(a..pivot)
        };
        for slot in rotate(0, split).chain(rotate(split, slots.len())) {
            let (index, station) = slots[slot];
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
            candidate.rider = Some(super::riding::Rider::new(
                self.traffic.dawdle_seed,
                *next_id,
                self.config.cycling_policy,
                Some(&network.driving_lanes[index]),
                station,
            ));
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
            if unsafe_gap {
                continue;
            }
            let blocked = |candidate: &Vehicle| {
                !spawn_is_clear(self.config, candidate, vehicles.iter().chain(&cyclists))
                    || self.map.blocked_spawn(candidate, self.config)
                    || self.map.blocks_crosswalk(candidate, self.config)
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
            };
            if cyclists.len() + 2 <= self.traffic.cyclist_target
                && let Some([a, b]) =
                    self.departing_pair(&candidate, &network.driving_lanes[index])?
                && !blocked(&a)
                && !blocked(&b)
                && spawn_is_clear(self.config, &a, std::iter::once(&b))
            {
                cyclists.extend([a, b]);
                *next_id += 2;
            } else if !blocked(&candidate) {
                cyclists.push(candidate);
                *next_id += 1;
            }
        }
        Ok(cyclists)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WorldConfig, parse_xodr};

    fn path_with_pole(pole: f64) -> World {
        let doc = parse_xodr(
            r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
            <road id="a" length="60" junction="-1">
            <planView><geometry s="0" x="0" y="0" hdg="0" length="60"><line/></geometry></planView>
            <lanes><laneSection s="0"><right>
              <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
              <lane id="-2" type="sidewalk"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane>
            </right></laneSection></lanes></road></OpenDRIVE>"#,
        )
        .unwrap();
        let mut net = RoadNetwork::from_xodr(&doc, 1.).unwrap();
        net.static_objects.push(crate::StaticObject {
            kind: crate::StaticKind::Pole,
            start: [pole, -4.18, 0.],
            end: None,
            width: 0.16,
            height: 3.2,
        });
        let mut config = WorldConfig {
            target_vehicle_count: 0,
            target_pedestrian_count: Some(0),
            target_cyclist_count: Some(1),
            ..Default::default()
        };
        config.cycling_policy.sidewalk = 1.;
        let mut w = World::new(net, config, 124).unwrap();
        let pose = w.map.sidewalks[0].pose(48., 1.).unwrap();
        let v = &mut w.traffic.cyclists[0];
        v.pose = pose;
        v.ride_sidewalk(0, 48., pose);
        v.speed = 3.5;
        w
    }

    #[test]
    fn a_rider_avoiding_an_oncoming_walker_can_finish_turning_by_a_post() {
        let mut w = path_with_pole(54.);
        let mut walker = w.path_riders().next().unwrap();
        walker.cyclist = false;
        walker.id = 9999;
        walker.speed = 0.;
        walker.s_along_path = 56.;
        walker.direction = -1.;
        walker.pose = w.map.sidewalks[0].pose(56., -1.).unwrap();
        walker.behavior = PedestrianBehaviorState::SidewalkWalk { waypoint_index: 0 };
        let mut furthest = 0_f64;
        for _ in 0..180 {
            let p = &w
                .advance_sidewalk_cyclists(std::slice::from_ref(&walker), 0.05)
                .unwrap()[0];
            w.traffic.cyclists[0].follow_path(p);
            furthest = furthest.max(p.s_along_path);
        }
        assert!((51.0..53.6).contains(&furthest), "{furthest}");
        assert!(w.cyclists()[0].s_along_lane < 48.);
    }

    #[test]
    fn sidewalk_rider_turns_short_of_a_pole_beside_the_landing() {
        let landing = 60. - pivot_inset(60., 0.);
        let mut w = path_with_pole(landing);
        let mut furthest = 0_f64;
        for _ in 0..240 {
            w.step(0.05).unwrap();
            let b = &w.cyclists()[0];
            assert!(w.static_stops().is_empty());
            furthest = furthest.max(b.s_along_lane);
        }
        assert!((54.0..landing - 0.4).contains(&furthest), "{furthest}");
        assert!(w.cyclists()[0].s_along_lane < 53.);
    }

    #[test]
    fn a_replacement_bike_does_not_appear_on_the_walkers_path() {
        let xml = include_str!("../../tests/data/turn_crossing.xodr");
        let net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 0.5).unwrap();
        let mut w = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            32,
        )
        .unwrap();
        let lane = w
            .network()
            .driving_lanes
            .iter()
            .find(|l| l.key.lane_id == -1)
            .unwrap()
            .index;
        // The curved inside lane has shorter stationing than the road.
        // The selected slot lies under the zebra at road station 25.
        w.traffic.cyclist_target = 1;
        w.traffic.cyclist_spawn_slots = vec![(lane, 22.25)];
        let mut id = 1;
        assert!(
            w.replenish_cyclists(&mut id, &[], vec![], &[])
                .unwrap()
                .is_empty()
        );
        assert_eq!(id, 1);
        w.traffic.cyclist_spawn_slots.push((lane, 32.));
        let bikes = w.replenish_cyclists(&mut id, &[], vec![], &[]).unwrap();
        assert_eq!(bikes.len(), 1);
        assert_eq!(bikes[0].s_along_lane, 32.);
        assert_eq!(id, 2);
    }
}
