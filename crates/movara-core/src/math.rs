//! Double-precision geometry primitives, deterministic RNG, and coordinate transforms.
//!
//! Coordinate convention:
//! - `movara-core` & Python API: right-handed Z-up (`+X` east, `+Y` north, `+Z` up;
//!   planar yaw is measured counter-clockwise from `+X` in the XY plane).
//! - Godot 4 & Jolt Physics: right-handed Y-up (`+X` right, `+Y` up, `-Z` forward).
//! - Position mapping: `Core (x, y, z)` <-> `Godot (x, z, -y)`.

use std::f64::consts::{PI, TAU};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, ensure_finite};

/// 2D vector in `movara-core` XY plane (meters or m/s).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn length_squared(self) -> f64 {
        self.x * self.x + self.y * self.y
    }

    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }

    pub fn validate_finite(self, prefix: &str) -> Result<Self, CoreError> {
        ensure_finite(&format!("{prefix}.x"), self.x)?;
        ensure_finite(&format!("{prefix}.y"), self.y)?;
        Ok(self)
    }
}

/// Even-odd containment including the polygon boundary.
pub(crate) fn polygon_contains(vertices: &[Vec2], point: Vec2) -> bool {
    let mut inside = false;
    for (&a, &b) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let (x, y) = (point.x - a.x, point.y - a.y);
        let along = x * dx + y * dy;
        if a != b && (x * dy - y * dx).abs() <= 1e-9 && (0.0..=dx * dx + dy * dy).contains(&along) {
            return true;
        }
        if (a.y > point.y) != (b.y > point.y) && point.x < a.x + y * dx / dy {
            inside = !inside;
        }
    }
    inside
}

/// 3D vector in `movara-core` right-handed Z-up frame.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub const fn xy(self) -> Vec2 {
        Vec2 {
            x: self.x,
            y: self.y,
        }
    }

    pub fn validate_finite(self, prefix: &str) -> Result<Self, CoreError> {
        ensure_finite(&format!("{prefix}.x"), self.x)?;
        ensure_finite(&format!("{prefix}.y"), self.y)?;
        ensure_finite(&format!("{prefix}.z"), self.z)?;
        Ok(self)
    }
}

/// Unit quaternion `(x, y, z, w)` in `movara-core` Z-up frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quat {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    pub const fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self { x, y, z, w }
    }

    /// Construct a quaternion from intrinsic ZYX Euler angles (`yaw` around Z, `pitch` around Y, `roll` around X).
    pub fn from_euler_zyx(yaw: f64, pitch: f64, roll: f64) -> Self {
        let (sy, cy) = (yaw * 0.5).sin_cos();
        let (sp, cp) = (pitch * 0.5).sin_cos();
        let (sr, cr) = (roll * 0.5).sin_cos();
        Self {
            x: sr * cp * cy - cr * sp * sy,
            y: cr * sp * cy + sr * cp * sy,
            z: cr * cp * sy - sr * sp * cy,
            w: cr * cp * cy + sr * sp * sy,
        }
    }

    /// Extract `(yaw, pitch, roll)` in radians using intrinsic ZYX convention.
    pub fn to_euler_zyx(self) -> (f64, f64, f64) {
        let sinr_cosp = 2.0 * (self.w * self.x + self.y * self.z);
        let cosr_cosp = 1.0 - 2.0 * (self.x * self.x + self.y * self.y);
        let roll = sinr_cosp.atan2(cosr_cosp);

        let sinp = 2.0 * (self.w * self.y - self.z * self.x);
        let pitch = if sinp.abs() >= 1.0 {
            sinp.signum() * (PI * 0.5)
        } else {
            sinp.asin()
        };

        let siny_cosp = 2.0 * (self.w * self.z + self.x * self.y);
        let cosy_cosp = 1.0 - 2.0 * (self.y * self.y + self.z * self.z);
        let yaw = siny_cosp.atan2(cosy_cosp);

        (yaw, pitch, roll)
    }

    pub fn validate_finite(self, prefix: &str) -> Result<Self, CoreError> {
        ensure_finite(&format!("{prefix}.x"), self.x)?;
        ensure_finite(&format!("{prefix}.y"), self.y)?;
        ensure_finite(&format!("{prefix}.z"), self.z)?;
        ensure_finite(&format!("{prefix}.w"), self.w)?;
        Ok(self)
    }
}

/// 3D pose in `movara-core` Z-up frame (entity geometric center ground projection).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Pose3 {
    pub position: Vec3,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

impl Pose3 {
    pub fn planar(x: f64, y: f64, yaw: f64) -> Self {
        Self {
            position: Vec3::new(x, y, 0.0),
            yaw: normalize_angle(yaw),
            pitch: 0.0,
            roll: 0.0,
        }
    }

    pub fn quat(self) -> Quat {
        Quat::from_euler_zyx(self.yaw, self.pitch, self.roll)
    }

    pub fn validate_finite(self, prefix: &str) -> Result<Self, CoreError> {
        self.position
            .validate_finite(&format!("{prefix}.position"))?;
        ensure_finite(&format!("{prefix}.yaw"), self.yaw)?;
        ensure_finite(&format!("{prefix}.pitch"), self.pitch)?;
        ensure_finite(&format!("{prefix}.roll"), self.roll)?;
        Ok(self)
    }
}

/// 3D vector in Godot 4 / Jolt right-handed Y-up frame.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct GodotVec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl GodotVec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn validate_finite(self, prefix: &str) -> Result<Self, CoreError> {
        ensure_finite(&format!("{prefix}.x"), self.x)?;
        ensure_finite(&format!("{prefix}.y"), self.y)?;
        ensure_finite(&format!("{prefix}.z"), self.z)?;
        Ok(self)
    }
}

/// Unit quaternion `(x, y, z, w)` in Godot 4 / Jolt right-handed Y-up frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GodotQuat {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl GodotQuat {
    pub const fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self { x, y, z, w }
    }

    pub fn validate_finite(self, prefix: &str) -> Result<Self, CoreError> {
        ensure_finite(&format!("{prefix}.x"), self.x)?;
        ensure_finite(&format!("{prefix}.y"), self.y)?;
        ensure_finite(&format!("{prefix}.z"), self.z)?;
        ensure_finite(&format!("{prefix}.w"), self.w)?;
        Ok(self)
    }
}

/// Single authoritative coordinate converter between `movara-core` (Z-up) and Godot 4 (Y-up).
///
/// Mapping:
/// - `core_to_godot(pos) = (pos.x - origin.x, pos.z - origin.z, -(pos.y - origin.y))`
/// - `godot_to_core(pos) = (pos.x + origin.x, -pos.z + origin.y, pos.y + origin.z)`
/// - Velocity and angular velocity apply the same basis rotation without origin translation.
/// - Quaternion applies basis similarity transform `q_g = q_b * q_c * q_b^-1` where
///   `q_b` rotates Z-up basis into Y-up basis (`Rx(-pi/2)`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CoordTransform {
    pub origin: Vec3,
}

impl CoordTransform {
    pub const IDENTITY: Self = Self { origin: Vec3::ZERO };

    pub fn new(origin: Vec3) -> Result<Self, CoreError> {
        origin.validate_finite("coord_transform.origin")?;
        Ok(Self { origin })
    }

    pub fn core_pos_to_godot(&self, pos: Vec3) -> Result<GodotVec3, CoreError> {
        let origin = self.origin.validate_finite("coord_transform.origin")?;
        pos.validate_finite("position")?;
        GodotVec3::new(pos.x - origin.x, pos.z - origin.z, origin.y - pos.y)
            .validate_finite("godot_position")
    }

    pub fn godot_pos_to_core(&self, pos: GodotVec3) -> Result<Vec3, CoreError> {
        let origin = self.origin.validate_finite("coord_transform.origin")?;
        pos.validate_finite("position")?;
        Vec3::new(pos.x + origin.x, origin.y - pos.z, pos.y + origin.z)
            .validate_finite("core_position")
    }

    pub fn core_vec_to_godot(&self, vec: Vec3) -> Result<GodotVec3, CoreError> {
        vec.validate_finite("vector")?;
        Ok(GodotVec3::new(vec.x, vec.z, -vec.y))
    }

    pub fn godot_vec_to_core(&self, vec: GodotVec3) -> Result<Vec3, CoreError> {
        vec.validate_finite("vector")?;
        Ok(Vec3::new(vec.x, -vec.z, vec.y))
    }

    pub fn core_quat_to_godot(&self, quat: Quat) -> Result<GodotQuat, CoreError> {
        quat.validate_finite("quaternion")?;
        // Conjugation by a unit basis quaternion rotates only the vector part.
        Ok(GodotQuat::new(quat.x, quat.z, -quat.y, quat.w))
    }

    pub fn godot_quat_to_core(&self, quat: GodotQuat) -> Result<Quat, CoreError> {
        quat.validate_finite("quaternion")?;
        Ok(Quat::new(quat.x, -quat.z, quat.y, quat.w))
    }
}

/// Normalize an angle in radians to `[-pi, pi)`.
pub fn normalize_angle(angle: f64) -> f64 {
    let mut a = (angle + PI).rem_euclid(TAU) - PI;
    if a >= PI {
        a -= TAU;
    }
    a
}

/// Deterministic per-entity PRNG (SplitMix64), independent of thread scheduling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    /// Derive an independent stream from `(run_seed, entity_id)`.
    pub fn from_seed_and_entity(run_seed: u64, entity_id: u64) -> Self {
        let mixed =
            run_seed ^ entity_id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xBF58_476D_1CE4_E5B9;
        Self { state: mixed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform float in `[0.0, 1.0)`.
    pub fn next_f64(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / ((1u64 << 53) as f64);
        ((self.next_u64() >> 11) as f64) * SCALE
    }

    /// Uniform float in `[min, max)`.
    pub fn next_range_f64(&mut self, min: f64, max: f64) -> f64 {
        min + (max - min) * self.next_f64()
    }
}
