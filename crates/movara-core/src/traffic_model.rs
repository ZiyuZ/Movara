//! Longitudinal Intelligent Driver Model for OpenDRIVE traffic.

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrafficModelPreset {
    #[default]
    IdmStandard,
    IdmCautious,
    IdmAggressive,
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
        }
    }

    pub const fn parameters(self) -> IdmParameters {
        let (time_headway_s, minimum_gap_m, acceleration_mps2, braking_mps2) = match self {
            Self::IdmStandard => (1.4, 2.5, 2.0, 3.0),
            Self::IdmCautious => (2.0, 3.2, 1.6, 2.6),
            Self::IdmAggressive => (0.9, 1.8, 2.8, 3.8),
        };
        IdmParameters {
            time_headway_s,
            minimum_gap_m,
            acceleration_mps2,
            braking_mps2,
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
            _ => Err(CoreError::InvalidParameter {
                field: "traffic_model".to_owned(),
                reason: format!("unknown preset {name:?}"),
            }),
        }
    }
}
