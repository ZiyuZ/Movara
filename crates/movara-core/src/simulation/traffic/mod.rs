//! Vehicle spawning, longitudinal traffic stepping, and swept collision filtering.
mod admission;
mod clearance;
#[cfg(test)]
mod countdown_tests;
mod decision;
mod following;
mod preview;
mod signal_approach;
pub(super) use signal_approach::red_or_yellow;
mod diverge;
pub(super) mod longitudinal;
mod motion;
mod planning;
mod priority;
mod reference;
mod safety;
mod shared;
mod spawn;
mod step;
mod taper;
mod turns;

use clearance::Exit;
use decision::{Decision, DecisionInputs};
use safety::SweptObbSafetyFilter;
pub(super) use spawn::{spawn_is_clear, spawn_vehicle, validate_heterogeneity};
use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::contact::{ActiveContact, footprints_overlap};
use crate::entity::{ContactId, EntityId, EntityKind, Footprint, PedestrianBehaviorState};
use crate::environment::RoadHazard;
use crate::error::{CoreError, ensure_finite};
use crate::math::{DeterministicRng, Pose3, Vec3, normalize_angle};
use crate::network::conflict_graph::{ConflictKind, ConflictZone};
use crate::network::geometry::TURN_MIN_ANGLE_RAD as TURN_SIGNAL_ANGLE;
use crate::road_layout::parameter_error;
use crate::signal::SignalColor;
use crate::signal::{
    JunctionDemand, JunctionSignalController, PhasingScheme, SignalControllerConfig,
};
use crate::simulation::models::sumo::Leader;
use crate::simulation::models::{DriverProfile, DriverStyle, TrafficModelPreset};

use super::cyclists;
use super::geometry::{CURVE_LOOKAHEAD_M, blend_point, curve_approach_speed};
use super::lane_change::{COOLDOWN_S, Neighbors, driver_parameters};
use super::{
    CROSS_LANE_RANGE_M, DirectedLane, Pedestrian, RoadNetwork, TrafficStepStats, Vehicle, World,
    WorldConfig, are_vertically_separated,
};
use super::{StopReason, impacts::DrivenPath, native::LaneScratch};

/// Workers never mutate shared traffic state. Collect errors in actor order.
fn update_independently<T: Send, S: Default>(
    jobs: &mut [T],
    update: impl Fn(&mut S, &mut T) -> Result<(), CoreError> + Sync + Send,
) -> Result<(), CoreError> {
    #[cfg(not(target_arch = "wasm32"))]
    if jobs.len() >= 16 {
        use rayon::prelude::*;
        // map_init creates scratch for each split, not just for each worker.
        // Bound that cost on large networks while retaining work stealing.
        let chunk = jobs.len().div_ceil(4 * rayon::current_num_threads()).max(4);
        return jobs
            .par_iter_mut()
            .with_min_len(chunk)
            .map_init(S::default, update)
            .find_first(|r| r.is_err())
            .unwrap_or(Ok(()));
    }
    let mut local = S::default();
    jobs.iter_mut().try_for_each(|job| update(&mut local, job))
}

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
pub(super) const SAFETY_MARGIN_M: f64 = 0.15;
pub(super) const MAX_ACCEL_JERK: f64 = 2.4;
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

pub(super) type Occupant = (u64, f64, f64);
pub(super) type LaneOccupants = [Vec<Occupant>];

/// Drivers sample the step-start world before longitudinal motion begins.
struct LanePlan {
    planned: Vec<Vehicle>,
    occupants: Vec<Vec<Occupant>>,
    jobs: Vec<DriverJob>,
}

struct DriverJob {
    index: usize,
    driver: super::native::Driver,
    decision: Option<Decision>,
}

/// Candidate positions and route draws remain private to the step until contacts
/// and open-boundary traffic have been resolved.
struct ProposedMotion {
    vehicles: Vec<Vehicle>,
    cyclists: Vec<Vehicle>,
    occupants: Vec<Vec<Occupant>>,
    drivers: BTreeMap<u64, super::native::Driver>,
    paths: BTreeMap<u64, DrivenPath>,
    leaving: HashSet<u64>,
    trip_events: Vec<super::TripEvent>,
    signal_passages: Vec<super::SignalPassage>,
    despawned_count: usize,
    rng: DeterministicRng,
    cyclist_rng: DeterministicRng,
}

fn occupy(network: &RoadNetwork, occupants: &mut LaneOccupants, vehicle: &Vehicle) {
    if vehicle.on_path() {
        return;
    }
    let occupant = (vehicle.id, vehicle.s_along_lane, vehicle.speed);
    occupants[vehicle.lane_index].push(occupant);
    if let Some(change) = vehicle.lane_change.filter(|_| vehicle.accident.is_none()) {
        occupants[change.target_lane].push((
            vehicle.id,
            change.target_station(network, vehicle.s_along_lane),
            vehicle.speed,
        ));
    }
}

fn vacate(occupants: &mut LaneOccupants, vehicle: &Vehicle) {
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

const QUEUE_GAP_M: f64 = 9.;

fn stopped_leader(gap: f64, speed: f64) -> bool {
    gap <= QUEUE_GAP_M && speed < 0.15
}

impl Vehicle {
    pub(super) fn occupied_station(&self, network: &RoadNetwork, index: usize) -> Option<f64> {
        if self.on_path() {
            return None;
        }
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
        queue_reaction_s: Option<f64>,
    ) -> bool {
        let reaction = queue_reaction_s.unwrap_or(match self.driver_profile.style {
            DriverStyle::Cautious => 0.6,
            DriverStyle::Standard => 0.4,
            DriverStyle::Aggressive => 0.25,
            DriverStyle::SlowReaction => 0.65,
        });
        if reaction == 0.0 {
            return false;
        }
        // The native braking model can approach standstill asymptotically.
        if red && remaining <= 36.5 && self.speed < 0.001 && gap <= QUEUE_GAP_M {
            self.departure_delay_s = Some(reaction);
        }
        let Some(delay) = self.departure_delay_s else {
            return false;
        };
        if red || stopped_leader(gap, leader_speed) {
            self.departure_delay_s = Some(reaction);
            return true;
        }
        // A roundoff remainder after four 0.1 s steps must not add a fifth.
        self.departure_delay_s = (delay - dt > 1e-9).then_some(delay - dt);
        true
    }
}

fn update_vehicle_motion(
    vehicle: &mut Vehicle,
    original: &Vehicle,
    path: Option<&super::impacts::DrivenPath>,
    world: &World,
    dt: f64,
    clipped: bool,
    limited: bool,
) -> Result<(), CoreError> {
    let length = vehicle.dimensions(world.config).0;
    let wheelbase = vehicle.wheelbase(length);
    if vehicle.is_cyclist() {
        let delta = vehicle.pose.yaw - original.pose.yaw;
        let dx = vehicle.pose.position.x - original.pose.position.x;
        let dy = vehicle.pose.position.y - original.pose.position.y;
        let travelled = dx.hypot(dy);
        if travelled > 1e-5 {
            let curvature = delta.sin().atan2(delta.cos()) / travelled;
            let angle = (length * 0.62 * curvature).atan().clamp(-0.62, 0.62);
            vehicle.steering_angle += (angle - vehicle.steering_angle) * (1. - (-dt / 0.13).exp());
        }
    } else {
        let yaw = if let Some(path) = path {
            path.heading(world.network(), original, vehicle.pose, wheelbase, dt)?
        } else {
            super::steering::rolling_yaw(original.pose, vehicle.pose, wheelbase)
        };
        vehicle.steer_along(yaw, dt);
    }
    let before = original.road_velocity();
    if let Some(step) = &mut vehicle.longitudinal_step {
        step.swept_clipped = clipped;
    }
    let after = vehicle.road_velocity();
    vehicle.realized_acceleration = Vec3::new(
        (after.x - before.x) / dt,
        (after.y - before.y) / dt,
        (after.z - before.z) / dt,
    );
    let acceleration = (vehicle.speed - original.speed) / dt;
    vehicle.positive_accel = acceleration.max(0.0);
    vehicle.stopped_s = if vehicle.speed < 0.15 {
        original.stopped_s + dt
    } else {
        0.0
    };
    // A short roll forward in a stop-and-go queue does not clear the delay.
    // Decay it with progress once travelling above walking speed.
    vehicle.queue_time_s = (original.queue_time_s + dt * (1. - vehicle.speed / 1.5)).clamp(0., 60.);
    vehicle.brake_light = clipped
        || vehicle.brake_fraction > 0.0
        || acceleration < -0.5
        || (limited && vehicle.speed < 0.35 && vehicle.speed <= original.speed);
    Ok(())
}

fn lookahead_turn(network: &RoadNetwork, vehicle: &Vehicle) -> Result<f64, CoreError> {
    let lead_time = match vehicle.driver_profile.style {
        DriverStyle::Cautious => 2.8,
        DriverStyle::Aggressive => 1.6,
        DriverStyle::Standard | DriverStyle::SlowReaction => 2.2,
    };
    let mut distance = (vehicle.speed * lead_time).clamp(20.0, 38.0);
    let lanes = &network.driving_lanes;
    let mut lane = &lanes[vehicle.lane_index];
    let mut remaining = lane.length - vehicle.s_along_lane;
    // The trip cursor advances after motion, so this step may already have
    // crossed a lane boundary. Align the route with the actual current lane.
    let route = vehicle
        .motor_trip()
        .map(|t| t.remaining())
        .unwrap_or_default();
    let mut path = route.iter().skip_while(|&&i| i != lane.index).skip(1);
    let mut tm = vehicle.carla_tm_route();
    let mut approach = vehicle.approach;
    for hop in 0..lanes.len() {
        if !lane.is_junction_lane {
            if remaining > distance {
                break;
            }
            distance -= remaining;
        }
        let mut options = network.usable_successors(lane, vehicle.is_cyclist(), approach);
        let selected = path.next().copied().or_else(|| tm.next());
        let selected = if hop == 0 {
            vehicle.planned_successor.or(selected)
        } else {
            selected
        };
        let next = match selected {
            Some(index) => options.find(|&i| i == index),
            None => options.next().filter(|_| options.next().is_none()),
        };
        let Some(next) = next else {
            // A shared fork has no known intent until the route is chosen.
            break;
        };
        let exit = &lanes[next];
        // Only compare road tangents at the two ends of a movement. A
        // connector can sweep around an island and still lead straight on.
        let fork = !lane.is_junction_lane && lane.successors.len() > 1;
        if !exit.is_junction_lane && (approach.is_some() || fork) {
            let entry = &lanes[approach.unwrap_or(lane.index)];
            let incoming = network.sample_lane_pose(entry.index, entry.length)?;
            let outgoing = network.sample_lane_pose(next, 0.)?;
            return Ok(normalize_angle(outgoing.yaw - incoming.yaw));
        }
        remaining = exit.length;
        approach = network.junction_entry(approach, lane.index, next);
        lane = exit;
    }
    Ok(0.0)
}

fn body(vehicle: &Vehicle, config: WorldConfig) -> (Pose3, Footprint, f64) {
    let (length, width, height) = vehicle.dimensions(config);
    (vehicle.pose, Footprint::Rectangle { length, width }, height)
}
