//! Kinematic motion models for vehicles (rear-axle single-track) and pedestrians (bounded planar).
//!
//! All control inputs are strictly validated against declared parameter bounds.
//! Out-of-range or non-finite inputs must return `Err(CoreError)` and never be silently clamped.

use std::f64::consts::FRAC_PI_2;

use serde::{Deserialize, Serialize};

use crate::entity::EntityId;
use crate::error::{CoreError, ensure_finite};
use crate::math::{Pose3, Vec2, Vec3, normalize_angle};

/// Parameters of the front-steered single-track vehicle kinematic model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VehicleKinematicsParams {
    /// Distance between rear and front axles (m, > 0).
    pub wheelbase: f64,
    /// Local X offset from entity geometric center to rear-axle midpoint (m, typically negative).
    pub rear_axle_offset_x: f64,
    /// Minimum signed longitudinal speed (m/s, <= 0.0).
    pub speed_min: f64,
    /// Maximum signed longitudinal speed (m/s, >= 0.0).
    pub speed_max: f64,
    /// Minimum longitudinal acceleration (m/s^2, <= 0.0).
    pub acceleration_min: f64,
    /// Maximum longitudinal acceleration (m/s^2, >= 0.0).
    pub acceleration_max: f64,
    /// Maximum absolute equivalent front steering angle (rad, 0 < val < pi/2).
    pub steering_angle_max: f64,
    /// Maximum steering angle rate of change (rad/s, > 0).
    pub steering_rate_max: f64,
    /// Optional rear-axle minimum turning radius (m). If set, must match `wheelbase / tan(steering_angle_max)`.
    pub turning_radius_min: Option<f64>,
}

impl Default for VehicleKinematicsParams {
    fn default() -> Self {
        Self {
            wheelbase: 2.7,
            rear_axle_offset_x: -1.35,
            speed_min: 0.0,
            speed_max: 25.0,
            acceleration_min: -8.0,
            acceleration_max: 4.0,
            steering_angle_max: 0.6,
            steering_rate_max: 1.2,
            turning_radius_min: None,
        }
    }
}

impl VehicleKinematicsParams {
    /// Validate all parameter invariants and turning-radius consistency.
    pub fn validate(&self) -> Result<(), CoreError> {
        ensure_finite("wheelbase", self.wheelbase)?;
        ensure_finite("rear_axle_offset_x", self.rear_axle_offset_x)?;
        ensure_finite("speed_min", self.speed_min)?;
        ensure_finite("speed_max", self.speed_max)?;
        ensure_finite("acceleration_min", self.acceleration_min)?;
        ensure_finite("acceleration_max", self.acceleration_max)?;
        ensure_finite("steering_angle_max", self.steering_angle_max)?;
        ensure_finite("steering_rate_max", self.steering_rate_max)?;

        if self.wheelbase <= 0.0 {
            return Err(CoreError::InvalidParameter {
                field: "wheelbase".to_owned(),
                reason: "must be > 0".to_owned(),
            });
        }
        if self.speed_min > 0.0 || self.speed_max < 0.0 || self.speed_min > self.speed_max {
            return Err(CoreError::InvalidParameter {
                field: "speed_min/speed_max".to_owned(),
                reason: "speed range must contain 0.0 and satisfy speed_min <= speed_max"
                    .to_owned(),
            });
        }
        if self.acceleration_min > 0.0
            || self.acceleration_max < 0.0
            || self.acceleration_min > self.acceleration_max
        {
            return Err(CoreError::InvalidParameter {
                field: "acceleration_min/acceleration_max".to_owned(),
                reason: "acceleration range must contain 0.0".to_owned(),
            });
        }
        if self.steering_angle_max <= 0.0 || self.steering_angle_max >= FRAC_PI_2 {
            return Err(CoreError::InvalidParameter {
                field: "steering_angle_max".to_owned(),
                reason: "must satisfy 0 < steering_angle_max < pi/2".to_owned(),
            });
        }
        if self.steering_rate_max <= 0.0 {
            return Err(CoreError::InvalidParameter {
                field: "steering_rate_max".to_owned(),
                reason: "must be > 0".to_owned(),
            });
        }
        if let Some(radius) = self.turning_radius_min {
            ensure_finite("turning_radius_min", radius)?;
            if radius <= 0.0 {
                return Err(CoreError::InvalidParameter {
                    field: "turning_radius_min".to_owned(),
                    reason: "must be > 0".to_owned(),
                });
            }
            let expected = self.wheelbase / self.steering_angle_max.tan();
            if (radius - expected).abs() > 1e-4 * expected.max(1.0) {
                return Err(CoreError::InvalidParameter {
                    field: "turning_radius_min".to_owned(),
                    reason: format!(
                        "inconsistent with wheelbase / tan(steering_angle_max): got {radius}, expected {expected}"
                    ),
                });
            }
        }
        Ok(())
    }

    /// Rear-axle minimum turning radius derived from `wheelbase` and `steering_angle_max`.
    pub fn derived_turning_radius_min(&self) -> f64 {
        self.wheelbase / self.steering_angle_max.tan()
    }
}

/// Internal kinematic state of a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct VehicleMotionState {
    /// Signed longitudinal speed at the rear axle (m/s).
    pub longitudinal_speed: f64,
    /// Actual equivalent front steering angle (rad).
    pub steering_angle: f64,
}

/// Direct control input for the single-track vehicle model.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct VehicleControl {
    /// Requested signed longitudinal acceleration (m/s^2).
    pub acceleration: f64,
    /// Requested target equivalent front steering angle (rad).
    pub target_steering_angle: f64,
}

/// Sample along a single logic step `[0, dt]` for continuous contact detection.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PoseSample {
    /// Local elapsed time within the step (`0.0 <= t <= dt`).
    pub t: f64,
    pub pose: Pose3,
}

/// Output of one vehicle kinematic step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VehicleStepOutput {
    pub pose: Pose3,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub acceleration: Vec3,
    pub state: VehicleMotionState,
    /// Ordered trajectory samples covering `[0.0, dt]` (at least start and end).
    pub samples: Vec<PoseSample>,
    pub speed_clamped: bool,
    pub steering_rate_limited: bool,
}

/// Parameters of the bounded planar pedestrian motion model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PedestrianMotionParams {
    /// Maximum planar speed (m/s, > 0).
    pub speed_max: f64,
    /// Maximum planar acceleration magnitude (m/s^2, > 0).
    pub acceleration_max: f64,
    /// Footprint radius (m, > 0).
    pub radius: f64,
}

impl Default for PedestrianMotionParams {
    fn default() -> Self {
        Self {
            speed_max: 3.5,
            acceleration_max: 4.0,
            radius: 0.35,
        }
    }
}

impl PedestrianMotionParams {
    pub fn validate(&self) -> Result<(), CoreError> {
        ensure_finite("speed_max", self.speed_max)?;
        ensure_finite("acceleration_max", self.acceleration_max)?;
        ensure_finite("radius", self.radius)?;
        if self.speed_max <= 0.0 {
            return Err(CoreError::InvalidParameter {
                field: "speed_max".to_owned(),
                reason: "must be > 0".to_owned(),
            });
        }
        if self.acceleration_max <= 0.0 {
            return Err(CoreError::InvalidParameter {
                field: "acceleration_max".to_owned(),
                reason: "must be > 0".to_owned(),
            });
        }
        if self.radius <= 0.0 {
            return Err(CoreError::InvalidParameter {
                field: "radius".to_owned(),
                reason: "must be > 0".to_owned(),
            });
        }
        Ok(())
    }
}

/// Internal motion state of a pedestrian.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PedestrianMotionState {
    pub velocity: Vec2,
}

/// Control input for a pedestrian.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PedestrianControl {
    /// Approach target world-frame velocity bounded by `acceleration_max`.
    TargetVelocity(Vec2),
    /// Apply direct world-frame planar acceleration (magnitude must be `<= acceleration_max`).
    Acceleration(Vec2),
}

/// Output of one pedestrian motion step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PedestrianStepOutput {
    pub pose: Pose3,
    pub linear_velocity: Vec3,
    pub acceleration: Vec3,
    pub state: PedestrianMotionState,
    pub samples: Vec<PoseSample>,
}

/// Convert entity geometric-center planar position `(cx, cy, yaw)` to rear-axle position.
pub fn center_to_rear_axle(center: Vec2, yaw: f64, rear_axle_offset_x: f64) -> Vec2 {
    let (sin_y, cos_y) = yaw.sin_cos();
    Vec2::new(
        center.x + rear_axle_offset_x * cos_y,
        center.y + rear_axle_offset_x * sin_y,
    )
}

/// Convert rear-axle position `(rx, ry, yaw)` back to entity geometric-center position.
pub fn rear_axle_to_center(rear: Vec2, yaw: f64, rear_axle_offset_x: f64) -> Vec2 {
    let (sin_y, cos_y) = yaw.sin_cos();
    Vec2::new(
        rear.x - rear_axle_offset_x * cos_y,
        rear.y - rear_axle_offset_x * sin_y,
    )
}

pub(crate) fn validate_dt(dt: f64) -> Result<(), CoreError> {
    if dt.is_finite() && dt > 0.0 {
        Ok(())
    } else {
        Err(CoreError::InvalidDt { dt })
    }
}

pub(crate) fn validate_substeps(substeps: u32) -> Result<(), CoreError> {
    if substeps == 0 {
        return Err(CoreError::InvalidParameter {
            field: "motion_substeps".to_owned(),
            reason: "must be >= 1".to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn validate_vehicle_state(
    state: VehicleMotionState,
    params: &VehicleKinematicsParams,
) -> Result<(), CoreError> {
    for (field, value, min, max) in [
        (
            "longitudinal_speed",
            state.longitudinal_speed,
            params.speed_min,
            params.speed_max,
        ),
        (
            "steering_angle",
            state.steering_angle,
            -params.steering_angle_max,
            params.steering_angle_max,
        ),
    ] {
        ensure_finite(field, value)?;
        if !(min..=max).contains(&value) {
            return Err(CoreError::InvalidParameter {
                field: field.to_owned(),
                reason: format!("must be in [{min}, {max}]"),
            });
        }
    }
    Ok(())
}

pub(crate) fn validate_pedestrian_state(
    state: PedestrianMotionState,
    params: &PedestrianMotionParams,
) -> Result<(), CoreError> {
    let velocity = state.velocity.validate_finite("velocity")?;
    if velocity.x.hypot(velocity.y) > params.speed_max + 1e-9 {
        return Err(CoreError::InvalidParameter {
            field: "velocity".to_owned(),
            reason: "magnitude exceeds speed_max".to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn validate_vehicle_control(
    entity_id: EntityId,
    control: VehicleControl,
    params: &VehicleKinematicsParams,
) -> Result<(), CoreError> {
    validate_control_bound(
        entity_id,
        "acceleration",
        control.acceleration,
        params.acceleration_min,
        params.acceleration_max,
    )?;
    validate_control_bound(
        entity_id,
        "target_steering_angle",
        control.target_steering_angle,
        -params.steering_angle_max,
        params.steering_angle_max,
    )
}

pub(crate) fn validate_pedestrian_control(
    entity_id: EntityId,
    control: PedestrianControl,
    params: &PedestrianMotionParams,
) -> Result<(), CoreError> {
    let (field, vector, max) = match control {
        PedestrianControl::TargetVelocity(v) => ("target_velocity", v, params.speed_max),
        PedestrianControl::Acceleration(a) => ("acceleration", a, params.acceleration_max),
    };
    vector.validate_finite(field)?;
    let value = vector.x.hypot(vector.y);
    if value > max + 1e-9 {
        return Err(CoreError::ControlOutOfRange {
            entity_id,
            field: field.to_owned(),
            value,
            min: 0.0,
            max,
        });
    }
    Ok(())
}

fn validate_control_bound(
    entity_id: EntityId,
    field: &str,
    value: f64,
    min: f64,
    max: f64,
) -> Result<(), CoreError> {
    ensure_finite(field, value)?;
    if !(min..=max).contains(&value) {
        return Err(CoreError::ControlOutOfRange {
            entity_id,
            field: field.to_owned(),
            value,
            min,
            max,
        });
    }
    Ok(())
}

pub(crate) fn vehicle_velocity(
    yaw: f64,
    state: VehicleMotionState,
    params: &VehicleKinematicsParams,
) -> (Vec3, Vec3) {
    let speed = state.longitudinal_speed;
    let omega = speed * state.steering_angle.tan() / params.wheelbase;
    let offset = omega * params.rear_axle_offset_x;
    let (sin, cos) = yaw.sin_cos();
    (
        Vec3::new(speed * cos + offset * sin, speed * sin - offset * cos, 0.0),
        Vec3::new(0.0, 0.0, omega),
    )
}

/// Advance a vehicle by `dt` seconds using the rear-axle single-track kinematic model.
///
/// Requirements:
/// - Validate `dt > 0` (finite), `substeps >= 1`, and `control` within parameter bounds
///   (return `CoreError::ControlOutOfRange` or `CoreError::NonFiniteValue`; never clamp input).
/// - Integrate in double precision at the rear-axle reference point using midpoint integration
///   over `substeps` sub-intervals.
/// - Update actual `steering_angle` toward `target_steering_angle` respecting `steering_rate_max`.
/// - When speed hits `speed_min` or `speed_max` mid-interval, split the sub-interval at the exact
///   saturation time and integrate the remaining time at the boundary speed.
/// - Transform rear-axle pose and velocity back to the entity geometric center (including the
///   `omega x offset` velocity term when turning).
pub fn step_vehicle_kinematics(
    entity_id: EntityId,
    pose: Pose3,
    state: VehicleMotionState,
    params: &VehicleKinematicsParams,
    control: VehicleControl,
    dt: f64,
    substeps: u32,
) -> Result<VehicleStepOutput, CoreError> {
    validate_dt(dt)?;
    validate_substeps(substeps)?;
    params.validate()?;
    validate_vehicle_control(entity_id, control, params)?;
    pose.validate_finite("pose")?;
    validate_vehicle_state(state, params)?;
    let mut samples = vec![PoseSample { t: 0.0, pose }];
    let mut pose = pose;
    let mut state = state;
    let mut rear = center_to_rear_axle(pose.position.xy(), pose.yaw, params.rear_axle_offset_x);
    let initial_velocity = vehicle_velocity(pose.yaw, state, params).0;
    let mut speed_clamped = false;
    let mut steering_rate_limited = false;
    let mut elapsed = 0.0;
    for substep in 1..=substeps {
        let t = dt * (f64::from(substep) / f64::from(substeps));
        let h = t - elapsed;
        if h == 0.0 {
            continue;
        }
        elapsed = t;
        let start_steering = state.steering_angle;
        let change = control.target_steering_angle - start_steering;
        let limit = params.steering_rate_max * h;
        let end_steering = if change.abs() > limit {
            steering_rate_limited = true;
            start_steering + limit.copysign(change)
        } else {
            control.target_steering_angle
        };
        let initial_speed = state.longitudinal_speed;
        let acceleration = control.acceleration;
        let next_speed = initial_speed + acceleration * h;
        let bounded_speed = next_speed.clamp(params.speed_min, params.speed_max);
        let drive_time = if bounded_speed != next_speed {
            speed_clamped = true;
            (bounded_speed - initial_speed) / acceleration
        } else {
            h
        };
        let split_steering = start_steering + (end_steering - start_steering) * (drive_time / h);
        for (duration, mid_speed, mid_steering) in [
            (
                drive_time,
                0.5 * initial_speed + 0.5 * bounded_speed,
                0.5 * (start_steering + split_steering),
            ),
            (
                h - drive_time,
                bounded_speed,
                0.5 * (split_steering + end_steering),
            ),
        ] {
            if duration > 0.0 {
                let turn = (mid_speed * mid_steering.tan() / params.wheelbase) * duration;
                let (sin, cos) = (pose.yaw + 0.5 * turn).sin_cos();
                rear.x += (mid_speed * cos) * duration;
                rear.y += (mid_speed * sin) * duration;
                pose.yaw = normalize_angle(pose.yaw + turn);
            }
        }
        state.longitudinal_speed = bounded_speed;
        state.steering_angle = end_steering;
        let center = rear_axle_to_center(rear, pose.yaw, params.rear_axle_offset_x);
        pose.position.x = center.x;
        pose.position.y = center.y;
        pose.validate_finite("vehicle_pose")?;
        samples.push(PoseSample { t, pose });
    }
    let (linear_velocity, angular_velocity) = vehicle_velocity(pose.yaw, state, params);
    let acceleration = Vec3::new(
        (linear_velocity.x - initial_velocity.x) / dt,
        (linear_velocity.y - initial_velocity.y) / dt,
        0.0,
    );
    linear_velocity.validate_finite("linear_velocity")?;
    angular_velocity.validate_finite("angular_velocity")?;
    acceleration.validate_finite("acceleration")?;
    Ok(VehicleStepOutput {
        pose,
        linear_velocity,
        angular_velocity,
        acceleration,
        state,
        samples,
        speed_clamped,
        steering_rate_limited,
    })
}

/// Advance a pedestrian by `dt` seconds using bounded planar motion.
///
/// Requirements:
/// - Validate `dt > 0` (finite) and control input finiteness / bounds:
///   - `TargetVelocity(v)`: `v.length() <= params.speed_max` (else `ControlOutOfRange`).
///   - `Acceleration(a)`: `a.length() <= params.acceleration_max` (else `ControlOutOfRange`).
/// - In `TargetVelocity` mode, approach `v` respecting `acceleration_max` and split the interval
///   when target velocity is reached mid-step.
/// - In `Acceleration` mode, integrate with `speed_max` boundary enforcement.
/// - Update yaw toward velocity direction when moving (`speed > 1e-4`), keeping previous yaw when stationary.
pub fn step_pedestrian_motion(
    entity_id: EntityId,
    pose: Pose3,
    state: PedestrianMotionState,
    params: &PedestrianMotionParams,
    control: PedestrianControl,
    dt: f64,
) -> Result<PedestrianStepOutput, CoreError> {
    validate_dt(dt)?;
    params.validate()?;
    validate_pedestrian_control(entity_id, control, params)?;
    pose.validate_finite("pose")?;
    validate_pedestrian_state(state, params)?;

    let initial = state.velocity;
    let (acceleration, drive_time, boundary_velocity) = match control {
        PedestrianControl::TargetVelocity(target) => {
            let change = Vec2::new(target.x - initial.x, target.y - initial.y);
            let distance = change.x.hypot(change.y);
            if distance == 0.0 {
                (Vec2::ZERO, dt, None)
            } else {
                let arrival = distance / params.acceleration_max;
                (
                    Vec2::new(
                        change.x / distance * params.acceleration_max,
                        change.y / distance * params.acceleration_max,
                    ),
                    dt.min(arrival),
                    (arrival <= dt).then_some(target),
                )
            }
        }
        PedestrianControl::Acceleration(acceleration) => {
            let magnitude = acceleration.x.hypot(acceleration.y);
            if magnitude == 0.0 {
                (acceleration, dt, None)
            } else {
                let direction = Vec2::new(acceleration.x / magnitude, acceleration.y / magnitude);
                let along = initial.dot(direction);
                let across = initial.x * direction.y - initial.y * direction.x;
                let limit =
                    (1.0 - (across / params.speed_max).powi(2)).max(0.0).sqrt() * params.speed_max;
                (
                    acceleration,
                    dt.min(((limit - along) / magnitude).max(0.0)),
                    None,
                )
            }
        }
    };
    let velocity = boundary_velocity.unwrap_or_else(|| {
        Vec2::new(
            initial.x + acceleration.x * drive_time,
            initial.y + acceleration.y * drive_time,
        )
    });
    let mut samples = vec![PoseSample { t: 0.0, pose }];
    let mut pose = pose;
    pose.position.x += (0.5 * initial.x + 0.5 * velocity.x) * drive_time;
    pose.position.y += (0.5 * initial.y + 0.5 * velocity.y) * drive_time;
    if velocity.x.hypot(velocity.y) > 1e-4 {
        pose.yaw = normalize_angle(velocity.y.atan2(velocity.x));
    }
    if drive_time > 0.0 && drive_time < dt {
        pose.validate_finite("pedestrian_pose")?;
        samples.push(PoseSample {
            t: drive_time,
            pose,
        });
    }
    pose.position.x += velocity.x * (dt - drive_time);
    pose.position.y += velocity.y * (dt - drive_time);
    pose.validate_finite("pedestrian_pose")?;
    samples.push(PoseSample { t: dt, pose });
    let linear_velocity =
        Vec3::new(velocity.x, velocity.y, 0.0).validate_finite("linear_velocity")?;
    let acceleration = Vec3::new(
        (velocity.x - initial.x) / dt,
        (velocity.y - initial.y) / dt,
        0.0,
    )
    .validate_finite("acceleration")?;
    Ok(PedestrianStepOutput {
        pose,
        linear_velocity,
        acceleration,
        state: PedestrianMotionState { velocity },
        samples,
    })
}
