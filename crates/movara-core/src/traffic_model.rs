//! Longitudinal car-following models for OpenDRIVE traffic.

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, ensure_finite};
use crate::math::DeterministicRng;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriverStyle {
    Cautious,
    Standard,
    Aggressive,
    SlowReaction,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DriverProfile {
    pub style: DriverStyle,
    pub speed_scale: f64,
    pub headway_scale: f64,
    pub accel_scale: f64,
    pub reaction_delay_s: f64,
}

impl Default for DriverProfile {
    fn default() -> Self {
        Self {
            style: DriverStyle::Standard,
            speed_scale: 1.0,
            headway_scale: 1.0,
            accel_scale: 1.0,
            reaction_delay_s: 0.0,
        }
    }
}

/// Sample from the vehicle ID alone so routing and spawn RNG streams stay independent.
/// The caller supplies a validated heterogeneity in `[0, 1]`.
pub fn sample_driver_profile(vehicle_id: u64, heterogeneity: f64) -> DriverProfile {
    if heterogeneity == 0.0 {
        return DriverProfile::default();
    }
    let mut rng = DeterministicRng::from_seed_and_entity(0, vehicle_id);
    let draw = rng.next_f64();
    let (style, speed, headway, accel, delay) = if draw < 0.25 {
        (DriverStyle::Cautious, 0.86, 1.35, 0.82, 0.0)
    } else if draw < 0.65 {
        return DriverProfile::default();
    } else if draw < 0.85 {
        (DriverStyle::Aggressive, 1.14, 0.72, 1.25, 0.0)
    } else {
        (
            DriverStyle::SlowReaction,
            0.94,
            1.20,
            0.90,
            rng.next_range_f64(0.45, 0.75),
        )
    };
    DriverProfile {
        style,
        speed_scale: 1.0 + (speed - 1.0) * heterogeneity,
        headway_scale: 1.0 + (headway - 1.0) * heterogeneity,
        accel_scale: 1.0 + (accel - 1.0) * heterogeneity,
        reaction_delay_s: delay * heterogeneity,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrafficModelPreset {
    #[default]
    #[serde(alias = "Idm")]
    IdmStandard,
    IdmCautious,
    IdmAggressive,
    Krauss,
    Gipps,
    CarlaTm,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IdmParameters {
    pub time_headway_s: f64,
    pub minimum_gap_m: f64,
    pub acceleration_mps2: f64,
    pub braking_mps2: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrafficModelParams {
    pub time_headway_s: f64,
    pub min_gap_m: f64,
    pub max_accel: f64,
    pub comfort_decel: f64,
    pub keep_clear: bool,
    #[serde(default)]
    pub ignore_lights_ratio: f64,
}

impl Default for TrafficModelParams {
    fn default() -> Self {
        TrafficModelPreset::default().default_params()
    }
}

impl TrafficModelParams {
    pub(crate) fn validate(self) -> Result<(), CoreError> {
        for (field, value, min, max) in [
            ("time_headway_s", self.time_headway_s, 0.4, 4.0),
            ("min_gap_m", self.min_gap_m, 0.8, 8.0),
            ("max_accel", self.max_accel, 0.5, 6.0),
            ("comfort_decel", self.comfort_decel, 1.0, 8.0),
            ("ignore_lights_ratio", self.ignore_lights_ratio, 0.0, 1.0),
        ] {
            ensure_finite(field, value)?;
            if !(min..=max).contains(&value) {
                return Err(CoreError::InvalidParameter {
                    field: field.to_owned(),
                    reason: format!("{value} must be in [{min}, {max}]"),
                });
            }
        }
        Ok(())
    }
}

impl TrafficModelPreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IdmStandard => "IdmStandard",
            Self::IdmCautious => "IdmCautious",
            Self::IdmAggressive => "IdmAggressive",
            Self::Krauss => "Krauss",
            Self::Gipps => "Gipps",
            Self::CarlaTm => "CarlaTm",
        }
    }

    pub const fn parameters(self) -> IdmParameters {
        let params = self.default_params();
        IdmParameters {
            time_headway_s: params.time_headway_s,
            minimum_gap_m: params.min_gap_m,
            acceleration_mps2: params.max_accel,
            braking_mps2: params.comfort_decel,
        }
    }

    pub const fn default_params(self) -> TrafficModelParams {
        let (time_headway_s, min_gap_m, max_accel, comfort_decel) = match self {
            Self::IdmStandard => (1.4, 2.5, 2.0, 3.0),
            Self::IdmCautious => (2.0, 3.2, 1.6, 2.6),
            Self::IdmAggressive => (0.9, 1.8, 2.8, 3.8),
            Self::Krauss => (1.0, 2.5, 2.4, 4.5),
            // Use the original Gipps calibration relationship b = 2a.
            Self::Gipps => (1.0, 2.5, 1.6, 3.2),
            Self::CarlaTm => (0.85, 1.8, 2.7, 3.8),
        };
        TrafficModelParams {
            time_headway_s,
            min_gap_m,
            max_accel,
            comfort_decel,
            keep_clear: true,
            ignore_lights_ratio: if matches!(self, Self::CarlaTm) {
                0.08
            } else {
                0.0
            },
        }
    }

    /// Speed at the end of a positive step for a bumper-to-bumper gap and a given leader speed.
    /// An infinite gap represents free flow. Minimizing this speed across leaders also
    /// minimizes the implied acceleration, since the starting speed and step are shared.
    pub fn next_speed(
        self,
        speed: f64,
        desired_speed: f64,
        gap: f64,
        leader_speed: f64,
        friction_scale: f64,
        dt: f64,
    ) -> f64 {
        self.next_speed_with_params(
            self.default_params(),
            speed,
            desired_speed,
            (gap, leader_speed),
            friction_scale,
            dt,
        )
    }

    pub(crate) fn next_speed_with_params(
        self,
        params: TrafficModelParams,
        speed: f64,
        desired_speed: f64,
        (gap, leader_speed): (f64, f64),
        friction_scale: f64,
        dt: f64,
    ) -> f64 {
        let braking = params.comfort_decel * friction_scale;
        let reaction = params.time_headway_s;
        match self {
            Self::CarlaTm => {
                let usable_gap = (gap - params.min_gap_m).max(0.0);
                let closing = (speed - leader_speed).max(0.0);
                let following_target =
                    leader_speed + (usable_gap - speed * reaction) / reaction - 0.45 * closing;
                let target = desired_speed.min(following_target.max(0.0));
                let acceleration = (1.4 * (target - speed)).clamp(-braking, params.max_accel);
                let emergency_envelope = (leader_speed.powi(2) + 2.0 * braking * usable_gap).sqrt();
                (speed + acceleration * dt).max(0.0).min(emergency_envelope)
            }
            Self::Krauss => {
                let usable_gap = gap - params.min_gap_m;
                let safe = leader_speed
                    + (usable_gap - leader_speed * reaction)
                        / ((speed + leader_speed) / (2.0 * braking) + reaction);
                desired_speed
                    .min(speed + params.max_accel * dt)
                    .min(safe.max(0.0))
            }
            Self::Gipps => {
                if desired_speed == 0.0 {
                    return 0.0;
                }
                let ratio = speed / desired_speed;
                // The free-flow envelope is a speed change over one reaction
                // interval. Apply its acceleration over the actual tick.
                let acceleration = 2.5 * params.max_accel * (1.0 - ratio) * (0.025 + ratio).sqrt();
                let accelerated = speed + acceleration.min(params.max_accel) * dt;
                let leader_braking = 3.5 * friction_scale;
                let radicand = (braking * reaction).powi(2)
                    + braking
                        * (2.0 * (gap - params.min_gap_m).max(0.0) - speed * reaction
                            + leader_speed.powi(2) / leader_braking);
                let safe = -braking * reaction + radicand.max(0.0).sqrt();
                desired_speed.min(accelerated).min(safe).max(0.0)
            }
            Self::IdmStandard | Self::IdmCautious | Self::IdmAggressive => {
                let acceleration = params.compute_idm_acceleration(
                    speed,
                    desired_speed,
                    gap,
                    speed - leader_speed,
                    friction_scale,
                );
                (speed + acceleration.max(-2.5 * braking) * dt).max(0.0)
            }
        }
    }

    /// Positive `closing_speed` means the follower is approaching its leader.
    /// Use an infinite `gap` for free-flow acceleration.
    pub fn compute_idm_acceleration(
        self,
        speed: f64,
        desired_speed: f64,
        gap: f64,
        closing_speed: f64,
        friction_scale: f64,
    ) -> f64 {
        self.default_params().compute_idm_acceleration(
            speed,
            desired_speed,
            gap,
            closing_speed,
            friction_scale,
        )
    }
}

impl TrafficModelParams {
    pub(crate) fn compute_idm_acceleration(
        self,
        speed: f64,
        desired_speed: f64,
        gap: f64,
        closing_speed: f64,
        friction_scale: f64,
    ) -> f64 {
        let braking = self.comfort_decel * friction_scale;
        if desired_speed == 0.0 {
            return if speed > 0.0 { -braking } else { 0.0 };
        }
        let interaction = if gap == f64::INFINITY {
            0.0
        } else {
            let closing = speed * closing_speed / (2.0 * (self.max_accel * braking).sqrt());
            let desired_gap = self.min_gap_m + (speed * self.time_headway_s + closing).max(0.0);
            (desired_gap / gap.max(0.1)).powi(2)
        };
        self.max_accel * (1.0 - (speed / desired_speed).powi(4) - interaction)
    }
}

impl FromStr for TrafficModelPreset {
    type Err = CoreError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "Idm" | "IdmStandard" => Ok(Self::IdmStandard),
            "IdmCautious" => Ok(Self::IdmCautious),
            "IdmAggressive" => Ok(Self::IdmAggressive),
            "Krauss" => Ok(Self::Krauss),
            "Gipps" => Ok(Self::Gipps),
            "CarlaTm" => Ok(Self::CarlaTm),
            _ => Err(CoreError::InvalidParameter {
                field: "traffic_model".to_owned(),
                reason: format!("unknown preset {name:?}"),
            }),
        }
    }
}
