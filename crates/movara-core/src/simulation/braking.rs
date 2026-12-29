//! Flat-road longitudinal motion. Brake pressure is independent of wheel grip.

use super::positive_parameter;
use crate::error::{CoreError, ensure_finite};
use serde::{Deserialize, Serialize};

const GRAVITY: f64 = 9.80665;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrakeConfig {
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub mass_kg: f64,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub max_brake_force_n: f64,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub tire_mu_dry: f64,
    /// Time for a full pressure change in either direction, zero for instantaneous response.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub brake_response_time_s: f64,
    /// Maximum driver request in m/s², before mechanical and grip limits.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub emergency_decel: f64,
}

impl Default for BrakeConfig {
    fn default() -> Self {
        Self {
            mass_kg: 1450.0,
            max_brake_force_n: 12000.0,
            tire_mu_dry: 1.0,
            brake_response_time_s: 0.16,
            emergency_decel: 9.0,
        }
    }
}

impl BrakeConfig {
    pub fn validate(self) -> Result<(), CoreError> {
        positive_parameter("mass_kg", self.mass_kg)?;
        positive_parameter("max_brake_force_n", self.max_brake_force_n)?;
        positive_parameter("tire_mu_dry", self.tire_mu_dry)?;
        positive_parameter("emergency_decel", self.emergency_decel)?;
        ensure_finite("brake_response_time_s", self.brake_response_time_s)?;
        if self.brake_response_time_s < 0.0 {
            return Err(CoreError::InvalidParameter {
                field: "brake_response_time_s".into(),
                reason: "must be nonnegative".into(),
            });
        }
        positive_parameter("mechanical_decel", self.mechanical())?;
        positive_parameter("dry_grip_decel", self.tire_mu_dry * GRAVITY)
    }

    /// Emergency stopping distance at constant grip, including the pressure
    /// ramp. Query the same continuous integrator used by the actual vehicle.
    pub(super) fn stopping_distance(self, friction: f64, speed: f64, pressure: f64) -> Option<f64> {
        self.service_distance(friction, speed, pressure, self.emergency_decel)
    }

    /// Distance to rest for a constant deceleration request. The initial
    /// pressure may already exceed the requested service pressure.
    pub(super) fn service_distance(
        self,
        friction: f64,
        speed: f64,
        pressure: f64,
        decel: f64,
    ) -> Option<f64> {
        if speed == 0.0 {
            return Some(0.0);
        }
        let limit = decel
            .min(self.emergency_decel)
            .min(self.physical_limit(friction));
        if limit <= 0.0 {
            return None;
        }
        let horizon = self.brake_response_time_s + speed / limit;
        if !horizon.is_finite() {
            return None;
        }
        let sample = integrate(self, friction, speed, pressure, -decel, horizon).at(horizon);
        sample.travel_m.is_finite().then_some(sample.travel_m)
    }

    pub(super) fn deceleration(self, pressure: f64, friction: f64) -> f64 {
        (pressure * self.mechanical()).min(self.physical_limit(friction))
    }

    fn mechanical(self) -> f64 {
        self.max_brake_force_n / self.mass_kg
    }

    /// Maximum available braking deceleration in m/s² at the current surface.
    pub fn physical_limit(self, friction: f64) -> f64 {
        self.mechanical().min(self.tire_mu_dry * friction * GRAVITY)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Motion {
    dt: f64,
    speed: f64,
    initial: f64,
    target: f64,
    ramp_s: f64,
    mechanical: f64,
    limit: f64,
    throttle: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sample {
    pub travel_m: f64,
    pub speed: f64,
    pub brake_fraction: f64,
    pub decel_mps2: f64,
    /// First time at rest within this step, including a stationary start.
    pub stop_time_s: Option<f64>,
    /// Largest moving deceleration through the query time, including the left limit at stop.
    pub peak_decel: f64,
}

/// Hold one signed driver request on a constant surface for the duration of a step.
pub(super) fn integrate(
    config: BrakeConfig,
    friction: f64,
    speed: f64,
    brake_fraction: f64,
    requested_accel: f64,
    dt: f64,
) -> Motion {
    debug_assert!((0.0..=1.0).contains(&brake_fraction));
    debug_assert!(speed >= 0.0 && dt >= 0.0 && friction >= 0.0);
    let mechanical = config.mechanical();
    let request = (-requested_accel).clamp(0.0, config.emergency_decel);
    let target = (request / mechanical).min(1.0);
    Motion {
        dt,
        speed,
        initial: brake_fraction,
        target,
        ramp_s: config.brake_response_time_s * (target - brake_fraction).abs(),
        mechanical,
        limit: config.physical_limit(friction),
        throttle: requested_accel.max(0.0),
    }
}

impl Motion {
    /// Integrate min(speed, cap) between two instants. Lateral progress is
    /// limited by time at speed and by distance when crawling. Applying the
    /// cap to a step average would spend time stopped on lateral motion.
    pub(super) fn capped_travel(&self, start: f64, end: f64, cap: f64) -> f64 {
        if start >= end {
            return 0.;
        }
        // Speed can reverse its trend only when propulsion starts.
        if self.throttle > 0. && start < self.ramp_s && self.ramp_s < end {
            return self.capped_travel(start, self.ramp_s, cap)
                + self.capped_travel(self.ramp_s, end, cap);
        }
        let first = self.at(start);
        let last = self.at(end);
        let above = first.speed >= cap;
        if above == (last.speed >= cap) {
            return if above {
                (end - start) * cap
            } else {
                last.travel_m - first.travel_m
            };
        }
        // A crossing is rare. Use the same pressure and grip model as the
        // actual trajectory, including a stop within the pressure ramp.
        let (mut lo, mut hi) = (start, end);
        for _ in 0..30 {
            let mid = (lo + hi) * 0.5;
            if (self.at(mid).speed >= cap) == above {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let at = self.at(lo).travel_m;
        if above {
            (lo - start) * cap + (last.travel_m - at)
        } else {
            (at - first.travel_m) + (end - lo) * cap
        }
    }

    /// Elapsed seconds from the beginning of this step. Queries are independent.
    pub(super) fn at(&self, t: f64) -> Sample {
        debug_assert!((0.0..=self.dt).contains(&t));
        let pressure = if t >= self.ramp_s {
            self.target
        } else {
            self.initial + (self.target - self.initial) * (t / self.ramp_s)
        };
        let end_decel = (pressure * self.mechanical).min(self.limit);
        let mut sample = Sample {
            travel_m: 0.0,
            speed: self.speed,
            brake_fraction: pressure,
            decel_mps2: end_decel,
            stop_time_s: (self.speed == 0.0).then_some(0.0),
            peak_decel: 0.0,
        };

        // A monotone pressure ramp can cross the tire limit at most once.
        let ramp = t.min(self.ramp_s);
        if ramp > 0.0 {
            let start = self.initial * self.mechanical;
            let end = pressure * self.mechanical;
            let mut b = start.min(self.limit);
            let mut elapsed = 0.0;
            if start.min(end) < self.limit && start.max(end) > self.limit {
                elapsed = ramp * ((self.limit - start) / (end - start));
                sample.brake(0.0, elapsed, b, self.limit);
                b = self.limit;
            }
            sample.brake(elapsed, ramp - elapsed, b, end_decel);
        }

        // Release must finish before propulsion can resume.
        if t > ramp {
            let hold = t - ramp;
            if self.throttle > 0.0 {
                sample.travel_m += hold * (sample.speed + 0.5 * self.throttle * hold);
                sample.speed += self.throttle * hold;
            } else {
                sample.brake(ramp, hold, end_decel, end_decel);
            }
        }
        if sample.speed == 0.0 {
            sample.decel_mps2 = 0.0;
        }
        sample.peak_decel = sample.peak_decel.max(sample.decel_mps2);
        sample
    }
}

impl Sample {
    // Integrate b(u) = start + (end - start) u for a normalized interval u ∈ [0, 1].
    fn brake(&mut self, offset: f64, duration: f64, start: f64, end: f64) {
        if self.speed == 0.0 || duration == 0.0 {
            return;
        }
        let loss = 0.5 * (start + end) * duration;
        let mut time = duration;
        let mut final_decel = end;
        let mut final_speed = self.speed - loss;
        // Re-evaluating at the reported root can leave a few ulps of speed.
        // Use relative roundoff so a small but moving speed still coasts.
        if final_speed <= 4.0 * f64::EPSILON * self.speed {
            // b(stop)^2 = b(0)^2 + 2 jerk v(0). Recover time from the
            // mean deceleration to avoid subtracting nearly equal roots.
            final_decel = (start * start + 2.0 * (end - start) * (self.speed / duration))
                .max(0.0)
                .sqrt();
            time = (2.0 * self.speed / (start + final_decel)).min(duration);
            self.stop_time_s = Some(offset + time);
            final_speed = 0.0;
        }
        self.travel_m += time * (self.speed - time * (2.0 * start + final_decel) / 6.0);
        self.peak_decel = self.peak_decel.max(start).max(final_decel);
        self.speed = final_speed;
    }
}
