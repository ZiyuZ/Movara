//! World weather and spatial road grip.

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::contact::footprints_overlap;
use crate::entity::Footprint;
use crate::error::{CoreError, ensure_finite};
use crate::math::{Pose3, Vec2, Vec3};
use crate::network::are_vertically_separated;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Precipitation {
    None,
    Rain { intensity: f64 },
    Snow { intensity: f64 },
    Sandstorm { intensity: f64 },
}

impl Precipitation {
    pub fn from_weather(weather: &str, intensity: f64) -> Result<Self, CoreError> {
        require(
            (0.0..=1.0).contains(&intensity),
            "precipitation.intensity",
            "must be in [0, 1]",
        )?;
        match weather {
            "Clear" | "Fog" => Ok(Self::None),
            "Rain" => Ok(Self::Rain { intensity }),
            "Snow" => Ok(Self::Snow { intensity }),
            "Sandstorm" => Ok(Self::Sandstorm { intensity }),
            _ => Err(unknown_preset("weather", weather)),
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentState {
    #[serde(default)]
    pub wind_intensity: f64,
    #[serde(default)]
    pub puddle_cover: f64,
    #[serde(default)]
    pub fog_start_m: f64,
    pub sun_elevation_deg: f64,
    pub sun_azimuth_deg: f64,
    pub precipitation: Precipitation,
    pub fog_visibility_m: f64,
    #[serde(default)]
    pub cloud_cover: f64,
    pub road_wetness: f64,
    pub snow_cover: f64,
    #[serde(default)]
    pub sand_cover: f64,
    pub global_friction_scale: f64,
}

impl Default for EnvironmentState {
    fn default() -> Self {
        Self::clear()
    }
}

impl EnvironmentState {
    /// Use the same transition as scenario events, including mixed precipitation.
    pub fn interpolate(self, to: Self, fraction: f64) -> Self {
        crate::events::blend_environment(self, to, fraction.clamp(0., 1.))
    }
    pub const SUN_NOON: (f64, f64) = (56.0, 35.0);
    pub const SUN_MORNING: (f64, f64) = (22.0, -68.0);
    pub const SUN_GOLDEN: (f64, f64) = (13.0, 118.0);
    pub const SUN_DUSK: (f64, f64) = (6.0, 138.0);
    pub const SUN_NIGHT: (f64, f64) = (-12.0, 160.0);

    pub const fn clear() -> Self {
        Self {
            wind_intensity: 0.,
            puddle_cover: 0.,
            fog_start_m: 0.,
            sun_elevation_deg: Self::SUN_NOON.0,
            sun_azimuth_deg: Self::SUN_NOON.1,
            precipitation: Precipitation::None,
            fog_visibility_m: 2_000.0,
            cloud_cover: 0.15,
            road_wetness: 0.0,
            snow_cover: 0.0,
            sand_cover: 0.0,
            global_friction_scale: 1.0,
        }
    }

    pub const fn fog() -> Self {
        Self {
            fog_visibility_m: 65.0,
            cloud_cover: 0.65,
            ..Self::clear()
        }
    }

    pub const fn rain() -> Self {
        Self {
            wind_intensity: 0.35,
            puddle_cover: 0.4,
            precipitation: Precipitation::Rain { intensity: 0.7 },
            fog_visibility_m: 350.0,
            cloud_cover: 0.85,
            road_wetness: 1.0,
            global_friction_scale: 0.68,
            ..Self::clear()
        }
    }

    pub const fn snow() -> Self {
        Self {
            wind_intensity: 0.2,
            precipitation: Precipitation::Snow { intensity: 0.7 },
            fog_visibility_m: 160.0,
            cloud_cover: 0.90,
            snow_cover: 1.0,
            global_friction_scale: 0.42,
            ..Self::clear()
        }
    }

    pub const fn sandstorm() -> Self {
        Self {
            wind_intensity: 0.85,
            precipitation: Precipitation::Sandstorm { intensity: 0.85 },
            fog_visibility_m: 85.0,
            cloud_cover: 0.85,
            sand_cover: 0.75,
            global_friction_scale: 0.60,
            ..Self::clear()
        }
    }

    pub const fn night() -> Self {
        Self {
            sun_elevation_deg: Self::SUN_NIGHT.0,
            sun_azimuth_deg: Self::SUN_NIGHT.1,
            fog_visibility_m: 1_200.0,
            cloud_cover: 0.25,
            ..Self::clear()
        }
    }

    pub fn from_presets(weather: &str, sun: &str) -> Result<Self, CoreError> {
        let mut state = match weather {
            "Clear" if sun == "Night" => Self::night(),
            "Clear" => Self::clear(),
            "Fog" => Self::fog(),
            "Rain" => Self::rain(),
            "Snow" => Self::snow(),
            "Sandstorm" => Self::sandstorm(),
            _ => return Err(unknown_preset("weather", weather)),
        };
        (state.sun_elevation_deg, state.sun_azimuth_deg) = match sun {
            "Noon" => Self::SUN_NOON,
            "Morning" => Self::SUN_MORNING,
            "Golden" => Self::SUN_GOLDEN,
            "Dusk" => Self::SUN_DUSK,
            "Night" => Self::SUN_NIGHT,
            _ => return Err(unknown_preset("sun", sun)),
        };
        Ok(state)
    }

    /// Build continuous weather, deriving sand coverage from sandstorm intensity.
    pub fn from_params(
        sun_elevation_deg: f64,
        sun_azimuth_deg: f64,
        precipitation: Precipitation,
        fog_visibility_m: f64,
        cloud_cover: f64,
        road_wetness: f64,
        snow_cover: f64,
    ) -> Result<Self, CoreError> {
        let sand_cover = match precipitation {
            Precipitation::Sandstorm { intensity } => intensity * 0.85,
            _ => 0.0,
        };
        Self {
            wind_intensity: 0.,
            puddle_cover: 0.,
            fog_start_m: 0.,
            sun_elevation_deg,
            sun_azimuth_deg,
            precipitation,
            fog_visibility_m,
            cloud_cover,
            road_wetness,
            snow_cover,
            sand_cover: 0.0,
            global_friction_scale: 1.0,
        }
        .with_sand_cover(sand_cover)
    }

    /// Set explicit ground sand coverage and re-derive grip from the surface conditions.
    pub fn with_sand_cover(mut self, sand_cover: f64) -> Result<Self, CoreError> {
        self.sand_cover = sand_cover;
        let wet_grip = 1.0 - 0.32 * self.road_wetness;
        let snow_grip = 1.0 - 0.58 * self.snow_cover;
        let sand_grip = 1.0 - 0.40 * sand_cover;
        self.global_friction_scale = wet_grip.min(snow_grip).min(sand_grip).clamp(0.25, 1.0);
        self.validate()?;
        Ok(self)
    }

    /// The lowest grip among the global surface and patches on this elevation.
    pub fn effective_friction_at(&self, position: Vec3, patches: &[SurfacePatch]) -> f64 {
        patches
            .iter()
            .filter(|patch| patch.contains(position))
            .fold(self.global_friction_scale, |grip, patch| {
                grip.min(patch.friction_scale)
            })
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        let intensity = match self.precipitation {
            Precipitation::None => 0.0,
            Precipitation::Rain { intensity }
            | Precipitation::Snow { intensity }
            | Precipitation::Sandstorm { intensity } => intensity,
        };
        for (field, value) in [
            ("wind_intensity", self.wind_intensity),
            ("puddle_cover", self.puddle_cover),
            ("road_wetness", self.road_wetness),
            ("snow_cover", self.snow_cover),
            ("sand_cover", self.sand_cover),
            ("cloud_cover", self.cloud_cover),
            ("precipitation.intensity", intensity),
        ] {
            require((0.0..=1.0).contains(&value), field, "must be in [0, 1]")?;
        }
        require(
            (-90.0..=90.0).contains(&self.sun_elevation_deg),
            "sun_elevation_deg",
            "must be in [-90, 90]",
        )?;
        require(
            self.sun_azimuth_deg.is_finite(),
            "sun_azimuth_deg",
            "must be finite",
        )?;
        require(
            self.fog_visibility_m.is_finite() && self.fog_visibility_m > 0.0,
            "fog_visibility_m",
            "must be finite and positive",
        )?;
        require(
            (0.0..self.fog_visibility_m).contains(&self.fog_start_m),
            "fog_start_m",
            "expected a nonnegative distance below visibility",
        )?;
        validate_friction(self.global_friction_scale, "global_friction_scale")
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HazardKind {
    Cone,
    Debris,
    FallenCargo,
    Pothole,
}

/// Initial road hazard before the simulation allocates an entity ID.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadHazardSpec {
    pub kind: HazardKind,
    pub position: Vec3,
    pub yaw: f64,
}

impl RoadHazardSpec {
    pub fn validate(&self) -> Result<(), CoreError> {
        self.position.validate_finite("hazard.position")?;
        ensure_finite("hazard.yaw", self.yaw)?;
        Ok(())
    }
}

impl FromStr for HazardKind {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "Cone" => Ok(Self::Cone),
            "Debris" => Ok(Self::Debris),
            "FallenCargo" => Ok(Self::FallenCargo),
            "Pothole" => Ok(Self::Pothole),
            _ => Err(unknown_preset("hazard.kind", value)),
        }
    }
}

impl HazardKind {
    pub const fn dimensions(self) -> (f64, f64, f64) {
        match self {
            Self::Cone => (0.55, 0.55, 0.75),
            Self::Debris => (1.1, 0.85, 0.55),
            Self::FallenCargo => (1.8, 1.3, 1.1),
            Self::Pothole => (1.6, 1.4, 0.08),
        }
    }

    pub const fn is_blocking(self) -> bool {
        !matches!(self, Self::Pothole)
    }

    pub(crate) const fn locks_external_ego(self) -> bool {
        matches!(self, Self::FallenCargo)
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadHazard {
    pub id: u64,
    pub kind: HazardKind,
    pub pose: Pose3,
    pub length: f64,
    pub width: f64,
    pub height: f64,
}

impl RoadHazard {
    pub(crate) fn new(
        id: u64,
        kind: HazardKind,
        position: Vec3,
        yaw: f64,
    ) -> Result<Self, CoreError> {
        RoadHazardSpec {
            kind,
            position,
            yaw,
        }
        .validate()?;
        let pose = Pose3 {
            position,
            ..Pose3::planar(position.x, position.y, yaw)
        };
        let (length, width, height) = kind.dimensions();
        Ok(Self {
            id,
            kind,
            pose,
            length,
            width,
            height,
        })
    }

    pub(crate) fn position_ahead(ego: Pose3, distance_m: f64) -> Result<Vec3, CoreError> {
        ensure_finite("distance_m", distance_m)?;
        require(distance_m > 2.0, "distance_m", "must exceed 2 m")?;
        let (sin, cos) = ego.yaw.sin_cos();
        let (slope, horizontal) = ego.pitch.sin_cos();
        Vec3::new(
            ego.position.x + distance_m * horizontal * cos,
            ego.position.y + distance_m * horizontal * sin,
            ego.position.z - distance_m * slope,
        )
        .validate_finite("hazard.position")
    }

    pub(crate) fn footprint(&self) -> Footprint {
        Footprint::Rectangle {
            length: self.length,
            width: self.width,
        }
    }

    pub(crate) fn overlaps(&self, pose: Pose3, footprint: Footprint, height: f64) -> bool {
        self.kind.is_blocking()
            && !are_vertically_separated(pose.position.z, height, self.pose.position.z, self.height)
            && footprints_overlap(footprint, pose, self.footprint(), self.pose)
    }

    /// Distance available before the vehicle must stop in front of this obstacle.
    pub(crate) fn stop_distance(
        &self,
        pose: Pose3,
        length: f64,
        width: f64,
        height: f64,
    ) -> Option<f64> {
        if !self.kind.is_blocking()
            || are_vertically_separated(pose.position.z, height, self.pose.position.z, self.height)
        {
            return None;
        }
        let (sin, cos) = pose.yaw.sin_cos();
        let delta = Vec2::new(
            self.pose.position.x - pose.position.x,
            self.pose.position.y - pose.position.y,
        );
        let forward = delta.x * cos + delta.y * sin;
        let lateral = delta.y * cos - delta.x * sin;
        let (hazard_sin, hazard_cos) = (self.pose.yaw - pose.yaw).sin_cos();
        let extent_x = 0.5 * (self.length * hazard_cos.abs() + self.width * hazard_sin.abs());
        let extent_y = 0.5 * (self.length * hazard_sin.abs() + self.width * hazard_cos.abs());
        (forward > 0.0 && lateral.abs() <= 0.5 * width + extent_y)
            .then(|| (forward - 0.5 * length - extent_x - 0.75).max(0.0))
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SurfacePatchShape {
    Circle { radius: f64 },
    Box { half_extents: Vec2 },
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SurfacePatch {
    pub center: Vec3,
    pub shape: SurfacePatchShape,
    /// Inclusive world-space bounds for the surface elevation.
    pub z_min: f64,
    pub z_max: f64,
    pub friction_scale: f64,
}

impl SurfacePatch {
    fn contains(&self, position: Vec3) -> bool {
        if !(self.z_min..=self.z_max).contains(&position.z) {
            return false;
        }
        let x = position.x - self.center.x;
        let y = position.y - self.center.y;
        match self.shape {
            SurfacePatchShape::Circle { radius } => x.hypot(y) <= radius,
            SurfacePatchShape::Box { half_extents } => {
                x.abs() <= half_extents.x && y.abs() <= half_extents.y
            }
        }
    }

    pub(crate) fn validate(&self) -> Result<(), CoreError> {
        self.center.validate_finite("surface_patch.center")?;
        require(
            self.z_min.is_finite() && self.z_max.is_finite() && self.z_min <= self.z_max,
            "surface_patch.z_range",
            "must be finite and ordered",
        )?;
        let valid = match self.shape {
            SurfacePatchShape::Circle { radius } => radius.is_finite() && radius > 0.0,
            SurfacePatchShape::Box { half_extents } => {
                half_extents.x.is_finite()
                    && half_extents.x > 0.0
                    && half_extents.y.is_finite()
                    && half_extents.y > 0.0
            }
        };
        require(
            valid,
            "surface_patch.shape",
            "dimensions must be finite and positive",
        )?;
        validate_friction(self.friction_scale, "surface_patch.friction_scale")
    }
}

fn validate_friction(value: f64, field: &str) -> Result<(), CoreError> {
    require(value > 0.0 && value <= 1.0, field, "must be in (0, 1]")
}

fn unknown_preset(field: &str, value: &str) -> CoreError {
    CoreError::InvalidParameter {
        field: field.to_owned(),
        reason: format!("unknown value {value:?}"),
    }
}

fn require(condition: bool, field: &str, reason: &str) -> Result<(), CoreError> {
    if condition {
        Ok(())
    } else {
        Err(CoreError::InvalidParameter {
            field: field.to_owned(),
            reason: reason.to_owned(),
        })
    }
}
