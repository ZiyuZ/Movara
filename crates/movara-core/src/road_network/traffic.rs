//! Vehicle spawning, longitudinal traffic stepping, and swept collision filtering.

mod shared;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::conflict_graph::{ConflictKind, ConflictZone};
use crate::contact::{ActiveContact, footprints_overlap};
use crate::entity::{ContactId, EntityId, EntityKind, Footprint, PedestrianBehaviorState};
use crate::environment::RoadHazard;
use crate::error::{CoreError, ensure_finite};
use crate::math::{DeterministicRng, Pose3, Vec3, normalize_angle};
use crate::road_layout::parameter_error;
use crate::signal::SignalColor;
use crate::signal_control::{
    JunctionDemand, JunctionSignalController, PhasingScheme, SignalControllerConfig,
};
use crate::traffic_model::sumo::Leader;
use crate::traffic_model::{DriverProfile, DriverStyle, TrafficModelPreset, sample_driver_profile};

use super::cyclists;
use super::geometry::{CURVE_LOOKAHEAD_M, blend_point, curve_approach_speed};
use super::lane_change::{COOLDOWN_S, Neighbors, driver_parameters};
use super::{
    CROSS_LANE_RANGE_M, DirectedLane, NetworkPedestrian, NetworkVehicle, OpenWorldTraffic,
    RoadNetwork, TrafficFlowConfig, TrafficStepStats, are_vertically_separated,
};
use super::{StopReason, impacts::DrivenPath};

fn shared_exit(lane: &DirectedLane, other: &DirectedLane, zone: &ConflictZone) -> bool {
    zone.kind == ConflictKind::Merging
        && lane.successors.len() == 1
        && lane.successors == other.successors
        && zone.my_s_exit >= lane.length
        && zone.other_s_exit >= other.length
}

// Follow traffic already in a shared merge by distance to its common exit.
// Connector origins may differ, so their local stations are not comparable.
fn merged_headway(
    lane: &DirectedLane,
    station: f64,
    other: &DirectedLane,
    other_station: f64,
    zone: &ConflictZone,
) -> Option<f64> {
    if !shared_exit(lane, other, zone)
        || station < zone.my_s_enter - CROSS_LANE_RANGE_M
        || other_station <= zone.other_s_enter - CONFLICT_STOP_MARGIN
    {
        return None;
    }
    let delta = (lane.length - station) - (other.length - other_station);
    // Until the other vehicle is clearly ahead, keep entry arbitration.
    // Once inside, neither driver should yield to a car following behind.
    let inside = station > zone.my_s_enter - CONFLICT_STOP_MARGIN;
    (delta > CONFLICT_STOP_MARGIN || (inside && delta < -CONFLICT_STOP_MARGIN)).then_some(delta)
}

const SIGNAL_STOP_MARGIN: f64 = 1.5;
pub(super) const FOLLOW_MARGIN_M: f64 = 3.2;
pub(super) const FOLLOW_CLEARANCE_M: f64 = 0.35;
const CONFLICT_STOP_MARGIN: f64 = 0.35;
const SAFETY_MARGIN_M: f64 = 0.15;
const MAX_ACCEL_JERK: f64 = 2.4;
const TURN_SIGNAL_ANGLE: f64 = 0.25;
const YIELD_RECOVERY_DELAY: f64 = 4.0;
const YIELD_RECOVERY_SPEED: f64 = 0.8;

#[derive(Debug, Clone, Copy)]
struct RtorThresholds {
    max_turn_speed_mps: f64,
    max_stop_speed_mps: f64,
    min_ped_gap_m: f64,
    cross_traffic_lookback_m: f64,
}

fn rtor_thresholds(config: SignalControllerConfig, profile: DriverProfile) -> RtorThresholds {
    RtorThresholds {
        max_turn_speed_mps: (config.rtor_speed_mps * profile.speed_scale).clamp(1.2, 10.0),
        max_stop_speed_mps: (config.rtor_stop_speed_mps
            * (profile.speed_scale / profile.headway_scale.sqrt()))
        .clamp(0.25, 5.0),
        min_ped_gap_m: (config.rtor_min_ped_gap_m * profile.headway_scale).clamp(4.0, 35.0),
        cross_traffic_lookback_m: CROSS_LANE_RANGE_M
            + (8.0 * profile.headway_scale).clamp(4.0, 16.0),
    }
}

impl OpenWorldTraffic {
    fn signal_stop(&self, lane: &DirectedLane, length: f64) -> f64 {
        match self.lane_signs[lane.index].stop_edge {
            Some(edge) => edge - length * 0.5 - super::signs::FRONT_CLEARANCE_M,
            None => lane.length - SIGNAL_STOP_MARGIN,
        }
        .max(0.0)
    }
}

pub(super) fn red_or_yellow(lane: &DirectedLane, signals: &JunctionSignalController) -> bool {
    lane.signal_junction_id
        .zip(lane.signal_group)
        .is_some_and(|(id, group)| {
            signals.lane_color(id, group, lane.approach_direction, lane.left_turn_only)
                != SignalColor::Green
        })
}

pub(super) type Occupant = (u64, f64, f64);
pub(super) type LaneOccupants = [Vec<Occupant>];

/// Drivers sample the step-start world before longitudinal motion begins.
struct LanePlan {
    planned: Vec<NetworkVehicle>,
    occupants: Vec<Vec<Occupant>>,
    drivers: BTreeMap<u64, super::native::Driver>,
}

/// Candidate positions and route draws remain private to the step until contacts
/// and open-boundary traffic have been resolved.
struct ProposedMotion {
    vehicles: Vec<NetworkVehicle>,
    cyclists: Vec<NetworkVehicle>,
    occupants: Vec<Vec<Occupant>>,
    drivers: BTreeMap<u64, super::native::Driver>,
    paths: BTreeMap<u64, DrivenPath>,
    leaving: HashSet<u64>,
    despawned_count: usize,
    rng: DeterministicRng,
    cyclist_rng: DeterministicRng,
}

fn occupy(network: &RoadNetwork, occupants: &mut LaneOccupants, vehicle: &NetworkVehicle) {
    let occupant = (vehicle.id, vehicle.s_along_lane, vehicle.speed);
    occupants[vehicle.lane_index].push(occupant);
    if let Some(change) = vehicle.lane_change {
        occupants[change.target_lane].push((
            vehicle.id,
            change.target_station(network, vehicle.s_along_lane),
            vehicle.speed,
        ));
    }
}

fn vacate(occupants: &mut LaneOccupants, vehicle: &NetworkVehicle) {
    for lane in [
        Some(vehicle.lane_index),
        vehicle.lane_change.map(|change| change.target_lane),
    ]
    .into_iter()
    .flatten()
    {
        let current = &mut occupants[lane];
        let index = current
            .iter()
            .position(|&(id, _, _)| id == vehicle.id)
            .expect("vehicle occupies each reserved lane");
        current.swap_remove(index);
    }
}

impl NetworkVehicle {
    pub(super) fn occupied_station(&self, network: &RoadNetwork, index: usize) -> Option<f64> {
        if self.lane_index == index {
            return Some(self.s_along_lane);
        }
        self.lane_change
            .filter(|change| change.target_lane == index)
            .map(|change| change.target_station(network, self.s_along_lane))
    }

    fn queue_departure(
        &mut self,
        red: bool,
        remaining: f64,
        gap: f64,
        leader_speed: f64,
        dt: f64,
        length: f64,
    ) -> bool {
        let reaction = match self.driver_profile.style {
            DriverStyle::Cautious => 0.6,
            DriverStyle::Standard => 0.4,
            DriverStyle::Aggressive => 0.25,
            DriverStyle::SlowReaction => 0.65,
        };
        if red && remaining <= 36.5 && self.speed == 0.0 && gap <= length + 9.0 {
            self.departure_delay_s = Some(reaction);
        }
        let Some(delay) = self.departure_delay_s else {
            return false;
        };
        if red || (gap <= length + 9.0 && leader_speed < 0.15) {
            self.departure_delay_s = Some(reaction);
            return true;
        }
        // A roundoff remainder after four 0.1 s steps must not add a fifth.
        self.departure_delay_s = (delay - dt > 1e-9).then_some(delay - dt);
        true
    }
}

struct SweptObbSafetyFilter<'a> {
    footprint: Footprint,
    clearance: Footprint,
    height: f64,
    vehicles: &'a BTreeMap<u64, (Pose3, Footprint, f64)>,
    external_ego: Option<u64>,
    pedestrians: &'a [NetworkPedestrian],
    hazards: &'a [RoadHazard],
}

impl SweptObbSafetyFilter<'_> {
    fn blocks(&self, vehicle: &NetworkVehicle, pose: Pose3) -> bool {
        let hits = |other: Pose3, footprint, height, clearance| {
            if are_vertically_separated(pose.position.z, self.height, other.position.z, height) {
                return false;
            }
            let radius = match footprint {
                Footprint::Rectangle { length, width } => length.hypot(width) * 0.5,
                Footprint::Circle { radius } => radius,
            };
            let Footprint::Rectangle { length, width } = self.clearance else {
                unreachable!()
            };
            let reach = length.hypot(width) * 0.5 + radius;
            if (pose.position.x - other.position.x).abs() > reach
                || (pose.position.y - other.position.y).abs() > reach
            {
                return false;
            }
            // Existing proximity within the skin may occur when an external body
            // moves into it. Continue to enforce the actual footprint.
            let within_skin = clearance
                && !are_vertically_separated(
                    vehicle.pose.position.z,
                    self.height,
                    other.position.z,
                    height,
                )
                && footprints_overlap(self.clearance, vehicle.pose, footprint, other);
            let shape = if clearance && !within_skin {
                self.clearance
            } else {
                self.footprint
            };
            footprints_overlap(shape, pose, footprint, other)
        };
        self.vehicles
            .iter()
            .any(|(&id, &(other, footprint, height))| {
                id != vehicle.id && hits(other, footprint, height, self.external_ego != Some(id))
            })
            || self.pedestrians.iter().any(|other| {
                (other.is_sidewalk_cyclist()
                    || matches!(
                        other.behavior,
                        PedestrianBehaviorState::Crossing { .. }
                            | PedestrianBehaviorState::SuddenCross { .. }
                    ))
                    && hits(other.pose, other.footprint(), other.height(), true)
            })
            || self.hazards.iter().any(|hazard| {
                hazard.kind.is_blocking()
                    && hits(hazard.pose, hazard.footprint(), hazard.height, true)
            })
    }

    /// Sweep the combined longitudinal and lateral motion, including a stopped
    /// vehicle moving across the lane. Return the last safe fraction of the tick.
    fn clip_lane_change(
        &self,
        vehicle: &NetworkVehicle,
        travel: f64,
        lateral_progress: f64,
        pose_at: impl Fn(f64) -> Result<Pose3, CoreError>,
    ) -> Result<(f64, Pose3), CoreError> {
        let samples = (travel / 0.25)
            .ceil()
            .max((lateral_progress * 64.0).ceil())
            .max(2.0) as usize;
        let mut safe: f64 = 0.0;
        let mut pose = vehicle.pose;
        for step in 1..=samples {
            let fraction = step as f64 / samples as f64;
            let candidate = pose_at(fraction)?;
            if self.blocks(vehicle, candidate) {
                let mut blocked = fraction;
                for _ in 0..8 {
                    let mid = safe.midpoint(blocked);
                    let candidate = pose_at(mid)?;
                    if self.blocks(vehicle, candidate) {
                        blocked = mid;
                    } else {
                        safe = mid;
                        pose = candidate;
                    }
                }
                return Ok((safe, pose));
            }
            safe = fraction;
            pose = candidate;
        }
        Ok((safe, pose))
    }

    /// Sweep each traversed lane in order and refine the first blocked station.
    fn clip(
        &self,
        network: &RoadNetwork,
        vehicle: &NetworkVehicle,
        path: &[(usize, f64, f64)],
    ) -> Result<Option<(usize, f64, f64)>, CoreError> {
        let mut traveled = 0.0;
        let mut previous = (vehicle.lane_index, vehicle.s_along_lane);
        for &(lane, start, end) in path {
            let length = end - start;
            if lane != previous.0 {
                let before = vehicle.lane_pose(network, previous.0, previous.1)?;
                let after = vehicle.lane_pose(network, lane, start)?;
                let midpoint = Pose3 {
                    position: blend_point(before.position, after.position, 0.5),
                    yaw: normalize_angle(
                        before.yaw + 0.5 * normalize_angle(after.yaw - before.yaw),
                    ),
                    ..before
                };
                if self.blocks(vehicle, midpoint) || self.blocks(vehicle, after) {
                    return Ok(Some((previous.0, previous.1, traveled)));
                }
            }
            if length <= 0.0 {
                continue;
            }
            let samples = (length / 0.5).ceil().max(2.0) as usize;
            let mut safe = start;
            for step in 1..=samples {
                let s = start + length * (step as f64 / samples as f64);
                if self.blocks(vehicle, vehicle.lane_pose(network, lane, s)?) {
                    let mut blocked = s;
                    for _ in 0..6 {
                        let mid = safe.midpoint(blocked);
                        if self.blocks(vehicle, vehicle.lane_pose(network, lane, mid)?) {
                            blocked = mid;
                        } else {
                            safe = mid;
                        }
                    }
                    return Ok(Some((lane, safe, traveled + safe - start)));
                }
                safe = s;
            }
            previous = (lane, end);
            traveled += length;
        }
        Ok(None)
    }
}

impl OpenWorldTraffic {
    /// Re-evaluate speeds after initial configuration. Runtime edits never reset traffic.
    pub fn refresh_initial_traffic_speeds(&mut self) -> Result<(), CoreError> {
        if self.event_time > 0.0 {
            return Ok(());
        }
        let mut order: Vec<_> = self
            .vehicles
            .iter()
            .enumerate()
            .skip(usize::from(self.ego_external_physics))
            .map(|(index, car)| (index, car.lane_index, car.s_along_lane))
            .collect();
        // External physics updates the pose but not its stored lane station.
        // An off-road pose may have no usable lane projection.
        if self.ego_external_physics
            && let Ok((lane, station, _)) = self.automatic_takeover_pose()
        {
            order.push((0, lane, station));
        }
        order.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut ahead = vec![None; self.network.driving_lanes.len()];
        let mut initial = vec![Vec::new(); self.network.driving_lanes.len()];
        if self.traffic_model() == TrafficModelPreset::MovaraNative {
            for other in self
                .road_users()
                .skip(usize::from(self.ego_external_physics))
            {
                occupy(&self.network, &mut initial, other);
            }
        }
        for (index, lane_index, station) in order {
            let car = &self.vehicles[index];
            if self.ego_external_physics && index == 0 {
                ahead[lane_index] = Some((station, car.speed, self.apparent_decel(car)));
                continue;
            }
            let lane = &self.network.driving_lanes[lane_index];
            let params = driver_parameters(self.traffic_model_params, car.driver_profile);
            let friction = self.effective_friction_at(car.pose.position);
            let mut speed = self
                .motor_cruise(car)
                .min(self.lane_signs[lane.index].speed(
                    lane,
                    station,
                    params.comfort_decel * friction,
                ))
                .min(curve_approach_speed(
                    lane,
                    &self.curve_limits[lane.index],
                    station,
                    0.0,
                ));
            if let Some((position, leader_speed, apparent_decel)) = ahead[lane.index] {
                speed = self.traffic_model().spawn_speed(
                    params,
                    speed,
                    Leader {
                        gap: position - station - self.config.vehicle_length,
                        speed: leader_speed,
                        apparent_decel,
                    },
                    friction,
                );
            }
            if self.traffic_model() == TrafficModelPreset::MovaraNative {
                speed = self.native_entry_speed(car, speed, &initial);
            }
            ensure_finite("initial_speed", speed)?;
            ahead[lane.index] = Some((station, speed, params.comfort_decel * friction));
            self.vehicles[index].speed = speed;
        }
        Ok(())
    }

    fn motor_cruise(&self, vehicle: &NetworkVehicle) -> f64 {
        let lane = &self.network.driving_lanes[vehicle.lane_index];
        let limit = self.lane_signs[lane.index].limit_at(lane, vehicle.s_along_lane);
        if self.traffic_model() == TrafficModelPreset::CarlaTm {
            return vehicle.tm_cruise(limit, self.traffic_model_params.speed_diff_pct);
        }
        limit.min(self.config.cruise_speed_mps * vehicle.driver_profile.speed_scale)
    }

    pub(super) fn fill_traffic_density(&mut self, target: usize) -> Result<(), CoreError> {
        if self.vehicles.len() >= target {
            return Ok(());
        }
        let clearance = self
            .config
            .min_spawn_clearance_m
            .max(self.config.vehicle_length + FOLLOW_MARGIN_M);
        let margin = 0.5 * clearance;
        let mut added = Vec::new();
        let mut next_id = self.next_entity_id;
        let ego_external = self.ego_external_physics.then(|| self.vehicles[0].id);
        let eligible: Vec<_> = self
            .network
            .driving_lanes
            .iter()
            .filter(|lane| !lane.bicycle_only && !lane.is_junction_lane)
            .collect();
        for offset in [0.0, margin] {
            let mut positions: Vec<_> = eligible
                .iter()
                .map(|lane| (*lane, margin + offset))
                .collect();
            while !positions.is_empty() && self.vehicles.len() + added.len() < target {
                positions.retain_mut(|(lane, station)| {
                    let s = *station;
                    *station += clearance;
                    s <= lane.length - margin && *station > s
                });
                for &(lane, next_station) in &positions {
                    if self.vehicles.len() + added.len() == target {
                        break;
                    }
                    let s = next_station - clearance;
                    if !lane.can_traverse_from(s) || !self.lane_permissions.can_spawn(lane.index, s)
                    {
                        continue;
                    }
                    if self
                        .network
                        .lane_conflicts(lane.index)
                        .iter()
                        .any(|zone| s + margin >= zone.my_s_enter && s - margin <= zone.my_s_exit)
                    {
                        continue;
                    }
                    let road_users = || self.road_users().chain(&added);
                    if self.network.has_oncoming_traffic(lane.index, |i| {
                        road_users().any(|v| Some(v.id) != ego_external && v.lane_index == i)
                    }) || road_users().any(|other| {
                        Some(other.id) != ego_external
                            && other
                                .occupied_station(&self.network, lane.index)
                                .is_some_and(|at| (s - at).abs() < clearance)
                    }) {
                        continue;
                    }
                    let mut candidate = spawn_vehicle(
                        &self.network,
                        &self.curve_limits,
                        &self.lane_signs,
                        self.config,
                        next_id,
                        lane.index,
                        s,
                    )?;
                    if !spawn_is_clear(self.config, &candidate, road_users())
                        || self.spawn_obstructed(
                            &candidate,
                            self.pedestrians.iter().chain(&self.sidewalk_cyclists),
                        )
                    {
                        continue;
                    }
                    // Merge newly inserted vehicles into the moving stream from rest.
                    candidate.speed = 0.0;
                    candidate.perceived_accel_timer = 0.0;
                    added.push(candidate);
                    next_id += 1;
                }
            }
        }
        self.total_spawned += added.len() as u64;
        self.next_entity_id = next_id;
        self.vehicles.extend(added);
        Ok(())
    }

    fn spawn_obstructed<'a>(
        &self,
        vehicle: &NetworkVehicle,
        mut sidewalk_users: impl Iterator<Item = &'a NetworkPedestrian>,
    ) -> bool {
        let (pose, shape, height) = body(vehicle, self.config);
        self.hazards
            .iter()
            .any(|hazard| hazard.overlaps(pose, shape, height))
            || sidewalk_users.any(|user| {
                !are_vertically_separated(
                    pose.position.z,
                    height,
                    user.pose.position.z,
                    user.height(),
                ) && footprints_overlap(shape, pose, user.footprint(), user.pose)
            })
    }

    pub(super) fn automatic_takeover_pose(&self) -> Result<(usize, f64, Pose3), CoreError> {
        let ego = self
            .vehicles
            .first()
            .ok_or_else(|| super::ego_transition_error("no ego vehicle"))?;
        let footprint = Footprint::Rectangle {
            length: self.config.vehicle_length,
            width: self.config.vehicle_width,
        };
        let occupied = self
            .road_users()
            .skip(1)
            .map(|car| (car.id, body(car, self.config)))
            .collect();
        let safety = SweptObbSafetyFilter {
            footprint,
            clearance: footprint,
            height: self.config.vehicle_height,
            vehicles: &occupied,
            external_ego: None,
            pedestrians: &self.pedestrians,
            hazards: &self.hazards,
        };
        let point = ego.pose.position;
        let mut best = None;
        let mut best_score = f64::INFINITY;
        for lane in self
            .network
            .driving_lanes
            .iter()
            .filter(|lane| !lane.bicycle_only)
        {
            for (index, pair) in lane.polyline.windows(2).enumerate() {
                let a = pair[0];
                let b = pair[1];
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let squared = dx * dx + dy * dy;
                if squared == 0.0 {
                    continue;
                }
                let fraction =
                    (((point.x - a.x) * dx + (point.y - a.y) * dy) / squared).clamp(0.0, 1.0);
                let center = blend_point(a, b, fraction);
                let distance = (center.x - point.x).hypot(center.y - point.y);
                if distance > 4.0 || (center.z - point.z).abs() > 1.0 {
                    continue;
                }
                let station = lane.stations[index]
                    + fraction * (lane.stations[index + 1] - lane.stations[index]);
                if !lane.can_traverse_from(station) {
                    continue;
                }
                let pose = self.network.sample_lane_pose(lane.index, station)?;
                let turn = normalize_angle(pose.yaw - ego.pose.yaw);
                let alignment = turn.cos();
                let score = distance + 1.5 * (1.0 - alignment);
                if alignment < -0.1 || score >= best_score {
                    continue;
                }
                if (0..=16).any(|sample| {
                    let t = f64::from(sample) / 16.0;
                    safety.blocks(
                        ego,
                        Pose3 {
                            position: blend_point(point, pose.position, t),
                            yaw: normalize_angle(ego.pose.yaw + turn * t),
                            ..pose
                        },
                    )
                }) {
                    continue;
                }
                best_score = score;
                best = Some((lane.index, station, pose));
            }
        }
        best.ok_or_else(|| super::ego_transition_error("no clear lane near the ego vehicle"))
    }

    /// Plan from the current world and publish only after all fallible stages succeed.
    pub(super) fn step_traffic(
        &mut self,
        dt: f64,
        intents: &BTreeMap<EntityId, crate::events::VehicleIntent>,
        proposals: &BTreeMap<u64, super::AgentAction>,
    ) -> Result<TrafficStepStats, CoreError> {
        crate::motion::validate_dt(dt)?;
        let signals = self.advance_traffic_signals(dt)?;
        let mut pedestrians = self.advance_pedestrians(&signals, dt)?;
        let sidewalk_cyclists = self.advance_sidewalk_cyclists(&pedestrians, dt)?;
        let pedestrian_count = pedestrians.len();
        pedestrians.extend(sidewalk_cyclists);

        let plan = self.plan_lane_changes(dt, &signals, proposals)?;
        let mut motion =
            self.propose_road_motion(dt, plan, &signals, &pedestrians, intents, proposals)?;
        let impacts = self.settle_native_motion(dt, &mut motion, &mut pedestrians)?;
        let mut entry_rng = self.entry_rng;
        let mut next_entity_id = self.next_entity_id;
        let spawned_count = self.replenish_vehicles(
            &mut motion,
            &pedestrians,
            &mut entry_rng,
            &mut next_entity_id,
        )?;
        let ProposedMotion {
            vehicles,
            cyclists,
            mut drivers,
            rng,
            cyclist_rng,
            despawned_count,
            ..
        } = motion;
        let cyclists =
            self.replenish_cyclists(&mut next_entity_id, &vehicles, cyclists, &pedestrians)?;

        self.update_ego_contact(&vehicles, &cyclists, &pedestrians, &impacts);
        drivers.retain(|id, _| vehicles.binary_search_by_key(id, |v| v.id).is_ok());
        self.native_drivers = drivers;
        self.ego_sweep = None;
        self.last_impacts = impacts;
        self.entry_rng = entry_rng;
        self.signals = signals;
        self.rng = rng;
        self.cyclist_rng = cyclist_rng;
        self.next_entity_id = next_entity_id;
        self.total_spawned += spawned_count as u64;
        self.total_despawned += despawned_count as u64;
        self.vehicles = vehicles;
        self.cyclists = cyclists;
        self.sidewalk_cyclists = pedestrians.split_off(pedestrian_count);
        self.pedestrians = pedestrians;
        Ok(TrafficStepStats {
            active_count: self.vehicles.len(),
            spawned_count,
            despawned_count,
        })
    }

    fn advance_traffic_signals(&self, dt: f64) -> Result<JunctionSignalController, CoreError> {
        let mut signals = self.signals.clone();
        let mut demand = BTreeMap::<_, JunctionDemand>::new();
        for vehicle in self.road_users() {
            let lane = &self.network.driving_lanes[vehicle.lane_index];
            if let Some((id, group)) = lane.signal_junction_id.zip(lane.signal_group) {
                let distance = self.signal_stop(lane, vehicle.dimensions(self.config).0)
                    - vehicle.s_along_lane;
                let distance = if distance.abs() < 1e-6 { 0.0 } else { distance };
                let entry = demand.entry(id).or_default();
                if lane.left_turn_only {
                    entry.observe_left_approach(group, distance, vehicle.speed);
                } else {
                    entry.observe_approach(group, distance, vehicle.speed);
                }
                if let Some(approach) = lane.approach_direction {
                    entry.observe_approach_direction(approach, distance, vehicle.speed);
                }
            }
            if vehicle.s_along_lane <= 35.0 && vehicle.speed < 1.5 {
                for &(id, direction) in &self.downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::TwoPhase {
                        demand.entry(id).or_default().downstream[direction] += 1.0;
                    }
                }
                for &(id, direction) in &self.through_downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::ProtectedLeft {
                        demand.entry(id).or_default().downstream[direction] += 1.0;
                    }
                }
                for &(id, direction) in &self.left_downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::ProtectedLeft {
                        demand.entry(id).or_default().left_downstream[direction] += 1.0;
                    }
                }
                for &(id, slot) in &self.approach_downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::SplitApproach {
                        demand.entry(id).or_default().approach_downstream[slot] += 1.0;
                    }
                }
            }
        }
        signals.advance(dt, &demand)?;
        Ok(signals)
    }

    fn plan_lane_changes(
        &self,
        dt: f64,
        signals: &JunctionSignalController,
        proposals: &BTreeMap<u64, super::AgentAction>,
    ) -> Result<LanePlan, CoreError> {
        let motor_model = self.traffic_model();
        let mut occupants = vec![Vec::new(); self.network.driving_lanes.len()];
        // An externally controlled pose has no current lane station.
        let external_count = usize::from(self.ego_external_physics);
        let mut by_lane: Vec<_> = self.road_users().skip(external_count).collect();
        by_lane.sort_by(|a, b| {
            a.lane_index
                .cmp(&b.lane_index)
                .then_with(|| b.s_along_lane.total_cmp(&a.s_along_lane))
                .then(a.id.cmp(&b.id))
        });
        for vehicle in &by_lane {
            occupy(&self.network, &mut occupants, vehicle);
        }
        let native = motor_model == TrafficModelPreset::MovaraNative;
        let mut drivers = self.native_drivers.clone();
        let mut planned = Vec::with_capacity(by_lane.len());
        for original in by_lane {
            let mut vehicle = original.clone();
            vehicle.lane_change_cooldown_s = (vehicle.lane_change_cooldown_s - dt).max(0.0);
            if let Some(next) = proposals.get(&vehicle.id).and_then(|a| a.next_lane_index) {
                vehicle.planned_successor = Some(next);
            }
            let route_selected = native
                && vehicle.planned_successor.is_some_and(|i| {
                    self.network.driving_lanes[vehicle.lane_index]
                        .successors
                        .contains(&i)
                });
            if vehicle.accident.is_some() {
                planned.push(vehicle);
                continue;
            }
            let driver = if native && !vehicle.is_cyclist() {
                let driver = drivers.entry(vehicle.id).or_default();
                driver.observe(self, original)?;
                Some(driver)
            } else {
                None
            };
            let lane = &self.network.driving_lanes[vehicle.lane_index];
            let can_change = driver.is_none()
                || (vehicle.lane_change.is_none()
                    && (lane.left_adjacent_lane.is_some() || lane.right_adjacent_lane.is_some()));
            if vehicle.tm_lane_changes() && !route_selected && can_change {
                let view = driver.as_ref().map(|d| d.frame.as_ref());
                let perceived = view.map(|f| f.occupants(self));
                self.plan_lane_change(
                    &mut vehicle,
                    perceived.as_deref().unwrap_or(&occupants),
                    signals,
                    view,
                    dt,
                )?;
            } else {
                vehicle.lc2013 = Default::default();
            }
            if original.lane_change.is_none()
                && let Some(change) = vehicle.lane_change
            {
                occupants[change.target_lane].push((
                    vehicle.id,
                    change.target_station(&self.network, vehicle.s_along_lane),
                    vehicle.speed,
                ));
            }
            planned.push(vehicle);
        }
        if motor_model == TrafficModelPreset::CarlaTm {
            super::carla::plan(
                &self.network,
                &self.tm_crossings,
                &mut planned,
                self.event_time,
                self.dawdle_seed,
            );
        }
        Ok(LanePlan {
            planned,
            occupants,
            drivers,
        })
    }

    fn propose_road_motion(
        &self,
        dt: f64,
        plan: LanePlan,
        signals: &JunctionSignalController,
        pedestrians: &[NetworkPedestrian],
        intents: &BTreeMap<EntityId, crate::events::VehicleIntent>,
        proposals: &BTreeMap<u64, super::AgentAction>,
    ) -> Result<ProposedMotion, CoreError> {
        let LanePlan {
            planned,
            mut occupants,
            mut drivers,
        } = plan;
        let mut rng = self.rng;
        let mut cyclist_rng = self.cyclist_rng;
        let motor_model = self.traffic_model();
        let motor_parameters = self.traffic_model_params();
        let mut occupied_poses: BTreeMap<_, _> = self
            .road_users()
            .map(|vehicle| (vehicle.id, body(vehicle, self.config)))
            .collect();
        let external_count = usize::from(self.ego_external_physics);
        let external_ego = self.ego_external_physics.then(|| self.vehicles[0].id);
        let native = motor_model == TrafficModelPreset::MovaraNative;
        let mut paths = BTreeMap::new();
        let mut leaving = HashSet::new();
        let mut vehicles = Vec::with_capacity(self.vehicles.len());
        let mut cyclists = Vec::with_capacity(self.cyclists.len());
        vehicles.extend(self.vehicles.iter().take(external_count).cloned());
        let mut despawned_count = 0;
        // Following uses the same time slice for every driver, including new lane
        // reservations. Keep live occupancy for conflict and collision resolution.
        let shared_stops = self.shared_stops(&planned, &occupants, signals);
        let leaders_at_start = occupants.clone();
        for original in &planned {
            let mut vehicle = original.clone();
            let lane = &self.network.driving_lanes[vehicle.lane_index];
            let is_cyclist = vehicle.is_cyclist();
            let lane_signs = self.rules_for(is_cyclist);
            if vehicle.accident.is_some() {
                vehicle.longitudinal_step = None;
                vehicle.realized_acceleration = Vec3::ZERO;
                if is_cyclist {
                    cyclists.push(vehicle);
                } else {
                    vehicles.push(vehicle);
                }
                continue;
            }
            let driver = if native && !is_cyclist {
                drivers.get_mut(&vehicle.id)
            } else {
                None
            };
            let view = driver.as_ref().map(|d| d.frame.clone());
            let view = view.as_deref();
            let perceived = view.map(|f| f.occupants(self));
            let leaders_at_start = perceived.as_deref().unwrap_or(&leaders_at_start);
            let intent = intents.get(&EntityId(vehicle.id));
            let (length, width, height) = vehicle.dimensions(self.config);
            let rect = Footprint::Rectangle { length, width };
            let safety_clearance = Footprint::Rectangle {
                length: length + 2.0 * SAFETY_MARGIN_M,
                width: width + 2.0 * SAFETY_MARGIN_M,
            };
            let model = if is_cyclist {
                TrafficModelPreset::IdmStandard
            } else {
                motor_model
            };
            let enforce_limit_at_transition = matches!(
                model,
                TrafficModelPreset::Krauss | TrafficModelPreset::Gipps
            );
            let route_rng = if is_cyclist {
                &mut cyclist_rng
            } else {
                &mut rng
            };
            let profile = vehicle.driver_profile;
            let mut cruise = if is_cyclist {
                lane_signs[lane.index]
                    .limit_at(lane, vehicle.s_along_lane)
                    .min(cyclists::desired_speed(&vehicle))
            } else {
                self.motor_cruise(&vehicle)
            };
            if let Some(intent) = intent.filter(|intent| intent.decel.is_none()) {
                cruise = lane_signs[lane.index]
                    .limit_at(lane, vehicle.s_along_lane)
                    .min(intent.speed);
            }
            let mut parameters = if is_cyclist {
                cyclists::parameters()
            } else {
                driver_parameters(motor_parameters, profile)
            };
            if model == TrafficModelPreset::CarlaTm {
                parameters.min_gap_m = vehicle.tm_margin(parameters.min_gap_m);
            }
            let friction = self.effective_friction_at(original.pose.position);
            let remaining = lane.length - vehicle.s_along_lane;
            let curve_limit = |index, station, offset| {
                if is_cyclist {
                    self.cyclist_curve_speed(index, station, offset)
                } else {
                    curve_approach_speed(
                        &self.network.driving_lanes[index],
                        &self.curve_limits[index],
                        station,
                        offset,
                    )
                }
            };
            let mut curve_speed = curve_limit(lane.index, vehicle.s_along_lane, 0.0);
            let successors = self
                .network
                .usable_successors(lane, is_cyclist, vehicle.approach);
            if remaining < CURVE_LOOKAHEAD_M {
                for next in successors.clone() {
                    curve_speed = curve_speed.min(curve_limit(next, 0.0, remaining));
                }
            }
            let braking = parameters.comfort_decel * friction;
            let station = vehicle.s_along_lane;
            let signs = &lane_signs[lane.index];
            let mut sign_speed = signs.speed(lane, station, braking);
            if model == TrafficModelPreset::CarlaTm {
                let target = cruise;
                let mut preview = |index: usize, s: f64| {
                    cruise = cruise.min(lane_signs[index].tm_target(
                        &vehicle,
                        s,
                        target,
                        parameters.speed_diff_pct,
                    ));
                };
                preview(lane.index, station);
                if let Some(change) = vehicle.lane_change {
                    preview(
                        change.target_lane,
                        change.target_station(&self.network, station),
                    );
                }
                let mut distance = remaining;
                for next in vehicle.tm_route() {
                    if distance >= 3.5 * target {
                        break;
                    }
                    preview(next, -distance);
                    distance += self.network.driving_lanes[next].length;
                }
            }
            let mut stop = signs.stop(station, length * 0.5, None);
            let mut consider = |index: usize, s: f64| {
                let rules = &lane_signs[index];
                sign_speed =
                    sign_speed.min(rules.speed(&self.network.driving_lanes[index], s, braking));
                if let Some(candidate) = rules.stop(s, length * 0.5, None)
                    && stop.is_none_or(|(_, distance)| candidate.1 < distance)
                {
                    stop = Some(candidate);
                }
            };
            if let Some(change) = vehicle.lane_change {
                consider(
                    change.target_lane,
                    change.target_station(&self.network, station),
                );
            }
            if remaining < CURVE_LOOKAHEAD_M {
                let mut options = successors.clone();
                let next = vehicle
                    .planned_successor
                    .filter(|i| lane.successors.contains(i))
                    .or_else(|| options.next().filter(|_| options.next().is_none()));
                if let Some(next) = next {
                    consider(next, -remaining);
                }
            }
            let sign_stop = vehicle.stop_distance(stop, dt);
            cruise = cruise.min(curve_speed).min(sign_speed);
            vacate(&mut occupants, &vehicle);
            let observed = perceived.as_deref().unwrap_or(&occupants);
            let light_stop = |lane: &DirectedLane| {
                view.map_or_else(|| red_or_yellow(lane, signals), |v| v.red_or_yellow(lane))
                    .then(|| self.signal_stop(lane, length))
            };
            let center_clearance = |id| {
                self.vehicle_by_id(id).map_or(length, |leader| {
                    (length + leader.dimensions(self.config).0) / 2.0
                })
            };
            let apparent_decel = |id| {
                if view.is_some() {
                    return braking;
                }
                self.vehicle_by_id(id)
                    .map_or(braking, |car| self.apparent_decel(car))
            };
            let leader = |index: usize, at: f64, cruise: f64| {
                Neighbors::at(&leaders_at_start[index], vehicle.id, at)
                    .ahead
                    .map_or(
                        (f64::INFINITY, cruise, braking, 0),
                        |(id, station, speed)| {
                            (
                                station - at - center_clearance(id),
                                speed,
                                apparent_decel(id),
                                id,
                            )
                        },
                    )
            };
            let (mut gap, mut leader_speed, mut leader_decel, mut lead_id) =
                leader(lane.index, station, cruise);
            let target_leader = vehicle.lane_change.map(|change| {
                let target = &self.network.driving_lanes[change.target_lane];
                let at = change.target_station(&self.network, station);
                curve_speed = curve_speed.min(curve_limit(target.index, at, 0.));
                cruise = cruise
                    .min(lane_signs[target.index].limit_at(target, at))
                    .min(curve_speed);
                leader(target.index, at, cruise)
            });
            // A long merge can have two distinct connector IDs over the same
            // strip of pavement. Use the same observation time as normal following.
            for zone in self.network.lane_conflicts(lane.index) {
                if zone.my_s_enter - station > CROSS_LANE_RANGE_M {
                    break;
                }
                if zone.kind != ConflictKind::Merging || zone.my_s_exit < lane.length {
                    continue;
                }
                let other = &self.network.driving_lanes[zone.other_lane];
                for &(id, s, v) in &leaders_at_start[zone.other_lane] {
                    if id != vehicle.id
                        && let Some(ahead) = merged_headway(lane, station, other, s, zone)
                        && ahead > 0.0
                    {
                        let distance = ahead - center_clearance(id);
                        if distance < gap {
                            (gap, leader_speed, leader_decel, lead_id) =
                                (distance, v, apparent_decel(id), id);
                        }
                    }
                }
            }
            // A leader just beyond a section boundary is still ahead of us.
            if let Some(next) = vehicle
                .planned_successor
                .filter(|next| {
                    (model == TrafficModelPreset::CarlaTm || view.is_some())
                        && lane.successors.contains(next)
                })
                .or_else(|| {
                    (successors.clone().count() == 1)
                        .then(|| successors.clone().next())
                        .flatten()
                })
                && let Some(&(id, first, speed)) = leaders_at_start[next]
                    .iter()
                    .filter(|other| other.0 != vehicle.id)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
            {
                let distance = lane.length - original.s_along_lane + first - center_clearance(id);
                if distance < gap {
                    (gap, leader_speed, leader_decel, lead_id) =
                        (distance, speed, apparent_decel(id), id);
                }
            }
            let nearest = target_leader
                .filter(|(other, ..)| *other < gap)
                .map_or((gap, leader_speed, lead_id), |(g, v, _, id)| (g, v, id));
            let nearest_gap = nearest.0;
            let mut free_distance = (nearest_gap - FOLLOW_CLEARANCE_M).max(0.0);
            let rtor = rtor_thresholds(signals.config(), profile);
            let rtor_permitted = view.is_none()
                && self.right_turn_on_red_permitted(
                    original,
                    lane,
                    signals,
                    &occupants,
                    pedestrians,
                    rtor,
                );
            if rtor_permitted || (view.is_none() && self.in_rtor_junction_turn(lane, signals)) {
                cruise = cruise.min(rtor.max_turn_speed_mps);
            }
            let rush_light = model == TrafficModelPreset::CarlaTm
                && red_or_yellow(lane, signals)
                && vehicle.tm_ignore_light(self.dawdle_seed, parameters.ignore_lights_ratio);
            let past_line = model == TrafficModelPreset::CarlaTm
                && original.s_along_lane > self.signal_stop(lane, length) + 1e-6;
            let pass_signal =
                (rtor_permitted && model != TrafficModelPreset::CarlaTm) || rush_light || past_line;
            let mut stop_line = if pass_signal {
                None
            } else {
                light_stop(lane).filter(|&stop| view.is_none() || station <= stop)
            };
            let mut line_reason = StopReason::Signal;
            if let Some(entry) = vehicle.tm_queue_entry() {
                line_reason = StopReason::JunctionQueue;
                // A served STOP sign must not release a car into an occupied
                // crossing before the two-second FIFO dwell expires.
                stop_line = Some(if original.speed < 0.001 {
                    station
                } else if sign_stop.is_finite() && station + sign_stop <= entry + 0.5 * length {
                    // Honour the posted position, bounded by the connection entrance.
                    (station + sign_stop).min(entry)
                } else {
                    (entry - SIGNAL_STOP_MARGIN).max(0.0)
                });
            }
            if parameters.keep_clear
                && !lane.is_junction_lane
                && successors.clone().next().is_some()
                && successors
                    .clone()
                    .all(|next| !self.junction_route_open(next, observed))
            {
                let junction_stop = self.signal_stop(lane, length);
                if stop_line.is_none_or(|stop| junction_stop < stop) {
                    stop_line = Some(junction_stop);
                    line_reason = StopReason::BlockedExit;
                }
            }
            if let Some(&hold) = shared_stops.get(&vehicle.id)
                && stop_line.is_none_or(|stop| hold < stop)
            {
                stop_line = Some(hold);
                line_reason = StopReason::SharedLane;
            }
            let signal_distance =
                stop_line.map_or(f64::INFINITY, |stop| (stop - vehicle.s_along_lane).max(0.0));
            let hazard_pose = Pose3 {
                yaw: self
                    .network
                    .sample_lane_pose(lane.index, vehicle.s_along_lane)?
                    .yaw,
                ..original.pose
            };
            let (hazard_distance, hazard_id) =
                self.nearest_hazard(view, hazard_pose, (length, width, height));
            let queued = model != TrafficModelPreset::CarlaTm
                && lane.signal_junction_id.is_some()
                && vehicle.queue_departure(
                    !pass_signal && light_stop(lane).is_some(),
                    remaining,
                    gap + length,
                    leader_speed,
                    dt,
                    length,
                );
            let conflict_distance = self.conflict_stop_distance(original, observed, false);
            let target_conflict = vehicle.lane_change.map_or(f64::INFINITY, |change| {
                self.lane_conflict_distance(
                    original,
                    change.target_lane,
                    change.target_station(&self.network, original.s_along_lane),
                    observed,
                    false,
                )
            });
            let can_recover = conflict_distance.is_finite()
                && free_distance > CONFLICT_STOP_MARGIN
                && stop_line.is_none();
            let recovering = can_recover && original.yielding_time >= YIELD_RECOVERY_DELAY;
            let conflict_stop = if recovering {
                self.conflict_stop_distance(original, observed, true)
            } else {
                conflict_distance
            };
            let mut stop_distance = f64::INFINITY;
            let mut stop_reason = None;
            let mut consider_stop = |distance: f64, reason| {
                if distance < stop_distance {
                    stop_distance = distance;
                    stop_reason = Some(reason);
                }
            };
            if queued {
                consider_stop(0.0, StopReason::DepartureDelay);
            }
            consider_stop(signal_distance, line_reason);
            if let Some(window) = self.lane_permissions.final_window(lane.index) {
                let limit = if vehicle.lane_change.is_some() {
                    self.lane_permissions
                        .change_end(lane.index, station)
                        .unwrap_or(station)
                } else {
                    // Drivers can stop slightly short of their aim. Aim inside
                    // the opening and cap travel at the last legal launch,
                    // even when only one launch station fits.
                    free_distance = free_distance.min((window.last_start - station).max(0.));
                    window.wait_at()
                };
                consider_stop((limit - station).max(0.), StopReason::LaneChange);
            }
            if let Some(distance) = vehicle.lc2013.merge_stop {
                consider_stop(distance, StopReason::LaneChange);
            }
            let (pedestrian_distance, pedestrian_id) = self.pedestrian_yield_distance_within(
                original,
                view.map_or(pedestrians, |v| &v.pedestrians),
                CROSS_LANE_RANGE_M,
                view,
            );
            consider_stop(pedestrian_distance, StopReason::Pedestrian);
            consider_stop(
                conflict_stop.min(target_conflict.max(0.0)),
                StopReason::Conflict,
            );
            consider_stop(hazard_distance, StopReason::Hazard);
            consider_stop(sign_stop, StopReason::Sign);
            if let Some(change) = vehicle.lane_change {
                let target = &self.network.driving_lanes[change.target_lane];
                let end = self.signal_stop(target, length)
                    - change.target_station(&self.network, station);
                consider_stop(
                    end.min(self.signal_stop(lane, length) - station).max(0.),
                    StopReason::LaneChange,
                );
            }
            // The handoff to or from physics control also has to reach the
            // observer through a sample. A pending frame keeps its own ego.
            let observed_ego = view.map_or_else(
                || self.ego_external_physics.then(|| &self.vehicles[0]),
                |f| f.ego.as_ref(),
            );
            if let Some(ego) = observed_ego {
                let preview = SweptObbSafetyFilter {
                    footprint: rect,
                    clearance: safety_clearance,
                    height,
                    vehicles: &BTreeMap::from([(ego.id, body(ego, self.config))]),
                    external_ego: Some(ego.id),
                    pedestrians: &[],
                    hazards: &[],
                };
                let braking = parameters.comfort_decel * friction;
                let end = (vehicle.s_along_lane
                    + 0.4 * original.speed
                    + original.speed.powi(2) / (2.0 * braking)
                    + SAFETY_MARGIN_M
                    + 0.5)
                    .min(lane.length);
                if let Some((_, _, distance)) = preview.clip(
                    &self.network,
                    original,
                    &[(lane.index, vehicle.s_along_lane, end)],
                )? {
                    consider_stop(
                        (distance - SAFETY_MARGIN_M).max(0.0),
                        StopReason::ExternalEgo,
                    );
                }
            }
            let sumo = model.sumo_driver(parameters, friction);
            let follow_speed = |gap, leader_speed, apparent_decel| {
                if model == TrafficModelPreset::CarlaTm {
                    // TM uses the requested gap as the threshold for a brake
                    // command. Physical clearance is enforced independently.
                    return crate::traffic_model::FollowingDecision {
                        speed: f64::INFINITY,
                        emergency_limit: crate::traffic_model::stopping_limit(
                            original.speed,
                            gap - FOLLOW_CLEARANCE_M,
                            leader_speed,
                            2.5 * braking,
                            dt,
                        ),
                        stop_travel_m: f64::INFINITY,
                    };
                }
                if let Some(driver) = sumo {
                    return driver.decision(
                        original.speed,
                        cruise,
                        Leader {
                            gap,
                            speed: leader_speed,
                            apparent_decel,
                        },
                        false,
                        dt,
                    );
                }
                model.following_decision(
                    parameters,
                    original.speed,
                    cruise,
                    (gap, leader_speed),
                    friction,
                    dt,
                )
            };
            let stop_speed = if let Some(driver) = sumo {
                driver.decision(
                    original.speed,
                    cruise,
                    Leader {
                        gap: stop_distance,
                        speed: 0.0,
                        apparent_decel: braking,
                    },
                    true,
                    dt,
                )
            } else if model == TrafficModelPreset::CarlaTm {
                follow_speed(stop_distance + FOLLOW_CLEARANCE_M, 0.0, braking)
            } else {
                follow_speed(stop_distance + parameters.min_gap_m, 0.0, braking)
            };
            let mut following = follow_speed(gap, leader_speed, leader_decel);
            if let Some((target_gap, target_speed, target_decel, _)) = target_leader {
                following = following.combine(follow_speed(target_gap, target_speed, target_decel));
            }
            let decision = following.combine(stop_speed);
            let agent_action = proposals.get(&vehicle.id).copied();
            let nominal_speed = if let Some(action) = agent_action {
                // The driver may command more braking than the vehicle can supply.
                let accel = action.acceleration_mps2.clamp(
                    -driver
                        .as_ref()
                        .expect("native policy")
                        .config(self)
                        .braking
                        .emergency_decel,
                    parameters.max_accel,
                );
                let mut proposed =
                    (original.speed + accel * dt).clamp(0.0, cruise.max(original.speed));
                if nearest_gap.is_finite() {
                    proposed = proposed.min(following.speed);
                }
                if stop_distance.is_finite() {
                    proposed = proposed.min(stop_speed.speed);
                }
                vehicle.perceived_accel_timer = 0.0;
                vehicle.held_accel = 0.0;
                proposed
            } else if model == TrafficModelPreset::CarlaTm {
                let (unconstrained, actual) =
                    vehicle.tm_follow(cruise, nearest, stop_distance, parameters, friction, dt);
                following.speed = unconstrained;
                actual
            } else {
                decision.speed
            };
            vehicle.speed = nominal_speed;
            if agent_action.is_none()
                && view.is_none()
                && model != TrafficModelPreset::CarlaTm
                && profile.reaction_delay_s > 0.0
            {
                if vehicle.perceived_accel_timer == 0.0 {
                    vehicle.held_accel = ((nominal_speed - original.speed) / dt).clamp(
                        -2.5 * parameters.comfort_decel * friction,
                        parameters.max_accel,
                    );
                    vehicle.perceived_accel_timer = profile.reaction_delay_s;
                }
                vehicle.perceived_accel_timer = (vehicle.perceived_accel_timer - dt).max(0.0);
                vehicle.speed = (original.speed + vehicle.held_accel * dt)
                    .clamp(0.0, cruise.max(original.speed));
                let held_travel = (0.5 * original.speed + 0.5 * vehicle.speed) * dt;
                // Unfiltered braking can override slow perception near a vehicle or stop line.
                if nearest_gap < 4.0
                    || stop_distance <= 4.0
                    || held_travel >= stop_distance.min(free_distance)
                {
                    vehicle.speed = vehicle.speed.min(nominal_speed);
                }
            }
            vehicle.speed = vehicle.speed.min(vehicle.lc2013.speed_cap());
            // Emergency braking always overrides held reactions.
            let emergency_braking = vehicle.speed > decision.emergency_limit
                || vehicle.tm_control().is_some_and(|c| c.emergency);
            vehicle.speed = vehicle.speed.min(decision.emergency_limit);
            if model == TrafficModelPreset::Krauss {
                // Sample per driver and reaction interval, not per integration
                // tick or position in the update order. Use the tick midpoint.
                let interval = ((self.event_time + 0.5 * dt) / parameters.time_headway_s) as u64;
                let seed =
                    DeterministicRng::from_seed_and_entity(self.dawdle_seed, vehicle.id).next_u64();
                let draw = DeterministicRng::from_seed_and_entity(seed, interval).next_f64();
                vehicle.speed = (vehicle.speed
                    - parameters.dawdle * parameters.max_accel.min(vehicle.speed) * dt * draw)
                    .max(0.0);
            }
            // Follow the curve envelope with bounded service braking. Physical
            // conflicts can still demand stronger braking later in the step.
            let curve_braking = parameters.comfort_decel * friction;
            vehicle.speed = vehicle
                .speed
                .min(curve_speed.max(original.speed - curve_braking * dt));
            let jerk = if is_cyclist { 1.6 } else { MAX_ACCEL_JERK };
            let accel_limit = original.positive_accel + jerk * dt;
            if model != TrafficModelPreset::CarlaTm {
                vehicle.speed = vehicle.speed.min(original.speed + accel_limit * dt);
            }
            if is_cyclist {
                vehicle.speed = vehicle.speed.min(crate::entity::CYCLIST_MAX_SPEED);
            }
            if recovering {
                vehicle.speed = vehicle.speed.min(YIELD_RECOVERY_SPEED);
            }
            if let Some(intent) = intent {
                let cap = (original.speed - intent.decel.unwrap_or(parameters.comfort_decel) * dt)
                    .max(intent.speed);
                vehicle.speed = vehicle.speed.min(cap);
            }
            vehicle.speed = vehicle.speed.min(sign_speed);
            let mut step = super::LongitudinalStep {
                native: None,
                agent_action,
                start_speed: original.speed,
                leader_id: nearest_gap.is_finite().then_some(nearest.2),
                leader_gap_m: nearest_gap.is_finite().then_some(nearest_gap),
                stop_reason,
                stop_distance_m: stop_reason.map(|_| stop_distance),
                requested_travel_m: 0.0,
                travel_limited_m: 0.0,
                path_limited_m: 0.0,
                swept_clipped_m: 0.0,
                following_speed: following.speed,
                nominal_speed,
                requested_speed: vehicle.speed,
                emergency_braking,
                travel_limited: false,
                swept_clipped: false,
            };
            let (travel, motion) = if let Some(driver) = driver {
                let trajectory = driver.actuate(
                    self,
                    &mut step,
                    super::native::DrivingConditions {
                        stop_id: match stop_reason {
                            Some(StopReason::Pedestrian) => pedestrian_id,
                            Some(StopReason::Hazard) => hazard_id,
                            Some(StopReason::ExternalEgo) => observed_ego.map(|car| car.id),
                            _ => None,
                        },
                        friction,
                        dt,
                        pressure: original.brake_fraction,
                        leader_speed: nearest.1,
                        parameters,
                    },
                );
                let sample = trajectory.at(dt);
                vehicle.speed = sample.speed;
                step.requested_travel_m = sample.travel_m;
                vehicle.longitudinal_step = Some(step);
                vehicle.apply_brake_sample(sample, self.event_time);
                (sample.travel_m, Some(trajectory))
            } else {
                let mut requested = (0.5 * original.speed + 0.5 * vehicle.speed) * dt;
                if vehicle.speed == 0.0 {
                    requested = requested.min(decision.stop_travel_m);
                }
                let travel = requested.min(free_distance).min(stop_distance);
                step.requested_travel_m = requested;
                step.travel_limited_m = requested - travel;
                step.travel_limited = travel < requested;
                vehicle.longitudinal_step = Some(step);
                (travel, None)
            };
            let mut limited_by_traffic = nearest_gap.is_finite() || stop_distance.is_finite();
            if step.travel_limited {
                vehicle.speed = 0.0;
            }
            let mut s = vehicle.s_along_lane + travel;
            if !s.is_finite() {
                return Err(parameter_error("dt", "traffic movement is not finite"));
            }
            let safety = SweptObbSafetyFilter {
                footprint: rect,
                clearance: safety_clearance,
                height,
                vehicles: &occupied_poses,
                external_ego,
                pedestrians,
                hazards: &self.hazards,
            };
            if let Some(mut change) = vehicle.lane_change {
                let lead = change.signal_lead_s;
                let progress =
                    ((dt - lead).max(0.0) / change.duration_s).min(1.0 - change.progress);
                let pose_at = |fraction: f64| {
                    let lateral =
                        ((dt * fraction - lead).max(0.0) / change.duration_s).min(progress);
                    change.pose(
                        &self.network,
                        original.s_along_lane + travel * fraction,
                        change.progress + lateral,
                        original.speed + (vehicle.speed - original.speed) * fraction,
                    )
                };
                let (fraction, pose) = if let Some(motion) = motion {
                    paths.insert(
                        vehicle.id,
                        DrivenPath {
                            motion,
                            segments: Vec::new(),
                            change: original.lane_change,
                        },
                    );
                    (1.0, pose_at(1.0)?)
                } else {
                    safety.clip_lane_change(original, travel, progress, pose_at)?
                };
                if let Some(step) = &mut vehicle.longitudinal_step {
                    step.swept_clipped_m = travel * (1.0 - fraction);
                }
                let effective_dt = dt * fraction;
                change.signal_lead_s = (lead - effective_dt).max(0.0);
                change.progress = (change.progress
                    + ((effective_dt - lead).max(0.0) / change.duration_s).min(progress))
                .min(1.0);
                vehicle.s_along_lane = original.s_along_lane + travel * fraction;
                vehicle.pose = pose;
                if motion.is_none() {
                    vehicle.speed = vehicle
                        .speed
                        .min((2.0 * travel * fraction / dt - original.speed).max(0.0));
                }
                let left = lane.left_adjacent_lane == Some(change.target_lane);
                vehicle.left_blinker = left;
                vehicle.right_blinker = !left;
                vehicle.lane_change = Some(change);
                if change.progress >= 1.0 - 1e-9 {
                    vehicle.lane_index = change.target_lane;
                    vehicle.s_along_lane =
                        change.target_station(&self.network, vehicle.s_along_lane);
                    vehicle.lane_change = None;
                    vehicle.lane_change_cooldown_s = COOLDOWN_S;
                    vehicle.departure_delay_s = None;
                }
                update_vehicle_motion(
                    &mut vehicle,
                    original,
                    dt,
                    fraction < 1.0,
                    limited_by_traffic,
                );
                vehicle.brake_light |= vehicle.tm_control().is_some_and(|c| c.brake > 0.0)
                    || intent.is_some_and(|intent| intent.decel.is_some());
                occupy(&self.network, &mut occupants, &vehicle);
                occupied_poses.insert(vehicle.id, body(&vehicle, self.config));
                vehicles.push(vehicle);
                continue;
            }
            let mut exited = false;
            let mut lane_start_s = vehicle.s_along_lane;
            let mut path = Vec::new();
            loop {
                let lane = &self.network.driving_lanes[vehicle.lane_index];
                let rules = &lane_signs[lane.index];
                if motion.is_none()
                    && !path.is_empty()
                    && let Some((_, distance)) =
                        rules.stop(0.0, length * 0.5, vehicle.served_stop())
                    && s >= distance
                {
                    s = distance;
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                }
                if motion.is_none() {
                    let end = s.min(lane.length);
                    vehicle.speed = vehicle.speed.min(rules.speed(lane, end, braking));
                    // A single integration step may cross the speed boundary.
                    if lane.speed_limit_at(end) < lane.speed_limit_at(lane_start_s) {
                        vehicle.speed = vehicle.speed.min(rules.limit_at(lane, end));
                    }
                }
                if motion.is_none()
                    && !(path.is_empty() && pass_signal)
                    && red_or_yellow(lane, signals)
                {
                    let stop = self.signal_stop(lane, length);
                    // If the light changed after the vehicle passed the line, hold its position.
                    limited_by_traffic |= s > stop.max(lane_start_s);
                    s = s.min(stop.max(lane_start_s));
                    if s >= stop {
                        limited_by_traffic = true;
                        vehicle.speed = 0.0;
                    }
                    break;
                }
                if s < lane.length {
                    break;
                }
                let successors = self
                    .network
                    .usable_successors(lane, is_cyclist, vehicle.approach);
                let total_count = successors.clone().count();
                if total_count == 0 {
                    if lane.merge_into.is_some() {
                        s = self.signal_stop(lane, length).max(lane_start_s);
                        vehicle.speed = 0.;
                        limited_by_traffic = true;
                        break;
                    }
                    exited = true;
                    s = lane.length;
                    break;
                }
                let mut available = successors.clone().filter(|&next| {
                    !parameters.keep_clear || self.junction_route_open(next, observed)
                });
                let open_count = available.clone().count();
                if motion.is_none() && open_count == 0 && !lane.is_junction_lane {
                    s = self.signal_stop(lane, length).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let planned = vehicle
                    .planned_successor
                    .filter(|next| successors.clone().any(|candidate| candidate == *next));
                if motion.is_none()
                    && let Some(next) = planned
                    && open_count > 0
                    && !available.clone().any(|open| open == next)
                {
                    s = self.signal_stop(lane, length).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let next = if let Some(next) = planned {
                    next
                } else if open_count == 0 {
                    successors
                        .clone()
                        .nth((route_rng.next_u64() % total_count as u64) as usize)
                        .expect("usable successor")
                } else {
                    available
                        .nth((route_rng.next_u64() % open_count as u64) as usize)
                        .expect("available successor")
                };
                // A large tick can cross another lane, and uncommitted forks
                // can choose a shared exit only at the boundary. Recheck live
                // occupancy there. Native drivers retain their physical motion.
                if motion.is_none()
                    && lane.opposing_lane.is_none()
                    && self
                        .network
                        .has_oncoming_traffic(next, |other| !occupants[other].is_empty())
                {
                    s = (lane.length - 0.5 * length - SIGNAL_STOP_MARGIN).max(lane_start_s);
                    vehicle.speed = 0.;
                    limited_by_traffic = true;
                    break;
                }
                if motion.is_none()
                    && self.lane_conflict_distance(original, next, 0.0, &occupants, recovering)
                        <= 0.0
                {
                    s = (lane.length - CONFLICT_STOP_MARGIN).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let first = observed[next]
                    .iter()
                    .map(|&(id, s, _)| s - center_clearance(id) - FOLLOW_CLEARANCE_M)
                    .min_by(f64::total_cmp)
                    .filter(|_| motion.is_none());
                if let Some(first) = first
                    && first < 0.0
                {
                    s = (lane.length + first).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let remaining = s - lane.length;
                if remaining == s {
                    return Err(parameter_error(
                        "dt",
                        "traffic movement exceeds lane station precision",
                    ));
                }
                path.push((vehicle.lane_index, lane_start_s, lane.length));
                vehicle.approach =
                    self.network
                        .next_approach(vehicle.approach, vehicle.lane_index, next);
                vehicle.lane_index = next;
                vehicle.planned_successor = None;
                vehicle.tm_advance_route(next);
                vehicle.departure_delay_s = None;
                lane_start_s = 0.0;
                let next_limit =
                    lane_signs[next].limit_at(&self.network.driving_lanes[next], remaining);
                if motion.is_none() && (enforce_limit_at_transition || next_limit == 0.0) {
                    vehicle.speed = vehicle.speed.min(next_limit);
                }
                s = if motion.is_none() && vehicle.speed == 0.0 {
                    0.0
                } else {
                    remaining
                };
                if let Some(first) = first
                    && s > first
                {
                    s = first;
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                }
            }
            path.push((vehicle.lane_index, lane_start_s, s));
            let clipped = if motion.is_some() {
                None
            } else {
                safety.clip(&self.network, original, &path)?
            };
            if let Some(step) = &mut vehicle.longitudinal_step {
                let path_length = path
                    .iter()
                    .map(|(_, start, end)| (end - start).max(0.0))
                    .sum::<f64>();
                let reduction = travel - path_length;
                if reduction > 1e-9 {
                    step.path_limited_m = reduction;
                }
                if let Some((_, _, safe_distance)) = clipped {
                    step.swept_clipped_m = (path_length - safe_distance).max(0.0);
                }
            }
            if let Some((lane, station, distance)) = clipped {
                exited = false;
                if lane != vehicle.lane_index && model == TrafficModelPreset::CarlaTm {
                    // Commit only the transitions before the swept contact.
                    vehicle.tm_restore_route(original, &path, lane);
                }
                vehicle.lane_index = lane;
                s = station;
                vehicle.speed = vehicle
                    .speed
                    .min((2.0 * distance / dt - original.speed).max(0.0));
            }
            if let Some(motion) = motion {
                paths.insert(
                    vehicle.id,
                    DrivenPath {
                        motion,
                        segments: path,
                        change: None,
                    },
                );
                if exited {
                    leaving.insert(vehicle.id);
                    exited = false;
                }
            }
            if exited {
                occupied_poses.remove(&vehicle.id);
                despawned_count += usize::from(!is_cyclist);
            } else {
                vehicle.s_along_lane = s;
                vehicle.pose = vehicle.lane_pose(&self.network, vehicle.lane_index, s)?;
                update_vehicle_motion(
                    &mut vehicle,
                    original,
                    dt,
                    clipped.is_some(),
                    limited_by_traffic,
                );
                vehicle.brake_light |= vehicle.tm_control().is_some_and(|c| c.brake > 0.0)
                    || intent.is_some_and(|intent| intent.decel.is_some());
                vehicle.yielding_time = if can_recover && (recovering || vehicle.speed < 0.15) {
                    (original.yielding_time + dt).min(YIELD_RECOVERY_DELAY)
                } else {
                    0.0
                };
                let turn = lookahead_turn(&self.network, &vehicle)?;
                vehicle.left_blinker = turn > TURN_SIGNAL_ANGLE;
                vehicle.right_blinker = turn < -TURN_SIGNAL_ANGLE;
                occupy(&self.network, &mut occupants, &vehicle);
                occupied_poses.insert(vehicle.id, body(&vehicle, self.config));
                if is_cyclist {
                    cyclists.push(vehicle);
                } else {
                    vehicles.push(vehicle);
                }
            }
        }
        vehicles.sort_unstable_by_key(|vehicle| vehicle.id);
        cyclists.sort_unstable_by_key(|vehicle| vehicle.id);
        Ok(ProposedMotion {
            vehicles,
            cyclists,
            occupants,
            drivers,
            paths,
            leaving,
            despawned_count,
            rng,
            cyclist_rng,
        })
    }

    /// A native vehicle that reaches an exit may have made contact earlier in this step.
    fn settle_native_motion(
        &self,
        dt: f64,
        motion: &mut ProposedMotion,
        pedestrians: &mut [NetworkPedestrian],
    ) -> Result<Vec<super::NativeImpact>, CoreError> {
        if self.traffic_model() != TrafficModelPreset::MovaraNative {
            return Ok(Vec::new());
        }
        let ProposedMotion {
            vehicles,
            cyclists,
            paths,
            drivers,
            leaving,
            occupants,
            despawned_count,
            ..
        } = motion;
        let impacts = self.resolve_impacts(vehicles, cyclists, pedestrians, paths, dt)?;
        for vehicle in vehicles.iter_mut() {
            let length = vehicle.dimensions(self.config).0;
            if let Some(step) = vehicle
                .longitudinal_step
                .as_mut()
                .and_then(|step| step.native.as_mut())
                && let Some(path) = paths.get(&vehicle.id)
            {
                drivers
                    .get_mut(&vehicle.id)
                    .expect("active native driver")
                    .finish(step);
                let mut left = step.travel_m;
                for &(lane, start, end) in &path.segments {
                    let lane = &self.network.driving_lanes[lane];
                    // A missed clearance target alone is not a crossing.
                    let line = self.lane_signs[lane.index].stop_edge.map_or_else(
                        || self.signal_stop(lane, length),
                        |edge| edge - length * 0.5,
                    );
                    if red_or_yellow(lane, &self.signals)
                        && start <= line
                        && line < end.min(start + left)
                    {
                        step.crossed_stop_line = true;
                    }
                    left -= (end - start).max(0.0);
                    if left <= 0.0 {
                        break;
                    }
                }
            }
        }
        let before = vehicles.len();
        vehicles.retain(|car| !leaving.contains(&car.id) || car.accident.is_some());
        *despawned_count += before - vehicles.len();
        if !impacts.is_empty() || !leaving.is_empty() {
            occupants.iter_mut().for_each(Vec::clear);
            for v in vehicles
                .iter()
                .skip(usize::from(self.ego_external_physics))
                .chain(cyclists.iter())
            {
                occupy(&self.network, occupants, v);
            }
        }
        Ok(impacts)
    }

    /// Admit one car on a selected entry. For fixed demand start with
    /// target_vehicle_count = 0 and retry the same departure if blocked.
    /// Failed attempts consume neither an entity ID nor a random draw.
    pub fn try_enter_vehicle(&mut self, lane_index: usize) -> Result<Option<u64>, CoreError> {
        if !self.network.is_motor_entry(lane_index) {
            return Err(parameter_error(
                "lane_index",
                "expected a motor vehicle entry",
            ));
        }
        let mut occupants = vec![Vec::new(); self.network.driving_lanes.len()];
        for car in self
            .road_users()
            .skip(usize::from(self.ego_external_physics))
        {
            occupy(&self.network, &mut occupants, car);
        }
        let id = self.next_entity_id;
        let Some(car) = self.entry_candidate(
            lane_index,
            id,
            &occupants,
            &self.vehicles,
            &self.cyclists,
            self.pedestrians.iter().chain(&self.sidewalk_cyclists),
        )?
        else {
            return Ok(None);
        };
        self.vehicles.push(car);
        self.next_entity_id += 1;
        self.total_spawned += 1;
        Ok(Some(id))
    }

    fn entry_candidate<'a>(
        &self,
        lane_index: usize,
        id: u64,
        occupants: &LaneOccupants,
        vehicles: &[NetworkVehicle],
        cyclists: &[NetworkVehicle],
        pedestrians: impl Iterator<Item = &'a NetworkPedestrian>,
    ) -> Result<Option<NetworkVehicle>, CoreError> {
        // Krauss insertion uses the same jam gap as following. Respect
        // additional clearance requested by the map or demand generator.
        let gap = if self.traffic_model() == TrafficModelPreset::Krauss {
            self.traffic_model_params().min_gap_m
        } else {
            FOLLOW_MARGIN_M
        };
        let clearance = self
            .config
            .min_spawn_clearance_m
            .max(self.config.vehicle_length + gap);
        if occupants[lane_index].iter().any(|&(_, s, _)| s < clearance)
            || self
                .network
                .has_oncoming_traffic(lane_index, |other| !occupants[other].is_empty())
        {
            return Ok(None);
        }
        let mut candidate = spawn_vehicle(
            &self.network,
            &self.curve_limits,
            &self.lane_signs,
            self.config,
            id,
            lane_index,
            0.0,
        )?;
        // An entry may begin inside a crossing. Two non-overlapping
        // cars inserted there can still block each other's exits.
        if self.network.lane_conflicts(lane_index).iter().any(|zone| {
            zone.my_s_enter <= CONFLICT_STOP_MARGIN
                && occupants[zone.other_lane].iter().any(|&(_, station, _)| {
                    station >= zone.other_s_enter - CONFLICT_STOP_MARGIN
                        && station <= zone.other_s_exit
                })
        }) || !spawn_is_clear(
            self.config,
            &candidate,
            vehicles.iter().chain(cyclists.iter()),
        ) || self.spawn_obstructed(&candidate, pedestrians)
        {
            return Ok(None);
        }
        if let Some(&(id, station, speed)) = occupants[lane_index]
            .iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            let front = vehicles
                .iter()
                .chain(cyclists.iter())
                .find(|v| v.id == id)
                .expect("occupied entry has a road user");
            candidate.speed = self.traffic_model().spawn_speed(
                driver_parameters(self.traffic_model_params(), candidate.driver_profile),
                candidate.speed,
                Leader {
                    gap: station
                        - 0.5 * (self.config.vehicle_length + front.dimensions(self.config).0),
                    speed,
                    apparent_decel: self.apparent_decel(front),
                },
                self.effective_friction_at(candidate.pose.position),
            );
        }
        if self.traffic_model() == TrafficModelPreset::MovaraNative {
            candidate.speed = self.native_entry_speed(&candidate, candidate.speed, occupants);
        }
        Ok(Some(candidate))
    }

    fn replenish_vehicles(
        &self,
        motion: &mut ProposedMotion,
        pedestrians: &[NetworkPedestrian],
        entry_rng: &mut DeterministicRng,
        next_entity_id: &mut u64,
    ) -> Result<usize, CoreError> {
        let ProposedMotion {
            vehicles,
            cyclists,
            occupants,
            rng,
            ..
        } = motion;
        let native = self.traffic_model() == TrafficModelPreset::MovaraNative;
        let mut spawned_count = 0;
        let entries = &self.network.entry_lanes;
        if !entries.is_empty() && vehicles.len() < self.config.target_vehicle_count {
            let draw = if native {
                entry_rng.next_u64()
            } else {
                rng.next_u64()
            };
            let start = (draw % entries.len() as u64) as usize;
            for &lane_index in entries[start..].iter().chain(&entries[..start]) {
                if vehicles.len() == self.config.target_vehicle_count {
                    break;
                }
                if let Some(candidate) = self.entry_candidate(
                    lane_index,
                    *next_entity_id,
                    occupants,
                    vehicles,
                    cyclists,
                    pedestrians.iter(),
                )? {
                    occupants[lane_index].push((*next_entity_id, 0.0, candidate.speed));
                    vehicles.push(candidate);
                    *next_entity_id += 1;
                    spawned_count += 1;
                }
            }
        }
        Ok(spawned_count)
    }

    fn update_ego_contact(
        &mut self,
        vehicles: &[NetworkVehicle],
        cyclists: &[NetworkVehicle],
        pedestrians: &[NetworkPedestrian],
        impacts: &[super::NativeImpact],
    ) {
        let car_shape = Footprint::Rectangle {
            length: self.config.vehicle_length,
            width: self.config.vehicle_width,
        };
        let car_height = self.config.vehicle_height;
        self.next_impact_id += impacts.len() as u64;
        let mut still_overlapping = HashSet::new();
        if let Some((ego, others)) = vehicles.split_first() {
            let same_ego = self
                .vehicles
                .first()
                .is_some_and(|previous| previous.id == ego.id);
            if same_ego
                && self.ego_contact.is_none()
                && let Some(hit) = impacts
                    .iter()
                    .find(|h| h.first == ego.id || h.second == ego.id)
            {
                let other = if hit.first == ego.id {
                    hit.second
                } else {
                    hit.first
                };
                let a = hit.first_position;
                let b = hit.second_position;
                self.ego_contact = Some(ActiveContact {
                    id: hit.id,
                    first: EntityId(ego.id),
                    second: EntityId(other),
                    contact_point: Some(Vec3::new(
                        a.x.midpoint(b.x),
                        a.y.midpoint(b.y),
                        a.z.midpoint(b.z),
                    )),
                });
            }
            let overlapping = |pose: Pose3, footprint, other_height| {
                !are_vertically_separated(
                    ego.pose.position.z,
                    car_height,
                    pose.position.z,
                    other_height,
                ) && footprints_overlap(car_shape, ego.pose, footprint, pose)
            };
            let cars = others
                .iter()
                .chain(cyclists)
                .filter(|other| {
                    let (pose, shape, height) = body(other, self.config);
                    overlapping(pose, shape, height)
                })
                .map(|other| (other.id, other.pose.position, true));
            let pedestrians = pedestrians
                .iter()
                .filter(|other| overlapping(other.pose, other.footprint(), other.height()))
                .map(|other| (other.id, other.pose.position, true));
            let hazards = self
                .hazards
                .iter()
                .filter(|hazard| {
                    hazard.kind.locks_external_ego()
                        && hazard.overlaps(ego.pose, car_shape, car_height)
                })
                .map(|hazard| (hazard.id, hazard.pose.position, self.ego_external_physics));
            for (other_id, point, can_trigger) in cars.chain(pedestrians).chain(hazards) {
                if same_ego && self.cleared_contact_ids.contains(&other_id) {
                    still_overlapping.insert(other_id);
                } else if can_trigger && self.ego_contact.is_none() {
                    let a = ego.pose.position;
                    let id = ContactId(self.next_impact_id);
                    self.next_impact_id += 1;
                    self.ego_contact = Some(ActiveContact {
                        id,
                        first: EntityId(ego.id),
                        second: EntityId(other_id),
                        contact_point: Some(Vec3::new(
                            a.x.midpoint(point.x),
                            a.y.midpoint(point.y),
                            a.z.midpoint(point.z),
                        )),
                    });
                }
            }
        }
        self.cleared_contact_ids = still_overlapping;
    }

    fn right_turn_on_red_permitted(
        &self,
        vehicle: &NetworkVehicle,
        lane: &DirectedLane,
        signals: &JunctionSignalController,
        occupants: &LaneOccupants,
        pedestrians: &[NetworkPedestrian],
        rtor: RtorThresholds,
    ) -> bool {
        let Some((id, group)) = lane.signal_junction_id.zip(lane.signal_group) else {
            return false;
        };
        if !lane.right_turn_only || !signals.allows_right_turn_on_red(id) {
            return false;
        }
        if signals.lane_color(id, group, lane.approach_direction, lane.left_turn_only)
            != SignalColor::Red
        {
            return false;
        }
        // Require slowing near the stop line before checking cross-traffic and pedestrians.
        if self.signal_stop(lane, vehicle.dimensions(self.config).0) - vehicle.s_along_lane > 1.5
            || vehicle.speed > rtor.max_stop_speed_mps
        {
            return false;
        }
        let ped_range = CROSS_LANE_RANGE_M.max(
            rtor.min_ped_gap_m
                + vehicle.dimensions(self.config).0 * 0.5
                + NetworkPedestrian::RADIUS
                + super::pedestrians::CROSS_LANE_MARGIN_M
                + 0.5,
        );
        if self
            .pedestrian_yield_distance_within(vehicle, pedestrians, ped_range, None)
            .0
            <= rtor.min_ped_gap_m
        {
            return false;
        }
        let mut successors =
            self.network
                .usable_successors(lane, vehicle.is_cyclist(), vehicle.approach);
        let Some(first) = successors.next() else {
            return false;
        };
        std::iter::once(first).chain(successors).all(|next| {
            self.junction_route_open(next, occupants)
                && self
                    .network
                    .conflict_graph
                    .lane_conflicts(next)
                    .iter()
                    .all(|zone| {
                        let lo = zone.other_s_enter - rtor.cross_traffic_lookback_m;
                        let hi = zone.other_s_exit;
                        let conflict_occupied = occupants[zone.other_lane]
                            .iter()
                            .any(|&(other_id, s, _)| other_id != vehicle.id && s >= lo && s <= hi);
                        let upstream_occupied = lo < 0.0
                            && self.network.driving_lanes[zone.other_lane]
                                .predecessors
                                .iter()
                                .any(|&pred| {
                                    let pred_len = self.network.driving_lanes[pred].length;
                                    occupants[pred].iter().any(|&(other_id, s, _)| {
                                        other_id != vehicle.id && pred_len - s <= -lo
                                    })
                                });
                        !conflict_occupied && !upstream_occupied
                    })
        })
    }

    fn in_rtor_junction_turn(
        &self,
        lane: &DirectedLane,
        signals: &JunctionSignalController,
    ) -> bool {
        if !lane.is_junction_lane || lane.predecessors.is_empty() {
            return false;
        }
        lane.predecessors.iter().all(|&pred_idx| {
            let mut current = &self.network.driving_lanes[pred_idx];
            for _ in 0..4 {
                if !current.is_junction_lane {
                    break;
                }
                let [prev] = current.predecessors.as_slice() else {
                    return false;
                };
                current = &self.network.driving_lanes[*prev];
            }
            current.right_turn_only
                && current
                    .signal_junction_id
                    .zip(current.signal_group)
                    .is_some_and(|(id, group)| {
                        signals.allows_right_turn_on_red(id)
                            && signals.lane_color(
                                id,
                                group,
                                current.approach_direction,
                                current.left_turn_only,
                            ) == SignalColor::Red
                    })
        })
    }

    fn junction_route_open(&self, entrance: usize, occupants: &LaneOccupants) -> bool {
        if !self.network.driving_lanes[entrance].is_junction_lane {
            return true;
        }
        let mut pending = vec![entrance];
        let mut visited = BTreeSet::new();
        while let Some(index) = pending.pop() {
            if !visited.insert(index) {
                continue;
            }
            let lane = &self.network.driving_lanes[index];
            if lane.is_junction_lane {
                if lane.successors.is_empty() {
                    return true;
                }
                pending.extend(lane.successors.iter().copied());
            } else if !occupants[index].iter().any(|&(_, station, speed)| {
                station < self.config.vehicle_length + 2.5 && speed < 0.35
            }) {
                return true;
            }
        }
        false
    }

    // Build a feasible initial stream even when a spawn point lies immediately
    // upstream of a conflict or a slower road user. Explicit cruise starts
    // deliberately bypass this initialization for controlled experiments.
    fn native_entry_speed(
        &self,
        car: &NetworkVehicle,
        mut speed: f64,
        occupied: &LaneOccupants,
    ) -> f64 {
        let lane = &self.network.driving_lanes[car.lane_index];
        let params = driver_parameters(self.traffic_model_params, car.driver_profile);
        let friction = self.effective_friction_at(car.pose.position);
        let mut stop = self.conflict_stop_distance(car, occupied, false);
        let line = self.signal_stop(lane, car.dimensions(self.config).0);
        if red_or_yellow(lane, &self.signals) && line >= car.s_along_lane {
            stop = stop.min(line - car.s_along_lane);
        }
        if stop.is_finite() {
            speed = speed.min((2.0 * stop * params.comfort_decel * friction).sqrt());
        }
        let lanes = std::iter::once((lane.index, -car.s_along_lane)).chain(
            lane.successors
                .iter()
                .map(|&i| (i, lane.length - car.s_along_lane)),
        );
        for (index, offset) in lanes {
            for &(id, s, v) in &occupied[index] {
                if id == car.id || s + offset <= 0.0 || s + offset > 50.0 {
                    continue;
                }
                let length = self
                    .vehicle_by_id(id)
                    .map_or(self.config.vehicle_length, |v| v.dimensions(self.config).0);
                let gap = s + offset - 0.5 * (length + self.config.vehicle_length);
                speed = speed.min(
                    (2. * params.comfort_decel * friction * (gap - params.min_gap_m).max(0.)
                        + v * v)
                        .sqrt(),
                );
            }
        }
        speed
    }

    fn conflict_stop_distance(
        &self,
        vehicle: &NetworkVehicle,
        occupants: &LaneOccupants,
        recovering: bool,
    ) -> f64 {
        let lane = &self.network.driving_lanes[vehicle.lane_index];
        let mut distance = self.lane_conflict_distance(
            vehicle,
            lane.index,
            vehicle.s_along_lane,
            occupants,
            recovering,
        );
        let remaining = lane.length - vehicle.s_along_lane;
        if let [next] = lane.successors.as_slice()
            && remaining < CROSS_LANE_RANGE_M
        {
            distance = distance.min(
                remaining + self.lane_conflict_distance(vehicle, *next, 0.0, occupants, recovering),
            );
        }
        distance.max(0.0)
    }

    fn lane_conflict_distance(
        &self,
        vehicle: &NetworkVehicle,
        lane_index: usize,
        station: f64,
        occupants: &LaneOccupants,
        recovering: bool,
    ) -> f64 {
        let mut distance = f64::INFINITY;
        for zone in self.network.lane_conflicts(lane_index) {
            if zone.my_s_enter - station > CROSS_LANE_RANGE_M {
                break;
            }
            if station > zone.my_s_exit {
                continue;
            }
            let stop = zone.my_s_enter - CONFLICT_STOP_MARGIN;
            let inside = vehicle.lane_index == lane_index && station > stop;
            let lane = &self.network.driving_lanes[lane_index];
            let other_lane = &self.network.driving_lanes[zone.other_lane];
            // The nearest approach must go before a car farther back in the
            // competing queue. Otherwise arrival order can cycle across lanes.
            let merging = shared_exit(lane, other_lane, zone);
            let approach = |distance: f64| if merging { distance.max(0.0) } else { 0.0 };
            let priority = (
                !inside,
                self.rules_for(vehicle.is_cyclist())[lane_index]
                    .must_yield(zone.my_s_enter, zone.my_s_exit),
                !self.network.driving_lanes[vehicle.lane_index].is_junction_lane,
                approach(stop - station),
                vehicle.id,
            );
            let other_stop = zone.other_s_enter - CONFLICT_STOP_MARGIN;
            if occupants[zone.other_lane].iter().any(|&(id, s, speed)| {
                if id == vehicle.id
                    || s < zone.other_s_enter - CROSS_LANE_RANGE_M
                    || s > zone.other_s_exit
                    || (recovering && speed < 0.15)
                {
                    return false;
                }
                let other_priority = (
                    s <= other_stop,
                    self.participant_yields(
                        id,
                        zone.other_lane,
                        zone.other_s_enter,
                        zone.other_s_exit,
                    ),
                    !other_lane.is_junction_lane,
                    approach(other_stop - s),
                    id,
                );
                if other_priority >= priority {
                    return false;
                }
                if zone.kind != ConflictKind::Merging {
                    return true;
                }
                // Only the current lane has merge leaders in the following model.
                // Keep conflict checks for a prospective target or successor.
                if vehicle.lane_index == lane_index
                    && merged_headway(lane, station, other_lane, s, zone).is_some()
                {
                    return false;
                }
                // A long merge can remain occupied far downstream.
                let nearby = |pose: Pose3| {
                    let dx = pose.position.x - vehicle.pose.position.x;
                    let dy = pose.position.y - vehicle.pose.position.y;
                    dx.hypot(dy) <= CROSS_LANE_RANGE_M + 0.5 * speed
                };
                if self.traffic_model() == TrafficModelPreset::MovaraNative && !vehicle.is_cyclist()
                {
                    self.network
                        .sample_lane_pose(zone.other_lane, s)
                        .is_ok_and(nearby)
                } else {
                    self.vehicle_by_id(id)
                        .is_none_or(|other| nearby(other.pose))
                }
            }) {
                distance = distance.min(stop - station);
            }
        }
        distance
    }
}

fn update_vehicle_motion(
    vehicle: &mut NetworkVehicle,
    original: &NetworkVehicle,
    dt: f64,
    clipped: bool,
    limited: bool,
) {
    let before = super::lane_velocity(original.pose, original.speed);
    if let Some(step) = &mut vehicle.longitudinal_step {
        step.swept_clipped = clipped;
    }
    let after = super::lane_velocity(vehicle.pose, vehicle.speed);
    vehicle.realized_acceleration = Vec3::new(
        (after.x - before.x) / dt,
        (after.y - before.y) / dt,
        (after.z - before.z) / dt,
    );
    let acceleration = (vehicle.speed - original.speed) / dt;
    vehicle.positive_accel = acceleration.max(0.0);
    vehicle.stopped_s = if vehicle.speed < 0.15 {
        (original.stopped_s + dt).min(60.0)
    } else {
        0.0
    };
    vehicle.brake_light = clipped
        || vehicle.brake_fraction > 0.0
        || acceleration < -0.5
        || (limited && vehicle.speed < 0.35 && vehicle.speed <= original.speed);
}

fn lookahead_turn(network: &RoadNetwork, vehicle: &NetworkVehicle) -> Result<f64, CoreError> {
    let lead_time = match vehicle.driver_profile.style {
        DriverStyle::Cautious => 2.8,
        DriverStyle::Aggressive => 1.6,
        DriverStyle::Standard | DriverStyle::SlowReaction => 2.2,
    };
    let mut distance = (vehicle.speed * lead_time).clamp(20.0, 38.0);
    let (mut index, mut station) = (vehicle.lane_index, vehicle.s_along_lane);
    let is_cyclist = vehicle.is_cyclist();
    let heading = if is_cyclist {
        network.sample_lane_pose(index, station)?.yaw
    } else {
        vehicle.pose.yaw
    };
    let mut approach = vehicle.approach;
    for _ in 0..network.driving_lanes.len() {
        let lane = &network.driving_lanes[index];
        let remaining = lane.length - station;
        let ahead = network.sample_lane_pose(index, (station + distance).min(lane.length))?;
        let turn = normalize_angle(ahead.yaw - heading);
        let successors = network.usable_successors(lane, is_cyclist, approach);
        if turn.abs() > TURN_SIGNAL_ANGLE
            || remaining > distance
            || successors.clone().next().is_none()
        {
            return Ok(turn);
        }
        distance -= remaining;
        if let Some(next) = vehicle
            .planned_successor
            .filter(|next| successors.clone().any(|candidate| candidate == *next))
            .or_else(|| {
                (successors.clone().count() == 1)
                    .then(|| successors.clone().next())
                    .flatten()
            })
        {
            // Sample enough of the bend to recognize it at the approach horizon.
            let probe =
                network.sample_lane_pose(next, 5.0_f64.min(network.driving_lanes[next].length))?;
            let turn = normalize_angle(probe.yaw - heading);
            if turn.abs() > TURN_SIGNAL_ANGLE {
                return Ok(turn);
            }
            approach = network.next_approach(approach, index, next);
            (index, station) = (next, 0.0);
            continue;
        }
        // At an unresolved fork, signal only a direction shared by all choices.
        let (mut least, mut greatest) = (f64::INFINITY, f64::NEG_INFINITY);
        for next in successors {
            let probe = network.sample_lane_pose(
                next,
                distance.max(5.0).min(network.driving_lanes[next].length),
            )?;
            let turn = normalize_angle(probe.yaw - heading);
            least = least.min(turn);
            greatest = greatest.max(turn);
        }
        return Ok(if least > TURN_SIGNAL_ANGLE {
            least
        } else if greatest < -TURN_SIGNAL_ANGLE {
            greatest
        } else {
            0.0
        });
    }
    Ok(0.0)
}

fn body(vehicle: &NetworkVehicle, config: TrafficFlowConfig) -> (Pose3, Footprint, f64) {
    let (length, width, height) = vehicle.dimensions(config);
    (vehicle.pose, Footprint::Rectangle { length, width }, height)
}

pub(super) fn spawn_is_clear<'a>(
    config: TrafficFlowConfig,
    vehicle: &NetworkVehicle,
    mut others: impl Iterator<Item = &'a NetworkVehicle>,
) -> bool {
    let expanded = |car: &NetworkVehicle| {
        let (length, width, height) = car.dimensions(config);
        (
            Footprint::Rectangle {
                length: length + 0.6,
                width: width + 0.2,
            },
            height,
        )
    };
    let (footprint, height) = expanded(vehicle);
    others.all(|other| {
        let (other_shape, other_height) = expanded(other);
        are_vertically_separated(
            vehicle.pose.position.z,
            height,
            other.pose.position.z,
            other_height,
        ) || !footprints_overlap(footprint, vehicle.pose, other_shape, other.pose)
    })
}

pub(super) fn validate_heterogeneity(heterogeneity: f64) -> Result<(), CoreError> {
    ensure_finite("heterogeneity", heterogeneity)?;
    if !(0.0..=1.0).contains(&heterogeneity) {
        return Err(parameter_error("heterogeneity", "must be in [0, 1]"));
    }
    Ok(())
}

pub(super) fn spawn_vehicle(
    network: &RoadNetwork,
    curve_limits: &[Vec<f64>],
    lane_signs: &[super::signs::LaneSigns],
    config: TrafficFlowConfig,
    id: u64,
    lane_index: usize,
    s: f64,
) -> Result<NetworkVehicle, CoreError> {
    let pose = network.sample_lane_pose(lane_index, s)?;
    let driver_profile = sample_driver_profile(id, config.heterogeneity);
    let lane = &network.driving_lanes[lane_index];
    let speed = lane_signs[lane_index]
        .limit_at(lane, s)
        .min(config.cruise_speed_mps * driver_profile.speed_scale)
        .min(lane_signs[lane_index].speed(
            lane,
            s,
            config.traffic_model.default_params().comfort_decel,
        ))
        .min(curve_approach_speed(
            lane,
            &curve_limits[lane_index],
            s,
            0.0,
        ));
    Ok(NetworkVehicle {
        id,
        kind: EntityKind::BackgroundVehicle,
        lane_index,
        s_along_lane: s,
        speed,
        pose,
        driver_profile,
        lane_change: None,
        lane_change_cooldown_s: 0.0,
        stopped_s: 0.0,
        stop_hold: None,
        departure_delay_s: None,
        planned_successor: None,
        approach: None,
        perceived_accel_timer: driver_profile.reaction_delay_s,
        held_accel: 0.0,
        positive_accel: 0.0,
        lc2013: Default::default(),
        brake_fraction: 0.0,
        accident: None,
        realized_acceleration: Vec3::ZERO,
        longitudinal_step: None,
        tm: None,
        yielding_time: 0.0,
        brake_light: false,
        left_blinker: false,
        right_blinker: false,
    })
}
