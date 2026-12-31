use super::*;

/// Behaviour of autonomous walkers. Explicit scenario instructions take precedence.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WalkingPolicy {
    /// Upper bound for extra time spent at a plaza turnaround.
    #[serde(default)]
    pub plaza_pause_s: f64,
    pub hurry_fraction: f64,
    pub walk_speed_mps: f64,
    pub run_speed_mps: f64,
}

impl Default for WalkingPolicy {
    fn default() -> Self {
        Self {
            plaza_pause_s: 0.,
            hurry_fraction: 1.,
            walk_speed_mps: 1.325,
            run_speed_mps: 3.05,
        }
    }
}

impl WalkingPolicy {
    pub fn validate(&self) -> Result<(), CoreError> {
        for (field, value, lo, hi) in [
            ("plaza_pause_s", self.plaza_pause_s, 0., 60.),
            ("hurry_fraction", self.hurry_fraction, 0., 1.),
            ("walk_speed_mps", self.walk_speed_mps, 0.6, 1.9),
            ("run_speed_mps", self.run_speed_mps, 2.1, 5.),
        ] {
            if !(lo..=hi).contains(&value) {
                return Err(CoreError::InvalidParameter {
                    field: field.into(),
                    reason: format!("expected {lo} to {hi}"),
                });
            }
        }
        Ok(())
    }
}

impl World {
    pub fn walking_policy(&self) -> WalkingPolicy {
        self.config.walking_policy
    }
    pub fn set_walking_policy(&mut self, policy: WalkingPolicy) -> Result<(), CoreError> {
        policy.validate()?;
        let ratio = policy.walk_speed_mps / self.config.walking_policy.walk_speed_mps;
        for person in &mut self.pedestrians.walkers {
            person.walk.pace *= ratio;
        }
        self.config.walking_policy = policy;
        Ok(())
    }
}

/// Traffic population, vehicle dimensions and behavior for a simulation world.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorldConfig {
    /// Desired total number of background vehicles kept active in the network.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub target_vehicle_count: usize,
    /// Vary the dimensions of generated vehicles, leaving explicit placements unchanged.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub urban_fleet: bool,
    /// Minimum longitudinal clearance required before spawning a new vehicle at an entry lane (m).
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub min_spawn_clearance_m: f64,
    /// Nominal cruise speed for spawned vehicles (m/s).
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub cruise_speed_mps: f64,
    /// Vehicle bounding length (m) and width (m).
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub vehicle_length: f64,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub vehicle_width: f64,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub vehicle_height: f64,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub traffic_model: TrafficModelPreset,
    /// Strength of per-driver variation in `[0, 1]`.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub heterogeneity: f64,
    /// Extra wait after a stopped leader starts at a signal. None follows driver style.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub queue_reaction_s: Option<f64>,
    /// Explicit cyclist population; the default derives it from suitable roads.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub target_cyclist_count: Option<usize>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub cycling_policy: CyclingPolicy,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub pedestrian_model: PedestrianModel,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub target_pedestrian_count: Option<usize>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub walking_policy: WalkingPolicy,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub plaza_pedestrians: usize,
    /// Spread walkers across sidewalks and let them choose whether to cross.
    /// By default scenarios start near crossings and take the first one.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub ambient_pedestrians: bool,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub native_driver: NativeDriverConfig,
}

impl WorldConfig {
    pub fn validate(&self) -> Result<(), CoreError> {
        for (field, value) in [
            ("min_spawn_clearance_m", self.min_spawn_clearance_m),
            ("cruise_speed_mps", self.cruise_speed_mps),
            ("vehicle_length", self.vehicle_length),
            ("vehicle_width", self.vehicle_width),
            ("vehicle_height", self.vehicle_height),
        ] {
            positive_parameter(field, value)?;
        }
        if self
            .queue_reaction_s
            .is_some_and(|s| !(0.0..=5.0).contains(&s))
        {
            return Err(CoreError::InvalidParameter {
                field: "queue_reaction_s".into(),
                reason: "Choose a queue reaction time from 0 to 5 seconds".into(),
            });
        }
        self.walking_policy.validate()?;
        self.cycling_policy.validate()?;
        if self.target_cyclist_count.is_some_and(|n| n > 300) {
            return Err(map_error("Choose at most 300 cyclists"));
        }
        if self.plaza_pedestrians > 120 {
            return Err(map_error("Choose at most 120 plaza pedestrians"));
        }
        self.native_driver.validate()?;
        validate_heterogeneity(self.heterogeneity)
    }
}

impl Default for WorldConfig {
    fn default() -> Self {
        Self {
            target_vehicle_count: 24,
            urban_fleet: false,
            min_spawn_clearance_m: 14.0,
            cruise_speed_mps: 11.0,
            vehicle_length: 4.4,
            vehicle_width: 1.9,
            vehicle_height: 1.5,
            traffic_model: TrafficModelPreset::default(),
            heterogeneity: 0.35,
            queue_reaction_s: None,
            target_cyclist_count: None,
            cycling_policy: CyclingPolicy::default(),
            pedestrian_model: PedestrianModel::default(),
            target_pedestrian_count: None,
            walking_policy: WalkingPolicy::default(),
            plaza_pedestrians: 0,
            ambient_pedestrians: false,
            native_driver: NativeDriverConfig::default(),
        }
    }
}

/// A signalled lateral maneuver. Progress is zero during the indication lead time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LaneChange {
    pub source_lane: usize,
    pub target_lane: usize,
    pub progress: f64,
    pub duration_s: f64,
    pub(in crate::simulation) signal_lead_s: f64,
    // Fixed for the whole manoeuvre, including accelerated and clipped steps.
    #[serde(default)]
    pub(in crate::simulation) sweep_m: f64,
    // Reserve the latter part of a tight shift for unwinding the steering.
    #[serde(default)]
    pub(in crate::simulation) steering_bias: f64,
}

/// Nearest virtual stopping point considered at the start of a tick.
/// Its presence alone does not imply that the vehicle had to slow down.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Signal,
    PassengerStop,
    JunctionQueue,
    SharedLane,
    BlockedExit,
    MergeCourtesy,
    DepartureDelay,
    Pedestrian,
    Conflict,
    Hazard,
    Sign,
    LaneChange,
    ExternalEgo,
}

/// One local policy proposal. Acceleration expires after one tick. A supplied
/// outgoing lane stays selected until the vehicle enters it or the model changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AgentAction {
    pub vehicle_id: u64,
    pub acceleration_mps2: f64,
    pub next_lane_index: Option<usize>,
}

/// Longitudinal decisions for the last automatic step. Speeds are in m/s.
/// Compare with [`Vehicle::speed`] for the executed result.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LongitudinalStep {
    pub native_driver: Option<NativeDriverStep>,
    /// Unconstrained proposal, before road, driver and safety limits.
    pub agent_action: Option<AgentAction>,
    pub start_speed: f64,
    pub leader_id: Option<u64>,
    pub leader_gap_m: Option<f64>,
    pub stop_reason: Option<StopReason>,
    /// Observed entity imposing the nearest stop constraint, when identifiable.
    pub stop_id: Option<u64>,
    pub stop_distance_m: Option<f64>,
    /// Model proposal for real leaders, before virtual stop constraints.
    pub following_speed: f64,
    /// Proposal including virtual stop constraints, before reaction delays.
    pub nominal_speed: f64,
    /// Speed used to request travel after driver and road constraints.
    pub requested_speed: f64,
    pub emergency_braking: bool,
    /// Travel shortened by a leader or stop line before path traversal.
    pub travel_limited: bool,
    pub swept_clipped: bool,
    /// Longitudinal travel before geometric constraints, in metres.
    pub requested_travel_m: f64,
    /// Reductions at the stop or leader bound, lane transitions and final sweep.
    pub travel_limited_m: f64,
    pub path_limited_m: f64,
    pub swept_clipped_m: f64,
}

/// Lightweight deterministic road-following vehicle managed by [`World`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vehicle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle_model: Option<crate::VehicleModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headsign: Option<crate::Headsign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doors: Option<crate::DoorState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vehicle_body: Option<crate::VehicleBody>,
    pub(super) curb_remaining: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) rider: Option<super::riding::Rider>,
    #[serde(default)]
    pub planned: Option<usize>,
    pub id: u64,
    #[serde(default = "background_vehicle_kind")]
    pub kind: EntityKind,
    pub lane_index: usize,
    pub s_along_lane: f64,
    pub speed: f64,
    #[serde(default)]
    pub steering_angle: f64,
    /// Travel direction at the axle midpoint during automatic driving.
    #[serde(skip)]
    pub(super) course: Option<f64>,
    pub pose: Pose3,
    #[serde(default)]
    pub driver_profile: DriverProfile,
    #[serde(default)]
    pub lane_change: Option<LaneChange>,
    #[serde(default)]
    pub lane_change_cooldown_s: f64,
    #[serde(default, skip_serializing)]
    /// Consecutive simulation seconds below 0.15 m/s.
    pub stopped_s: f64,
    /// Equivalent queue time including slow progress between stops.
    #[serde(skip)]
    pub(super) queue_time_s: f64,
    #[serde(default, skip_serializing)]
    pub(super) stop_hold: Option<(usize, f64)>,
    #[serde(default, skip_serializing)]
    pub(super) departure_delay_s: Option<f64>,
    #[serde(default, skip_serializing)]
    pub(super) planned_successor: Option<usize>,
    #[serde(default, skip_serializing)]
    pub(super) junction_grant: Option<usize>,
    #[serde(skip)]
    pub(super) lateral: Option<lateral::Excursion>,
    #[serde(default, skip_serializing)]
    pub(super) request_since: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) approach: Option<usize>,
    #[serde(default)]
    pub(super) perceived_accel_timer: f64,
    #[serde(default)]
    pub(super) held_accel: f64,
    #[serde(default)]
    pub(super) positive_accel: f64,
    #[serde(skip)]
    pub(super) lc2013: lane_change::LaneChangeMemory,
    #[serde(skip)]
    pub(super) brake_fraction: f64,
    #[serde(skip)]
    pub(super) accident: Option<(crate::entity::ContactId, u64)>,
    /// World-frame velocity change after all movement limits, averaged over the last tick.
    #[serde(skip)]
    pub(super) realized_acceleration: Vec3,
    #[serde(skip)]
    pub longitudinal_step: Option<LongitudinalStep>,
    #[serde(skip)]
    pub(super) carla_tm: Option<Box<carla_driver::Driver>>,
    #[serde(skip)]
    pub(super) trip: Option<std::sync::Arc<MotorTrip>>,
    #[serde(default, skip_serializing)]
    pub(super) yielding_time: f64,
    #[serde(skip)]
    pub(super) clearance_from: Option<u64>,
    #[serde(default)]
    pub brake_light: bool,
    #[serde(default)]
    pub left_blinker: bool,
    #[serde(default)]
    pub right_blinker: bool,
}

pub(super) fn lane_velocity(pose: Pose3, speed: f64) -> Vec3 {
    let (sin, cos) = pose.yaw.sin_cos();
    // Motor traffic advances in horizontal arc length, pedestrians in 3D.
    Vec3::new(speed * cos, speed * sin, -speed * pose.pitch.tan())
}

pub(super) fn walking_velocity(pose: Pose3, speed: f64) -> Vec3 {
    let (sin, cos) = pose.yaw.sin_cos();
    let (slope, horizontal) = pose.pitch.sin_cos();
    Vec3::new(
        speed * horizontal * cos,
        speed * horizontal * sin,
        -speed * slope,
    )
}

fn background_vehicle_kind() -> EntityKind {
    EntityKind::BackgroundVehicle
}

/// A pedestrian walking a sidewalk or traversing a marked crosswalk.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pedestrian {
    #[serde(default)]
    pub planned: Option<usize>,
    #[serde(skip)]
    pub(super) accident: Option<crate::entity::ContactId>,
    pub id: u64,
    pub pose: Pose3,
    pub speed: f64,
    pub behavior: PedestrianBehaviorState,
    pub running: bool,
    pub sidewalk_index: usize,
    pub s_along_path: f64,
    pub direction: f64,
    #[serde(skip)]
    pub(super) sudden_cross: Option<pedestrians::SuddenCrossing>,
    #[serde(skip)]
    pub(super) cyclist: bool,
    #[serde(skip)]
    pub(super) walk: walking::Walker,
}

/// Step statistics reported by [`World::step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrafficStepStats {
    pub active_count: usize,
    pub spawned_count: usize,
    pub despawned_count: usize,
}
