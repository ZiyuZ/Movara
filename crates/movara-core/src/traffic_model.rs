//! Longitudinal car-following models for OpenDRIVE traffic.

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrafficModelPreset {
    #[default]
    IdmStandard,
    IdmCautious,
    IdmAggressive,
    Krauss,
    Gipps,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IdmParameters {
    pub time_headway_s: f64,
    pub minimum_gap_m: f64,
    pub acceleration_mps2: f64,
    pub braking_mps2: f64,
}

impl TrafficModelPreset {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IdmStandard => "IdmStandard",
            Self::IdmCautious => "IdmCautious",
            Self::IdmAggressive => "IdmAggressive",
            Self::Krauss => "Krauss",
            Self::Gipps => "Gipps",
        }
    }

    pub const fn parameters(self) -> IdmParameters {
        let (time_headway_s, minimum_gap_m, acceleration_mps2, braking_mps2) = match self {
            Self::IdmStandard => (1.4, 2.5, 2.0, 3.0),
            Self::IdmCautious => (2.0, 3.2, 1.6, 2.6),
            Self::IdmAggressive => (0.9, 1.8, 2.8, 3.8),
            Self::Krauss => (1.0, 2.5, 2.4, 4.5),
            // Use the original Gipps calibration relationship b = 2a.
            Self::Gipps => (1.0, 2.5, 1.6, 3.2),
        };
        IdmParameters {
            time_headway_s,
            minimum_gap_m,
            acceleration_mps2,
            braking_mps2,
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
        let params = self.parameters();
        let braking = params.braking_mps2 * friction_scale;
        let reaction = params.time_headway_s;
        match self {
            Self::Krauss => {
                let usable_gap = gap - params.minimum_gap_m;
                let safe = leader_speed
                    + (usable_gap - leader_speed * reaction)
                        / ((speed + leader_speed) / (2.0 * braking) + reaction);
                desired_speed
                    .min(speed + params.acceleration_mps2 * dt)
                    .min(safe.max(0.0))
            }
            Self::Gipps => {
                if desired_speed == 0.0 {
                    return 0.0;
                }
                let ratio = speed / desired_speed;
                let accelerated = speed
                    + 2.5
                        * params.acceleration_mps2
                        * reaction
                        * (1.0 - ratio)
                        * (0.025 + ratio).sqrt();
                let leader_braking = 3.5 * friction_scale;
                let radicand = (braking * reaction).powi(2)
                    + braking
                        * (2.0 * (gap - params.minimum_gap_m).max(0.0) - speed * reaction
                            + leader_speed.powi(2) / leader_braking);
                let safe = -braking * reaction + radicand.max(0.0).sqrt();
                desired_speed.min(accelerated).min(safe).max(0.0)
            }
            Self::IdmStandard | Self::IdmCautious | Self::IdmAggressive => {
                let acceleration = self.compute_idm_acceleration(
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
        let params = self.parameters();
        let braking = params.braking_mps2 * friction_scale;
        if desired_speed == 0.0 {
            return if speed > 0.0 { -braking } else { 0.0 };
        }
        let interaction = if gap == f64::INFINITY {
            0.0
        } else {
            let closing =
                speed * closing_speed / (2.0 * (params.acceleration_mps2 * braking).sqrt());
            let desired_gap =
                params.minimum_gap_m + (speed * params.time_headway_s + closing).max(0.0);
            (desired_gap / gap.max(0.1)).powi(2)
        };
        params.acceleration_mps2 * (1.0 - (speed / desired_speed).powi(4) - interaction)
    }
}

impl FromStr for TrafficModelPreset {
    type Err = CoreError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "IdmStandard" => Ok(Self::IdmStandard),
            "IdmCautious" => Ok(Self::IdmCautious),
            "IdmAggressive" => Ok(Self::IdmAggressive),
            "Krauss" => Ok(Self::Krauss),
            "Gipps" => Ok(Self::Gipps),
            _ => Err(CoreError::InvalidParameter {
                field: "traffic_model".to_owned(),
                reason: format!("unknown preset {name:?}"),
            }),
        }
    }
}
