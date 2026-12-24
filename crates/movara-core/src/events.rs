//! Deterministic scenario triggers and action lifecycles for road network sessions.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::math::DeterministicRng;
use crate::{
    CoreError, DomainEvent, EntityId, EntitySnapshot, EnvironmentState, HazardKind,
    JunctionSignalOverride, JunctionSignalSnapshot, Pose3, Precipitation, SignalColor, SignalGroup,
    SurfacePatch, Vec2, Vec3,
};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenarioEvent {
    pub id: String,
    pub trigger: Trigger,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub edge: TriggerEdge,
    #[serde(default = "default_max_fires")]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub max_fires: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub cooldown_s: f64,
    pub target: TargetSelector,
    pub action: EventAction,
}

fn default_max_fires() -> Option<u32> {
    Some(1)
}
fn ego() -> TargetRole {
    TargetRole::Ego
}
fn station_tolerance() -> f64 {
    3.0
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerEdge {
    #[default]
    Rising,
    Level,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Trigger {
    Manual,
    AtTime {
        time_s: f64,
    },
    AfterDelay {
        delay_s: f64,
    },
    EnterZone {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        shape: ZoneShape,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        z_range: Option<(f64, f64)>,
    },
    LeaveZone {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        shape: ZoneShape,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        z_range: Option<(f64, f64)>,
    },
    ReachRoadStation {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        road_id: String,
        s_m: f64,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        lane_id: Option<i32>,
        #[serde(default = "station_tolerance")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        tolerance_m: f64,
    },
    NearJunction {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        junction_id: u64,
        radius_m: f64,
    },
    SpeedRange {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        min_mps: Option<f64>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        max_mps: Option<f64>,
    },
    StandstillDuration {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        duration_s: f64,
        speed_threshold_mps: f64,
    },
    TraveledDistance {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        distance_m: f64,
    },
    RelativeDistance {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        other: TargetRole,
        max_distance_m: f64,
        #[serde(default)]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        longitudinal_only: bool,
    },
    TimeToCollision {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        other: TargetRole,
        max_ttc_s: f64,
    },
    TimeHeadway {
        #[serde(default = "ego")]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        subject: TargetRole,
        other: TargetRole,
        max_thw_s: f64,
    },
    SignalStateIs {
        junction_id: u64,
        direction: SignalGroup,
        state: SignalColor,
    },
    WeatherMatches {
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        min_precip: Option<f64>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        max_visibility_m: Option<f64>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        min_road_wetness: Option<f64>,
    },
    AfterEvent {
        event_id: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        phase: EventPhase,
        #[serde(default)]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        delay_s: f64,
    },
    AllOf(Vec<Trigger>),
    AnyOf(Vec<Trigger>),
    Not(Box<Trigger>),
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ZoneShape {
    Circle {
        center: Vec2,
        radius_m: f64,
    },
    OrientedRectangle {
        center: Vec2,
        half_extents: Vec2,
        yaw: f64,
    },
    Polygon {
        vertices: Vec<Vec2>,
    },
}

impl ZoneShape {
    pub fn contains(&self, point: Vec2) -> bool {
        match self {
            Self::Circle { center, radius_m } => {
                (point.x - center.x).hypot(point.y - center.y) <= *radius_m
            }
            Self::OrientedRectangle {
                center,
                half_extents,
                yaw,
            } => {
                let (s, c) = yaw.sin_cos();
                let (x, y) = (point.x - center.x, point.y - center.y);
                (x * c + y * s).abs() <= half_extents.x && (y * c - x * s).abs() <= half_extents.y
            }
            Self::Polygon { vertices } => crate::math::polygon_contains(vertices, point),
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventPhase {
    Triggered,
    #[default]
    Completed,
    Skipped,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetSelector {
    pub role: TargetRole,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub filter: TargetFilter,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub resolution: TargetResolution,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetRole {
    Ego,
    LeadVehicle,
    AdjacentVehicle { side: LaneSide },
    RoadsidePedestrianOrCyclist,
    EntityById(EntityId),
    WorldLocation,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaneSide {
    Left,
    Right,
    Either,
}

impl LaneSide {
    pub(crate) fn allows(self, side: Self) -> bool {
        self == Self::Either || self == side
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TargetFilter {
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub min_distance_m: Option<f64>,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub max_distance_m: Option<f64>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub ahead_only: bool,
}

impl TargetFilter {
    pub(crate) fn accepts(&self, ego: Pose3, at: Vec3) -> bool {
        let (forward, _, distance) = relative(ego, at);
        (!self.ahead_only || forward > 0.0)
            && distance >= self.min_distance_m.unwrap_or(0.0)
            && distance <= self.max_distance_m.unwrap_or(f64::INFINITY)
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetResolution {
    #[default]
    ExistingOnly,
    ExistingOrSpawn,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EventAction {
    /// Spawn a controlled crossing at a longitudinal offset from the ego centre.
    CrossFromSide {
        side: LaneSide,
        cyclist: bool,
        ahead_distance_m: f64,
        speed_mps: f64,
    },
    SuddenCross {
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        speed_mps: Option<f64>,
        #[serde(default)]
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        allow_cyclist: bool,
    },
    CutIn {
        side: LaneSide,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        target_speed_mps: Option<f64>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        post_brake_mps2: Option<f64>,
    },
    HardBrake {
        decel_mps2: f64,
        target_speed_mps: f64,
        hold_s: f64,
    },
    SpawnHazard {
        kind: HazardKind,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        ahead_distance_m: Option<f64>,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        pose: Option<Pose3>,
    },
    WeatherTransition {
        target: EnvironmentState,
        transition_s: f64,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        surface_patch: Option<SurfacePatch>,
    },
    SignalOverride {
        junction_id: u64,
        override_mode: JunctionSignalOverride,
        #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
        duration_s: Option<f64>,
    },
}

pub(crate) fn invalid(reason: impl Into<String>) -> CoreError {
    CoreError::InvalidParameter {
        field: "scenario_events".into(),
        reason: reason.into(),
    }
}

fn range(value: f64, lo: f64, hi: f64) -> Result<(), CoreError> {
    if value.is_finite() && (lo..=hi).contains(&value) {
        Ok(())
    } else {
        Err(invalid(format!("{value} must be in [{lo}, {hi}]")))
    }
}

fn nonnegative(value: f64) -> Result<(), CoreError> {
    range(value, 0.0, f64::MAX)
}
fn positive(value: f64) -> Result<(), CoreError> {
    range(value, f64::MIN_POSITIVE, f64::MAX)
}

impl ScenarioEvent {
    fn validate(&self) -> Result<(), CoreError> {
        if self.id.trim().is_empty() {
            return Err(invalid("event ID must be nonempty"));
        }
        nonnegative(self.cooldown_s)?;
        validate_optional_range(
            self.target.filter.min_distance_m,
            self.target.filter.max_distance_m,
        )?;
        self.trigger.validate()?;
        match &self.action {
            EventAction::CrossFromSide {
                ahead_distance_m,
                speed_mps,
                ..
            } => {
                range(*ahead_distance_m, 3., 100.)?;
                range(*speed_mps, 0.1, 5.2)?;
                if self.target.role != TargetRole::WorldLocation {
                    return Err(invalid("Controlled crossing requires a world location"));
                }
            }
            EventAction::SuddenCross { speed_mps, .. } => {
                if let Some(speed) = speed_mps {
                    range(*speed, f64::MIN_POSITIVE, 5.2)?;
                }
            }
            EventAction::CutIn {
                target_speed_mps,
                post_brake_mps2,
                ..
            } => {
                if let Some(speed) = target_speed_mps {
                    nonnegative(*speed)?;
                }
                if let Some(brake) = post_brake_mps2 {
                    positive(*brake)?;
                }
            }
            EventAction::HardBrake {
                decel_mps2,
                target_speed_mps,
                hold_s,
            } => {
                positive(*decel_mps2)?;
                nonnegative(*target_speed_mps)?;
                nonnegative(*hold_s)?;
            }
            EventAction::SpawnHazard {
                ahead_distance_m,
                pose,
                ..
            } => match (ahead_distance_m, pose) {
                (Some(distance), None) => positive(*distance)?,
                (None, Some(pose)) => {
                    pose.validate_finite("scenario_events.pose")?;
                }
                _ => {
                    return Err(invalid(
                        "SpawnHazard requires exactly one of pose and ahead_distance_m",
                    ));
                }
            },
            EventAction::WeatherTransition {
                target,
                transition_s,
                surface_patch,
            } => {
                target.validate()?;
                nonnegative(*transition_s)?;
                if let Some(patch) = surface_patch {
                    patch.validate()?;
                }
            }
            EventAction::SignalOverride { duration_s, .. } => {
                if let Some(duration) = duration_s {
                    positive(*duration)?;
                }
            }
        }
        Ok(())
    }
}

fn validate_optional_range(min: Option<f64>, max: Option<f64>) -> Result<(), CoreError> {
    if let Some(max) = max {
        nonnegative(max)?;
    }
    if let Some(min) = min {
        range(min, 0.0, max.unwrap_or(f64::MAX))?;
    }
    Ok(())
}

impl Trigger {
    fn validate(&self) -> Result<(), CoreError> {
        match self {
            Self::AtTime { time_s } => nonnegative(*time_s),
            Self::AfterDelay { delay_s } | Self::AfterEvent { delay_s, .. } => {
                nonnegative(*delay_s)
            }
            Self::ReachRoadStation {
                s_m, tolerance_m, ..
            } => {
                nonnegative(*s_m)?;
                nonnegative(*tolerance_m)
            }
            Self::EnterZone { shape, z_range, .. } | Self::LeaveZone { shape, z_range, .. } => {
                if let Some((min, max)) = z_range {
                    range(*max, -f64::MAX, f64::MAX)?;
                    range(*min, -f64::MAX, *max)?;
                }
                match shape {
                    ZoneShape::Circle { center, radius_m } => {
                        center.validate_finite("zone.center")?;
                        positive(*radius_m)
                    }
                    ZoneShape::OrientedRectangle {
                        center,
                        half_extents,
                        yaw,
                    } => {
                        center.validate_finite("zone.center")?;
                        positive(half_extents.x)?;
                        positive(half_extents.y)?;
                        range(*yaw, -f64::MAX, f64::MAX)
                    }
                    ZoneShape::Polygon { vertices } => {
                        if vertices.len() < 3 {
                            return Err(invalid("zone polygon requires at least three vertices"));
                        }
                        for vertex in vertices {
                            vertex.validate_finite("zone.vertex")?;
                        }
                        Ok(())
                    }
                }
            }
            Self::NearJunction { radius_m, .. } => nonnegative(*radius_m),
            Self::SpeedRange {
                min_mps, max_mps, ..
            } => validate_optional_range(*min_mps, *max_mps),
            Self::StandstillDuration {
                duration_s,
                speed_threshold_mps,
                ..
            } => {
                nonnegative(*duration_s)?;
                nonnegative(*speed_threshold_mps)
            }
            Self::TraveledDistance { distance_m, .. } => nonnegative(*distance_m),
            Self::RelativeDistance { max_distance_m, .. } => nonnegative(*max_distance_m),
            Self::TimeToCollision { max_ttc_s, .. } => nonnegative(*max_ttc_s),
            Self::TimeHeadway { max_thw_s, .. } => nonnegative(*max_thw_s),
            Self::WeatherMatches {
                min_precip,
                max_visibility_m,
                min_road_wetness,
            } => {
                for value in [min_precip, min_road_wetness].into_iter().flatten() {
                    range(*value, 0.0, 1.0)?;
                }
                if let Some(value) = max_visibility_m {
                    positive(*value)?;
                }
                Ok(())
            }
            Self::AllOf(triggers) | Self::AnyOf(triggers) => {
                for trigger in triggers {
                    trigger.validate()?;
                }
                Ok(())
            }
            Self::Not(trigger) => trigger.validate(),
            Self::Manual | Self::SignalStateIs { .. } => Ok(()),
        }
    }
}

pub(crate) fn relative(pose: Pose3, other: Vec3) -> (f64, f64, f64) {
    let (s, c) = pose.yaw.sin_cos();
    let (x, y, z) = (
        other.x - pose.position.x,
        other.y - pose.position.y,
        other.z - pose.position.z,
    );
    (x * c + y * s, y * c - x * s, x.hypot(y).hypot(z))
}

pub(crate) fn intensity(precip: Precipitation) -> f64 {
    match precip {
        Precipitation::None => 0.0,
        Precipitation::Rain { intensity }
        | Precipitation::Snow { intensity }
        | Precipitation::Sandstorm { intensity } => intensity,
    }
}

pub(crate) fn blend_environment(
    from: EnvironmentState,
    to: EnvironmentState,
    t: f64,
) -> EnvironmentState {
    if t >= 1.0 {
        return to;
    }
    let mix = |a: f64, b: f64| a + (b - a) * t;
    let a = intensity(from.precipitation);
    let b = intensity(to.precipitation);
    let (kind, intensity) = if std::mem::discriminant(&from.precipitation)
        == std::mem::discriminant(&to.precipitation)
    {
        (to.precipitation, mix(a, b))
    } else if a == 0.0 {
        (to.precipitation, b * t)
    } else if b == 0.0 {
        (from.precipitation, a * (1.0 - t))
    } else if t < 0.5 {
        (from.precipitation, a * (1.0 - 2.0 * t))
    } else {
        (to.precipitation, b * (2.0 * t - 1.0))
    };
    let precipitation = match kind {
        Precipitation::None => Precipitation::None,
        Precipitation::Rain { .. } => Precipitation::Rain { intensity },
        Precipitation::Snow { .. } => Precipitation::Snow { intensity },
        Precipitation::Sandstorm { .. } => Precipitation::Sandstorm { intensity },
    };
    EnvironmentState {
        precipitation,
        sun_elevation_deg: mix(from.sun_elevation_deg, to.sun_elevation_deg),
        sun_azimuth_deg: from.sun_azimuth_deg
            + ((to.sun_azimuth_deg - from.sun_azimuth_deg + 180.).rem_euclid(360.) - 180.) * t,
        wind_intensity: mix(from.wind_intensity, to.wind_intensity),
        puddle_cover: mix(from.puddle_cover, to.puddle_cover),
        fog_start_m: mix(from.fog_start_m, to.fog_start_m),
        fog_visibility_m: mix(from.fog_visibility_m, to.fog_visibility_m),
        cloud_cover: mix(from.cloud_cover, to.cloud_cover),
        road_wetness: mix(from.road_wetness, to.road_wetness),
        snow_cover: mix(from.snow_cover, to.snow_cover),
        sand_cover: mix(from.sand_cover, to.sand_cover),
        global_friction_scale: mix(from.global_friction_scale, to.global_friction_scale),
    }
}

use crate::contact::footprints_overlap;
use crate::{
    EntityKind, Footprint, MotionStatus, PedestrianBehaviorState, RoadHazard,
    are_vertically_separated,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaneRelation {
    Same,
    Adjacent(LaneSide),
}

pub(crate) trait EventWorld {
    fn event_entities(&self) -> Vec<EntitySnapshot>;
    fn event_ego(&self) -> Option<EntityId>;
    fn event_signals(&self) -> Vec<JunctionSignalSnapshot>;
    fn event_environment(&self) -> EnvironmentState;
    fn apply_weather(&mut self, state: EnvironmentState, patch: Option<SurfacePatch>);
    fn apply_signal(&mut self, junction: u64, mode: JunctionSignalOverride) -> bool;
    fn lane_relation(&self, ego: EntityId, other: EntityId) -> Option<LaneRelation>;
    fn road_station(&self, id: EntityId) -> Option<(&str, i32, f64)>;
    fn event_junction_distance(&self, id: u64, position: Vec3) -> Option<f64>;
    fn activate_entity(
        &mut self,
        event: &ScenarioEvent,
        candidates: &[EntityId],
        rng: &mut DeterministicRng,
    ) -> Option<(EntityId, bool, ActiveAction)>;
    fn cut_in_progress(&self, id: EntityId) -> bool;
    fn hazard_pose_ahead(&self, distance: f64) -> Option<Pose3>;
    fn event_hazards(&self) -> &[RoadHazard];
    fn insert_event_hazard(&mut self, kind: HazardKind, pose: Pose3) -> bool;

    fn spawn_pose_clear(&self, pose: Pose3, shape: Footprint, height: f64) -> bool {
        self.event_entities().iter().all(|other| {
            are_vertically_separated(pose.position.z, height, other.pose.position.z, other.height)
                || !footprints_overlap(shape, pose, other.footprint, other.pose)
        }) && self
            .event_hazards()
            .iter()
            .all(|hazard| !hazard.overlaps(pose, shape, height))
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct VehicleIntent {
    pub speed: f64,
    pub decel: Option<f64>,
}

#[derive(Debug, Clone)]
pub(crate) enum ActiveAction {
    Instant,
    Crossing(EntityId),
    CutIn {
        id: EntityId,
        speed: Option<f64>,
        brake: Option<f64>,
    },
    Brake {
        id: EntityId,
        intent: VehicleIntent,
        hold: f64,
        release: Option<f64>,
    },
    Weather {
        from: EnvironmentState,
        to: EnvironmentState,
        duration: f64,
    },
    Signal {
        id: u64,
        duration: Option<f64>,
    },
}

impl ActiveAction {
    pub(crate) fn cancel(&self, world: &mut impl EventWorld) {
        if let Self::Signal { id, .. } = *self {
            world.apply_signal(id, JunctionSignalOverride::Auto);
        }
    }

    fn advance(
        &mut self,
        world: &mut impl EventWorld,
        entities: &[EntitySnapshot],
        now: f64,
        dt: f64,
        started: f64,
        intents: &mut BTreeMap<EntityId, VehicleIntent>,
    ) -> bool {
        let entity = |id| {
            entities
                .iter()
                .find(|e| e.id == id && e.motion_status == MotionStatus::Active)
        };
        match self {
            Self::Instant => true,
            Self::Crossing(id) => entity(*id).is_none_or(|e| {
                !matches!(
                    e.pedestrian_behavior,
                    Some(PedestrianBehaviorState::SuddenCross { .. })
                )
            }),
            Self::CutIn { id, speed, brake } => {
                let Some(car) = entity(*id) else {
                    return true;
                };
                if world.cut_in_progress(*id) {
                    if let Some(speed) = speed {
                        intents.insert(
                            *id,
                            VehicleIntent {
                                speed: speed.max(1.5),
                                decel: None,
                            },
                        );
                    }
                    false
                } else if let Some(decel) = *brake {
                    let id = *id;
                    let intent = VehicleIntent {
                        speed: speed.unwrap_or(0.0).min((car.speed - 1.0).max(0.0)),
                        decel: Some(decel),
                    };
                    *self = Self::Brake {
                        id,
                        intent,
                        hold: 0.0,
                        release: None,
                    };
                    intents.insert(id, intent);
                    false
                } else {
                    true
                }
            }
            Self::Brake {
                id,
                intent,
                hold,
                release,
            } => {
                let Some(car) = entity(*id) else { return true };
                if car.speed <= intent.speed + 1e-6 && release.is_none() {
                    *release = Some(now + *hold);
                }
                if release.is_some_and(|until| now + 1e-9 >= until) {
                    return true;
                }
                intents.insert(*id, *intent);
                false
            }
            Self::Weather { from, to, duration } => {
                let fraction = if *duration == 0.0 {
                    1.0
                } else {
                    ((now + dt - started) / *duration).clamp(0.0, 1.0)
                };
                world.apply_weather(blend_environment(*from, *to, fraction), None);
                fraction >= 1.0 - 1e-12
            }
            Self::Signal { id, duration } => {
                if duration.is_none_or(|duration| now + 1e-9 >= started + duration) {
                    if duration.is_some() {
                        world.apply_signal(*id, JunctionSignalOverride::Auto);
                    }
                    true
                } else {
                    false
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ConditionMemory {
    entity: Option<EntityId>,
    inside_seen: bool,
    still_since: Option<f64>,
    station: Option<(EntityId, i32, f64)>,
}

#[derive(Debug, Clone)]
struct Registered {
    event: ScenarioEvent,
    registered: f64,
    previous: bool,
    count: u32,
    last_target: Option<EntityId>,
    last_skip: Option<&'static str>,
    phases: [Option<f64>; 3],
    manual: bool,
    cancelled: bool,
    conditions: Vec<ConditionMemory>,
    running: Option<ActiveAction>,
    rng: DeterministicRng,
}

#[derive(Debug, Clone, Copy)]
struct Travel {
    point: Vec3,
    distance: f64,
}

/// Event registration, deterministic evaluation, and action lifecycle state for one world.
#[derive(Debug, Clone, Default)]
pub struct EventEngine {
    seed: u64,
    events: Vec<Registered>,
    travel: BTreeMap<EntityId, Travel>,
}

fn phase_index(phase: EventPhase) -> usize {
    match phase {
        EventPhase::Triggered => 0,
        EventPhase::Completed => 1,
        EventPhase::Skipped => 2,
    }
}

/// Current controls available to newly connected clients, independent of the step log.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventStatus {
    pub id: String,
    pub phase: RegistrationPhase,
    /// Includes unsuccessful attempts which also consume the repeat budget.
    pub attempts: u32,
    pub last_attempt_s: Option<f64>,
    pub target_id: Option<EntityId>,
    pub skip_reason: Option<String>,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RegistrationPhase {
    Armed,
    Queued,
    Running,
    Cancelled,
    Completed,
    Skipped,
}

impl EventEngine {
    pub(crate) fn definitions(&self) -> impl Iterator<Item = &ScenarioEvent> {
        self.events.iter().map(|entry| &entry.event)
    }

    pub(crate) fn statuses(&self) -> Vec<EventStatus> {
        use RegistrationPhase::*;
        self.events
            .iter()
            .map(|e| {
                let phase = if e.cancelled {
                    Cancelled
                } else if e.running.is_some() {
                    Running
                } else if e.event.max_fires.is_some_and(|n| e.count >= n) {
                    if e.phases[2] > e.phases[1] {
                        Skipped
                    } else {
                        Completed
                    }
                } else if e.manual {
                    Queued
                } else {
                    Armed
                };
                EventStatus {
                    id: e.event.id.clone(),
                    phase,
                    attempts: e.count,
                    last_attempt_s: [e.phases[0], e.phases[2]]
                        .into_iter()
                        .flatten()
                        .max_by(f64::total_cmp),
                    target_id: e.last_target,
                    skip_reason: e.last_skip.map(str::to_owned),
                }
            })
            .collect()
    }

    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }

    pub fn register(&mut self, events: Vec<ScenarioEvent>, now: f64) -> Result<(), CoreError> {
        nonnegative(now)?;
        let mut ids: BTreeSet<_> = self
            .events
            .iter()
            .map(|entry| entry.event.id.as_str())
            .collect();
        for event in &events {
            event.validate()?;
            if !ids.insert(&event.id) {
                return Err(invalid(format!("duplicate event ID {}", event.id)));
            }
        }
        drop(ids);
        self.events.extend(events.into_iter().map(|event| {
            // FNV-1a over the exact ID bytes, stable across processes and Rust versions.
            let hash = event.id.bytes().fold(0xcbf29ce484222325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
            Registered {
                rng: DeterministicRng::from_seed_and_entity(self.seed, hash),
                event,
                registered: now,
                previous: false,
                count: 0,
                last_target: None,
                last_skip: None,
                phases: [None; 3],
                manual: false,
                cancelled: false,
                conditions: Vec::new(),
                running: None,
            }
        }));
        Ok(())
    }

    pub fn trigger_now(&mut self, id: &str) -> Result<(), CoreError> {
        let entry = self.find(id)?;
        entry.manual = true;
        Ok(())
    }

    pub(crate) fn cancel(&mut self, id: &str) -> Result<Option<ActiveAction>, CoreError> {
        let entry = self.find(id)?;
        entry.cancelled = true;
        entry.manual = false;
        Ok(entry.running.take())
    }

    fn find(&mut self, id: &str) -> Result<&mut Registered, CoreError> {
        self.events
            .iter_mut()
            .find(|e| e.event.id == id && !e.cancelled)
            .ok_or_else(|| invalid(format!("unknown active event ID {id}")))
    }

    pub(crate) fn needs_step(&self) -> bool {
        self.events.iter().any(|entry| {
            entry.running.is_some()
                || (!entry.cancelled && entry.event.max_fires.is_none_or(|max| entry.count < max))
        })
    }

    pub(crate) fn observe(&mut self, positions: impl IntoIterator<Item = (EntityId, Vec3)>) {
        let mut travel = BTreeMap::new();
        for (id, point) in positions {
            let distance = self.travel.get(&id).map_or(0.0, |last| {
                last.distance
                    + (point.x - last.point.x)
                        .hypot(point.y - last.point.y)
                        .hypot(point.z - last.point.z)
            });
            travel.insert(id, Travel { point, distance });
        }
        self.travel = travel;
    }

    pub(crate) fn update(
        &mut self,
        world: &mut impl EventWorld,
        now: f64,
        dt: f64,
        output: &mut Vec<DomainEvent>,
    ) -> BTreeMap<EntityId, VehicleIntent> {
        let entities = world.event_entities();
        self.observe(
            entities
                .iter()
                .map(|entity| (entity.id, entity.pose.position)),
        );
        let ego = world.event_ego();
        let signals = world.event_signals();
        let environment = world.event_environment();
        let mut phases: BTreeMap<_, _> = self
            .events
            .iter()
            .map(|entry| (entry.event.id.clone(), entry.phases))
            .collect();
        let mut busy = BTreeSet::new();
        let mut busy_signals = BTreeSet::new();
        for entry in &self.events {
            if let Some(action) = &entry.running {
                if let Some(id) = action.entity() {
                    busy.insert(id);
                }
                if let ActiveAction::Signal { id, .. } = action {
                    busy_signals.insert(*id);
                }
            }
        }
        for entry in &mut self.events {
            if entry.cancelled || entry.event.max_fires.is_some_and(|max| entry.count >= max) {
                continue;
            }
            let frame = Frame {
                world,
                entities: &entities,
                ego,
                signals: &signals,
                environment,
                now,
                phases: &phases,
                travel: &self.travel,
            };
            let mut node = 0;
            let condition = frame.test(
                &entry.event.trigger,
                entry.registered,
                &mut entry.conditions,
                &mut node,
            );
            let eligible = entry.manual
                || condition && (entry.event.edge == TriggerEdge::Level || !entry.previous);
            entry.manual = false;
            entry.previous = condition;
            if !eligible
                || entry.running.is_some()
                || [entry.phases[0], entry.phases[2]]
                    .into_iter()
                    .flatten()
                    .any(|last| now + 1e-9 < last + entry.event.cooldown_s)
            {
                continue;
            }
            entry.count = entry.count.saturating_add(1);
            let candidates = frame.candidates(entry.event.target.role, &entry.event.target.filter);
            let candidates: Vec<_> = candidates
                .into_iter()
                .filter(|id| !busy.contains(id))
                .collect();
            let result = match &entry.event.action {
                EventAction::WeatherTransition {
                    target,
                    transition_s,
                    surface_patch,
                } => {
                    let from = world.event_environment();
                    world.apply_weather(from, *surface_patch);
                    Some((
                        None,
                        false,
                        ActiveAction::Weather {
                            from,
                            to: *target,
                            duration: *transition_s,
                        },
                    ))
                }
                EventAction::SignalOverride {
                    junction_id,
                    override_mode,
                    duration_s,
                } => {
                    if busy_signals.contains(junction_id) {
                        None
                    } else {
                        world.apply_signal(*junction_id, *override_mode).then_some((
                            None,
                            false,
                            ActiveAction::Signal {
                                id: *junction_id,
                                duration: *duration_s,
                            },
                        ))
                    }
                }
                EventAction::SpawnHazard {
                    kind,
                    ahead_distance_m,
                    pose,
                } => pose
                    .or_else(|| world.hazard_pose_ahead((*ahead_distance_m)?))
                    .and_then(|pose| {
                        let (length, width, height) = kind.dimensions();
                        (world.spawn_pose_clear(
                            pose,
                            Footprint::Rectangle { length, width },
                            height,
                        ) && world.insert_event_hazard(*kind, pose))
                        .then_some((None, false, ActiveAction::Instant))
                    }),
                _ => world
                    .activate_entity(&entry.event, &candidates, &mut entry.rng)
                    .map(|(id, spawned, action)| (Some(id), spawned, action)),
            };
            let id = entry.event.id.clone();
            if let Some((target_id, spawned_ephemeral, action)) = result {
                if let Some(target) = target_id {
                    busy.insert(target);
                }
                if let ActiveAction::Signal { id, .. } = &action {
                    busy_signals.insert(*id);
                }
                entry.last_target = target_id;
                entry.last_skip = None;
                entry.phases[0] = Some(now);
                entry.running = Some(action);
                output.push(DomainEvent::ScenarioEventTriggered {
                    event_id: id.clone(),
                    target_id,
                    spawned_ephemeral,
                });
            } else {
                entry.phases[2] = Some(now);
                let reason = if entry.event.target.resolution == TargetResolution::ExistingOrSpawn
                    || matches!(
                        entry.event.action,
                        EventAction::SpawnHazard { .. } | EventAction::CrossFromSide { .. }
                    ) {
                    "NoSafeSpawnPose"
                } else {
                    "NoQualifyingTarget"
                };
                entry.last_target = None;
                entry.last_skip = Some(reason);
                output.push(DomainEvent::ScenarioEventSkipped {
                    event_id: id.clone(),
                    reason: reason.into(),
                });
            }
            phases.insert(id, entry.phases);
        }
        let entities = world.event_entities();
        let mut intents = BTreeMap::new();
        for entry in &mut self.events {
            if let Some(action) = &mut entry.running {
                let started = entry.phases[0].expect("an active action has a start time");
                if action.advance(world, &entities, now, dt, started, &mut intents) {
                    let when = if matches!(action, ActiveAction::Weather { duration, .. } if *duration > 0.0)
                    {
                        now + dt
                    } else {
                        now
                    };
                    entry.running = None;
                    entry.phases[1] = Some(when);
                    output.push(DomainEvent::ScenarioEventCompleted {
                        event_id: entry.event.id.clone(),
                    });
                }
            }
        }
        intents
    }

    pub(crate) fn finish_step(
        &mut self,
        world: &mut impl EventWorld,
        now: f64,
        output: &mut Vec<DomainEvent>,
    ) {
        if !self.events.iter().any(|entry| entry.running.is_some()) {
            return;
        }
        let entities = world.event_entities();
        let mut no_intents = BTreeMap::new();
        for entry in &mut self.events {
            let Some(action) = &mut entry.running else {
                continue;
            };
            // A completed merge enters its post-brake phase at the next control boundary.
            if matches!(action, ActiveAction::CutIn { brake: Some(_), .. }) {
                continue;
            }
            let started = entry.phases[0].expect("an active action has a start time");
            if action.advance(world, &entities, now, 0.0, started, &mut no_intents) {
                entry.running = None;
                entry.phases[1] = Some(now);
                output.push(DomainEvent::ScenarioEventCompleted {
                    event_id: entry.event.id.clone(),
                });
            }
        }
    }
}

impl ActiveAction {
    fn entity(&self) -> Option<EntityId> {
        match *self {
            Self::Crossing(id) | Self::CutIn { id, .. } | Self::Brake { id, .. } => Some(id),
            _ => None,
        }
    }
}

struct Frame<'a, W> {
    world: &'a W,
    entities: &'a [EntitySnapshot],
    ego: Option<EntityId>,
    signals: &'a [JunctionSignalSnapshot],
    environment: EnvironmentState,
    now: f64,
    phases: &'a BTreeMap<String, [Option<f64>; 3]>,
    travel: &'a BTreeMap<EntityId, Travel>,
}

impl<W: EventWorld> Frame<'_, W> {
    fn entity(&self, id: EntityId) -> Option<&EntitySnapshot> {
        self.entities.iter().find(|e| e.id == id)
    }

    fn candidates(&self, role: TargetRole, filter: &TargetFilter) -> Vec<EntityId> {
        let ego = self.ego.and_then(|id| self.entity(id));
        let mut candidates: Vec<_> = self
            .entities
            .iter()
            .filter_map(|other| {
                if other.motion_status != MotionStatus::Active {
                    return None;
                }
                let matches = match role {
                    TargetRole::Ego => Some(other.id) == self.ego,
                    TargetRole::EntityById(id) => other.id == id,
                    TargetRole::LeadVehicle | TargetRole::AdjacentVehicle { .. } => {
                        let ego = ego?;
                        let (forward, _, _) = relative(ego.pose, other.pose.position);
                        other.id != ego.id
                            && other.kind == EntityKind::BackgroundVehicle
                            && match (role, self.world.lane_relation(ego.id, other.id)) {
                                (TargetRole::LeadVehicle, Some(LaneRelation::Same)) => {
                                    forward > 0.0
                                }
                                (
                                    TargetRole::AdjacentVehicle { side },
                                    Some(LaneRelation::Adjacent(actual)),
                                ) => side.allows(actual),
                                _ => false,
                            }
                    }
                    TargetRole::RoadsidePedestrianOrCyclist => {
                        let ego = ego?;
                        let (forward, lateral, _) = relative(ego.pose, other.pose.position);
                        forward > 0.0
                            && lateral.abs() <= 12.0
                            && (ego.pose.position.z - other.pose.position.z).abs() <= 1.0
                            && matches!(
                                other.pedestrian_behavior,
                                Some(
                                    PedestrianBehaviorState::SidewalkWalk { .. }
                                        | PedestrianBehaviorState::SidewalkRide { .. }
                                        | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                                )
                            )
                    }
                    TargetRole::WorldLocation => false,
                };
                (matches && ego.is_none_or(|ego| filter.accepts(ego.pose, other.pose.position)))
                    .then(|| {
                        (
                            ego.map_or(0.0, |ego| relative(ego.pose, other.pose.position).2),
                            other.id,
                        )
                    })
            })
            .collect();
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        candidates.into_iter().map(|(_, id)| id).collect()
    }

    fn subject(&self, role: TargetRole) -> Option<&EntitySnapshot> {
        match role {
            TargetRole::Ego => self.entity(self.ego?),
            TargetRole::EntityById(id) => self.entity(id),
            _ => self.entity(*self.candidates(role, &TargetFilter::default()).first()?),
        }
    }

    fn test(
        &self,
        trigger: &Trigger,
        registered: f64,
        memory: &mut Vec<ConditionMemory>,
        node: &mut usize,
    ) -> bool {
        let index = *node;
        *node += 1;
        if memory.len() <= index {
            memory.push(ConditionMemory::default());
        }
        let state = &mut memory[index];
        match trigger {
            Trigger::Manual => false,
            Trigger::AtTime { time_s } => self.now + 1e-9 >= *time_s,
            Trigger::AfterDelay { delay_s } => self.now + 1e-9 >= registered + delay_s,
            Trigger::EnterZone {
                subject,
                shape,
                z_range,
            }
            | Trigger::LeaveZone {
                subject,
                shape,
                z_range,
            } => {
                let Some(subject) = self.subject(*subject) else {
                    *state = ConditionMemory::default();
                    return false;
                };
                if state.entity != Some(subject.id) {
                    *state = ConditionMemory {
                        entity: Some(subject.id),
                        ..ConditionMemory::default()
                    };
                }
                let p = subject.pose.position;
                let inside =
                    shape.contains(p.xy()) && z_range.is_none_or(|(a, b)| (a..=b).contains(&p.z));
                state.inside_seen |= inside;
                if matches!(trigger, Trigger::LeaveZone { .. }) {
                    state.inside_seen && !inside
                } else {
                    inside
                }
            }
            Trigger::ReachRoadStation {
                subject,
                road_id,
                s_m,
                lane_id,
                tolerance_m,
            } => {
                let current = self.subject(*subject).and_then(|entity| {
                    let (road, lane, s) = self.world.road_station(entity.id)?;
                    (road == road_id && lane_id.is_none_or(|id| lane == id))
                        .then_some((entity.id, lane, s))
                });
                let previous = std::mem::replace(&mut state.station, current);
                current.is_some_and(|(id, lane, s)| {
                    let start = previous
                        .filter(|(old_id, old_lane, _)| *old_id == id && *old_lane == lane)
                        .map_or(s, |(_, _, s)| s);
                    s.min(start) <= s_m + tolerance_m && s.max(start) >= s_m - tolerance_m
                })
            }
            Trigger::NearJunction {
                subject,
                junction_id,
                radius_m,
            } => self
                .subject(*subject)
                .and_then(|s| {
                    self.world
                        .event_junction_distance(*junction_id, s.pose.position)
                })
                .is_some_and(|d| d <= *radius_m),
            Trigger::SpeedRange {
                subject,
                min_mps,
                max_mps,
            } => self.subject(*subject).is_some_and(|s| {
                (min_mps.unwrap_or(0.0)..=max_mps.unwrap_or(f64::INFINITY)).contains(&s.speed)
            }),
            Trigger::StandstillDuration {
                subject,
                duration_s,
                speed_threshold_mps,
            } => {
                let still = self
                    .subject(*subject)
                    .filter(|s| s.speed <= *speed_threshold_mps);
                if let Some(subject) = still {
                    if state.entity != Some(subject.id) {
                        state.entity = Some(subject.id);
                        state.still_since = None;
                    }
                    self.now + 1e-9 >= *state.still_since.get_or_insert(self.now) + duration_s
                } else {
                    state.still_since = None;
                    false
                }
            }
            Trigger::TraveledDistance {
                subject,
                distance_m,
            } => self
                .subject(*subject)
                .and_then(|s| self.travel.get(&s.id))
                .is_some_and(|t| t.distance >= *distance_m),
            Trigger::RelativeDistance {
                subject,
                other,
                max_distance_m,
                longitudinal_only,
            } => self.pair(*subject, *other).is_some_and(|(a, b)| {
                let (_, _, distance) = relative(a.pose, b.pose.position);
                if *longitudinal_only {
                    longitudinal_gap(a, b).is_some_and(|gap| gap <= *max_distance_m)
                } else {
                    distance <= *max_distance_m
                }
            }),
            Trigger::TimeToCollision {
                subject,
                other,
                max_ttc_s,
            } => self.pair(*subject, *other).is_some_and(|(a, b)| {
                let (s, c) = a.pose.yaw.sin_cos();
                let closing = (a.linear_velocity.x - b.linear_velocity.x) * c
                    + (a.linear_velocity.y - b.linear_velocity.y) * s;
                closing > 0.0
                    && longitudinal_gap(a, b).is_some_and(|gap| gap / closing <= *max_ttc_s)
            }),
            Trigger::TimeHeadway {
                subject,
                other,
                max_thw_s,
            } => self.pair(*subject, *other).is_some_and(|(a, b)| {
                a.speed > 0.0
                    && longitudinal_gap(a, b).is_some_and(|gap| gap / a.speed <= *max_thw_s)
            }),
            Trigger::WeatherMatches {
                min_precip,
                max_visibility_m,
                min_road_wetness,
            } => {
                min_precip.is_none_or(|v| intensity(self.environment.precipitation) >= v)
                    && max_visibility_m.is_none_or(|v| self.environment.fog_visibility_m <= v)
                    && min_road_wetness.is_none_or(|v| self.environment.road_wetness >= v)
            }
            Trigger::SignalStateIs {
                junction_id,
                direction,
                state,
            } => self.signals.iter().any(|s| {
                s.junction_id == *junction_id
                    && match direction {
                        SignalGroup::NorthSouth => s.north_south,
                        SignalGroup::EastWest => s.east_west,
                    } == *state
            }),
            Trigger::AfterEvent {
                event_id,
                phase,
                delay_s,
            } => self
                .phases
                .get(event_id)
                .and_then(|p| p[phase_index(*phase)])
                .is_some_and(|time| self.now + 1e-9 >= time + delay_s),
            Trigger::AllOf(children) => {
                let mut value = true;
                for child in children {
                    value &= self.test(child, registered, memory, node);
                }
                value
            }
            Trigger::AnyOf(children) => {
                let mut value = false;
                for child in children {
                    value |= self.test(child, registered, memory, node);
                }
                value
            }
            Trigger::Not(child) => !self.test(child, registered, memory, node),
        }
    }

    fn pair(&self, a: TargetRole, b: TargetRole) -> Option<(&EntitySnapshot, &EntitySnapshot)> {
        let (a, b) = (self.subject(a)?, self.subject(b)?);
        (a.id != b.id
            && !are_vertically_separated(a.pose.position.z, a.height, b.pose.position.z, b.height))
        .then_some((a, b))
    }
}

fn longitudinal_gap(a: &EntitySnapshot, b: &EntitySnapshot) -> Option<f64> {
    let (forward, side, _) = relative(a.pose, b.pose.position);
    let extent = |shape| match shape {
        Footprint::Circle { radius } => (radius, radius),
        Footprint::Rectangle { length, width } => (length * 0.5, width * 0.5),
    };
    let (a_length, a_width) = extent(a.footprint);
    let (b_length, b_width) = extent(b.footprint);
    (forward >= 0.0 && side.abs() <= a_width + b_width)
        .then(|| (forward - a_length - b_length).max(0.0))
}
