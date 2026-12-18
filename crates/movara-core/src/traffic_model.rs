//! Longitudinal car-following models for OpenDRIVE traffic.

pub mod sumo;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<usize>,
    pub style: DriverStyle,
    pub speed_scale: f64,
    pub headway_scale: f64,
    pub accel_scale: f64,
    pub reaction_delay_s: f64,
}

impl Default for DriverProfile {
    fn default() -> Self {
        Self {
            class: None,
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
        class: None,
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
    MovaraNative,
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
    /// A supplied value replaces the runtime density target. Omission preserves it.
    #[serde(default)]
    pub target_vehicle_count: Option<usize>,
    #[serde(default = "default_dawdle")]
    pub dawdle: f64,
    #[serde(default = "default_leader_decel_est")]
    pub leader_decel_est: f64,
    #[serde(default)]
    pub speed_diff_pct: f64,
    #[serde(default = "default_lane_change_aggression")]
    pub lane_change_aggression: f64,
}

const fn default_dawdle() -> f64 {
    0.15
}
const fn default_leader_decel_est() -> f64 {
    3.5
}
const fn default_lane_change_aggression() -> f64 {
    1.0
}

impl Default for TrafficModelParams {
    fn default() -> Self {
        TrafficModelPreset::default().default_params()
    }
}

impl TrafficModelParams {
    pub(crate) fn validate(self) -> Result<(), CoreError> {
        if let Some(count) = self.target_vehicle_count
            && !(2..=80).contains(&count)
        {
            return Err(CoreError::InvalidParameter {
                field: "target_vehicle_count".to_owned(),
                reason: format!("{count} must be in [2, 80]"),
            });
        }
        for (field, value, min, max) in [
            ("time_headway_s", self.time_headway_s, 0.4, 4.0),
            ("min_gap_m", self.min_gap_m, 0.8, 8.0),
            ("max_accel", self.max_accel, 0.5, 6.0),
            ("comfort_decel", self.comfort_decel, 1.0, 8.0),
            ("ignore_lights_ratio", self.ignore_lights_ratio, 0.0, 1.0),
            ("dawdle", self.dawdle, 0.0, 1.0),
            ("leader_decel_est", self.leader_decel_est, 1.0, 8.0),
            ("speed_diff_pct", self.speed_diff_pct, -0.30, 0.40),
            (
                "lane_change_aggression",
                self.lane_change_aggression,
                0.2,
                2.5,
            ),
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
            Self::MovaraNative => "MovaraNative",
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
            Self::CarlaTm => (0.85, 2.0, 2.7, 3.8),
            Self::MovaraNative => (1.5, 2.0, 1.8, 2.8),
        };
        TrafficModelParams {
            time_headway_s,
            min_gap_m,
            max_accel,
            comfort_decel,
            keep_clear: true,
            target_vehicle_count: None,
            dawdle: default_dawdle(),
            leader_decel_est: default_leader_decel_est(),
            speed_diff_pct: 0.0,
            lane_change_aggression: if matches!(self, Self::CarlaTm) {
                1.4
            } else {
                default_lane_change_aggression()
            },
            ignore_lights_ratio: 0.0,
        }
    }

    /// Speed at the end of a positive step for a bumper-to-bumper gap and a given leader speed.
    /// CarlaTm starts with a fresh controller. Use OpenWorldTraffic for sustained PID history.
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
        let decision = self.following_decision(
            params,
            speed,
            desired_speed,
            (gap, leader_speed),
            friction_scale,
            dt,
        );
        decision.speed.min(decision.emergency_limit)
    }

    pub(crate) fn following_decision(
        self,
        params: TrafficModelParams,
        speed: f64,
        desired_speed: f64,
        (gap, leader_speed): (f64, f64),
        friction_scale: f64,
        dt: f64,
    ) -> FollowingDecision {
        let braking = params.comfort_decel * friction_scale;
        if let Some(driver) = self.sumo_driver(params, friction_scale) {
            return driver.decision(
                speed,
                desired_speed,
                sumo::Leader {
                    gap,
                    speed: leader_speed,
                    apparent_decel: braking,
                },
                false,
                dt,
            );
        }
        if self == Self::CarlaTm {
            let (_, next) = crate::carla_tm::Controller::default().drive(
                speed,
                desired_speed,
                (gap, leader_speed, 0),
                f64::INFINITY,
                TrafficModelParams {
                    comfort_decel: braking,
                    ..params
                },
                dt,
            );
            return FollowingDecision {
                speed: next,
                stop_travel_m: f64::INFINITY,
                emergency_limit: stopping_limit(
                    speed,
                    gap - params.min_gap_m,
                    leader_speed,
                    2.5 * braking,
                    dt,
                ),
            };
        }
        let acceleration = self.acceleration(
            params,
            speed,
            desired_speed,
            gap,
            leader_speed,
            friction_scale,
        );
        let cruise_limit = desired_speed.max(speed - braking * dt);
        FollowingDecision {
            speed: (speed + acceleration * dt).max(0.0).min(cruise_limit),
            stop_travel_m: f64::INFINITY,
            emergency_limit: stopping_limit(
                speed,
                gap - params.min_gap_m,
                leader_speed,
                2.5 * braking,
                dt,
            ),
        }
    }

    pub(crate) fn spawn_speed(
        self,
        params: TrafficModelParams,
        cruise: f64,
        leader: sumo::Leader,
        friction_scale: f64,
    ) -> f64 {
        // Use a braking-distance bound for spawn admission before the first PID tick.
        if matches!(self, Self::Krauss | Self::CarlaTm) {
            return cruise.min(sumo::insertion_speed(params, friction_scale, leader));
        }
        // Solve for the highest speed that requires no initial braking.
        // Use the same law as subsequent decisions.
        let mut low = 0.0;
        let mut high = cruise;
        for _ in 0..36 {
            let speed = (low + high) * 0.5;
            if self.acceleration(
                params,
                speed,
                cruise,
                leader.gap,
                leader.speed,
                friction_scale,
            ) >= 0.0
            {
                low = speed;
            } else {
                high = speed;
            }
        }
        low
    }

    fn acceleration(
        self,
        params: TrafficModelParams,
        speed: f64,
        desired_speed: f64,
        gap: f64,
        leader_speed: f64,
        friction_scale: f64,
    ) -> f64 {
        let braking = params.comfort_decel * friction_scale;
        let reaction = params.time_headway_s;
        match self {
            Self::CarlaTm => unreachable!("Traffic Manager integrates pedal commands"),
            Self::Krauss => unreachable!("Krauss solves for speed and travel together"),
            Self::Gipps => {
                let ratio = if desired_speed > 0.0 {
                    (speed / desired_speed).min(1.0)
                } else {
                    1.0
                };
                let free = 2.5 * params.max_accel * (1.0 - ratio) * (0.025 + ratio).sqrt();
                let leader_braking = params.leader_decel_est * friction_scale;
                let radicand = (braking * reaction).powi(2)
                    + braking
                        * (2.0 * (gap - params.min_gap_m).max(0.0) - speed * reaction
                            + leader_speed.powi(2) / leader_braking);
                let safe = -braking * reaction + radicand.max(0.0).sqrt();
                free.min(params.max_accel)
                    .min((safe.max(0.0) - speed) / reaction)
            }
            Self::IdmStandard | Self::IdmCautious | Self::IdmAggressive | Self::MovaraNative => {
                let acceleration = params.compute_idm_acceleration(
                    speed,
                    desired_speed,
                    gap,
                    speed - leader_speed,
                    friction_scale,
                );
                acceleration.max(-2.5 * braking)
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
            (desired_gap / gap.max(0.001)).powi(2)
        };
        self.max_accel * (1.0 - (speed / desired_speed).powi(4) - interaction)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FollowingDecision {
    pub speed: f64,
    pub emergency_limit: f64,
    pub stop_travel_m: f64,
}

impl FollowingDecision {
    pub fn combine(self, other: Self) -> Self {
        Self {
            speed: self.speed.min(other.speed),
            emergency_limit: self.emergency_limit.min(other.emergency_limit),
            stop_travel_m: self.stop_travel_m.min(other.stop_travel_m),
        }
    }
}

// Assume both vehicles can brake at b. Reserve the leader's stopping distance
// plus usable space for this tick's trapezoidal travel and subsequent braking:
// (v + u) dt / 2 + u² / (2b) <= D. If the initial state is already outside
// this envelope, request the deceleration needed to stop within D immediately.
pub(crate) fn stopping_limit(v: f64, space: f64, leader: f64, b: f64, dt: f64) -> f64 {
    if space.is_infinite() {
        return f64::INFINITY;
    }
    let distance = space.max(0.0) + leader.powi(2) / (2.0 * b);
    if distance <= 0.0 {
        return 0.0;
    }
    if v * v > 2.0 * b * distance {
        return (v - v * v / (2.0 * distance) * dt).max(0.0);
    }
    let half = 0.5 * b * dt;
    ((half * half + b * (2.0 * distance - v * dt))
        .max(0.0)
        .sqrt()
        - half)
        .max(0.0)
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
            "MovaraNative" => Ok(Self::MovaraNative),
            _ => Err(CoreError::InvalidParameter {
                field: "traffic_model".to_owned(),
                reason: format!("unknown preset {name:?}"),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODELS: [TrafficModelPreset; 5] = [
        TrafficModelPreset::IdmStandard,
        TrafficModelPreset::Krauss,
        TrafficModelPreset::Gipps,
        TrafficModelPreset::CarlaTm,
        TrafficModelPreset::MovaraNative,
    ];

    #[test]
    fn dense_following_and_free_flow_acceleration_are_tick_independent() {
        for model in MODELS {
            for (speed, gap, leader) in [(11.0, 9.6, 11.0), (3.0, f64::INFINITY, 0.0)] {
                let acceleration =
                    |dt| (model.next_speed(speed, 11.0, gap, leader, 1.0, dt) - speed) / dt;
                let reference = acceleration(0.2);
                // With no PID history, a moving vehicle starts at its observed
                // speed and coasts for the first tick. Subsequent ticks ramp up.
                assert!(if model == TrafficModelPreset::CarlaTm {
                    (reference + 0.12 + 0.002 * speed * speed + 0.05 * speed).abs() < 1e-9
                } else if gap.is_finite() {
                    reference < 0.0
                } else {
                    reference > 0.0
                });
                for dt in [0.001, 0.01, 0.02, 0.05, 0.1] {
                    assert!((acceleration(dt) - reference).abs() < 1e-9, "{model:?}");
                }
            }
        }
    }

    #[test]
    fn braking_leader_preserves_net_clearance_without_geometry_clipping() {
        for model in MODELS {
            let margin = model.default_params().min_gap_m;
            for dt in [0.01_f64, 0.02, 0.05, 0.1, 0.2] {
                let (mut speed, mut leader, mut gap) = (13.0_f64, 13.0_f64, 18.0);
                for _ in 0..(15.0 / dt).round() as usize {
                    let next = model.next_speed(speed, 15.0, gap, leader, 0.68, dt);
                    let next_leader = (leader - 6.0 * dt).max(0.0);
                    gap += (leader + next_leader - speed - next) * dt * 0.5;
                    // Last fractional stop tick uses a full trapezoid.
                    assert!(gap >= margin - 0.05, "{model:?} dt={dt} gap={gap}");
                    (speed, leader) = (next, next_leader);
                }
                assert!(
                    speed < 0.05 && gap < margin + 0.1,
                    "{model:?} {dt} {gap} {speed}"
                );
            }
        }
    }

    #[test]
    fn infeasible_stationary_obstacle_requests_required_braking() {
        for model in MODELS {
            let gap = model.default_params().min_gap_m + 4.0;
            for dt in [0.01, 0.02, 0.1, 0.2] {
                let next = model.next_speed(12.0, 12.0, gap, 0.0, 1.0, dt);
                assert!((next - (12.0 - 18.0 * dt)).abs() < 1e-9, "{model:?}");
            }
        }
    }

    #[test]
    fn validates_density_and_model_parameter_ranges() {
        let defaults = TrafficModelParams::default();
        for count in [2, 80] {
            TrafficModelParams {
                target_vehicle_count: Some(count),
                ..defaults
            }
            .validate()
            .unwrap();
        }
        for count in [1, 81] {
            assert!(
                TrafficModelParams {
                    target_vehicle_count: Some(count),
                    ..defaults
                }
                .validate()
                .is_err()
            );
        }
        type SetParameter = fn(&mut TrafficModelParams, f64);
        let fields: [(SetParameter, f64, f64); 4] = [
            (|p, v| p.dawdle = v, 0.0, 1.0),
            (|p, v| p.leader_decel_est = v, 1.0, 8.0),
            (|p, v| p.speed_diff_pct = v, -0.30, 0.40),
            (|p, v| p.lane_change_aggression = v, 0.2, 2.5),
        ];
        for (set, min, max) in fields {
            for value in [min, max, min - 0.01, max + 0.01, f64::NAN, f64::INFINITY] {
                let mut params = defaults;
                set(&mut params, value);
                assert_eq!(
                    params.validate().is_ok(),
                    (min..=max).contains(&value),
                    "{params:?}"
                );
            }
        }
    }

    #[test]
    fn gipps_estimated_leader_braking_changes_safe_following_speed() {
        let model = TrafficModelPreset::Gipps;
        let speed = |estimate| {
            let params = TrafficModelParams {
                leader_decel_est: estimate,
                ..model.default_params()
            };
            model.next_speed_with_params(params, 8.0, 13.0, (9.0, 4.0), 0.68, 0.2)
        };
        assert!(speed(1.0) > speed(3.5));
        assert!(speed(3.5) > speed(8.0));
    }
}

/// A population shares a model and road rules. Each driver keeps one sample
/// for its lifetime, independent of route choices and admission retries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriverClass {
    pub name: String,
    pub share: f64,
    pub style: DriverStyle,
    pub speed_scale: f64,
    pub headway_scale: f64,
    pub accel_scale: f64,
    pub reaction_delay_s: f64,
    pub variation: f64,
}
pub fn validate_driver_classes(classes: &[DriverClass]) -> Result<(), CoreError> {
    if classes.is_empty() {
        return Ok(());
    }
    let mut names = std::collections::BTreeSet::new();
    let mut sum = 0.;
    for c in classes {
        if c.name.trim().is_empty()
            || !names.insert(c.name.trim())
            || !(0.0..=1.).contains(&c.share)
            || !(0.0..=0.9).contains(&c.variation)
            || !(0.0..=3.).contains(&c.reaction_delay_s)
            || [c.speed_scale, c.headway_scale, c.accel_scale]
                .iter()
                .any(|v| !(0.1..=4.).contains(v))
        {
            return Err(crate::road_layout::parameter_error(
                "drivers",
                "Invalid driver type or duplicate name",
            ));
        }
        sum += c.share;
    }
    if (sum - 1.).abs() > 1e-7 {
        return Err(crate::road_layout::parameter_error(
            "drivers",
            "Driver shares must total 100%",
        ));
    }
    Ok(())
}
#[derive(Debug, Clone)]
pub(crate) struct DriverMix {
    pub classes: Vec<DriverClass>,
    pub seed: u64,
}
impl DriverMix {
    pub fn assign(&self, id: u64, heterogeneity: f64) -> (u64, DriverProfile) {
        if self.classes.is_empty() {
            return (id, sample_driver_profile(id, heterogeneity));
        }
        let mut rng = DeterministicRng::from_seed_and_entity(self.seed ^ 0x445249564552, id);
        let mut draw = rng.next_f64();
        let (i, c) = self
            .classes
            .iter()
            .enumerate()
            .find(|(_, c)| {
                draw -= c.share;
                draw < 0.
            })
            .unwrap_or_else(|| {
                self.classes
                    .iter()
                    .enumerate()
                    .rfind(|(_, c)| c.share > 0.)
                    .unwrap()
            });
        let mut sample =
            |center: f64| center * (1. + c.variation * (rng.next_f64() - rng.next_f64()));
        (
            id,
            DriverProfile {
                class: Some(i),
                style: c.style,
                speed_scale: sample(c.speed_scale),
                headway_scale: sample(c.headway_scale),
                accel_scale: sample(c.accel_scale),
                reaction_delay_s: sample(c.reaction_delay_s),
            },
        )
    }
}
