//! World weather and spatial road grip.

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::math::{Vec2, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Precipitation {
    None,
    Rain { intensity: f64 },
    Snow { intensity: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentState {
    pub sun_elevation_deg: f64,
    pub sun_azimuth_deg: f64,
    pub precipitation: Precipitation,
    pub fog_visibility_m: f64,
    pub road_wetness: f64,
    pub snow_cover: f64,
    pub global_friction_scale: f64,
}

impl Default for EnvironmentState {
    fn default() -> Self {
        Self::clear()
    }
}

impl EnvironmentState {
    pub const SUN_NOON: (f64, f64) = (56.0, 35.0);
    pub const SUN_MORNING: (f64, f64) = (22.0, -68.0);
    pub const SUN_GOLDEN: (f64, f64) = (13.0, 118.0);
    pub const SUN_DUSK: (f64, f64) = (6.0, 138.0);

    pub const fn clear() -> Self {
        Self {
            sun_elevation_deg: Self::SUN_NOON.0,
            sun_azimuth_deg: Self::SUN_NOON.1,
            precipitation: Precipitation::None,
            fog_visibility_m: 2_000.0,
            road_wetness: 0.0,
            snow_cover: 0.0,
            global_friction_scale: 1.0,
        }
    }

    pub const fn fog() -> Self {
        Self {
            fog_visibility_m: 65.0,
            ..Self::clear()
        }
    }

    pub const fn rain() -> Self {
        Self {
            precipitation: Precipitation::Rain { intensity: 0.7 },
            fog_visibility_m: 350.0,
            road_wetness: 1.0,
            global_friction_scale: 0.68,
            ..Self::clear()
        }
    }

    pub const fn snow() -> Self {
        Self {
            precipitation: Precipitation::Snow { intensity: 0.7 },
            fog_visibility_m: 160.0,
            snow_cover: 1.0,
            global_friction_scale: 0.42,
            ..Self::clear()
        }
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

    pub(crate) fn validate(&self) -> Result<(), CoreError> {
        let intensity = match self.precipitation {
            Precipitation::None => 0.0,
            Precipitation::Rain { intensity } | Precipitation::Snow { intensity } => intensity,
        };
        for (field, value) in [
            ("road_wetness", self.road_wetness),
            ("snow_cover", self.snow_cover),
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
        validate_friction(self.global_friction_scale, "global_friction_scale")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SurfacePatchShape {
    Circle { radius: f64 },
    Box { half_extents: Vec2 },
}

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
