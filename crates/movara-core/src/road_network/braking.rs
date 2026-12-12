//! Flat-road longitudinal motion. Brake pressure is independent of wheel grip.

use super::positive_parameter;
use crate::error::{CoreError, ensure_finite};
use serde::{Deserialize, Serialize};

const GRAVITY: f64 = 9.80665;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrakeConfig {
    pub mass_kg: f64,
    pub max_brake_force_n: f64,
    pub tire_mu_dry: f64,
    /// Time for a full pressure change in either direction, zero for instantaneous response.
    pub brake_response_time_s: f64,
    /// Maximum driver request in m/s², before mechanical and grip limits.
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
        if speed == 0.0 {
            return Some(0.0);
        }
        let limit = self.emergency_decel.min(self.physical_limit(friction));
        if limit <= 0.0 {
            return None;
        }
        let horizon = self.brake_response_time_s + speed / limit;
        if !horizon.is_finite() {
            return None;
        }
        let sample = integrate(
            self,
            friction,
            speed,
            pressure,
            -self.emergency_decel,
            horizon,
        )
        .at(horizon);
        sample.travel_m.is_finite().then_some(sample.travel_m)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-10, "{actual} != {expected}");
    }

    fn reference(response: f64) -> BrakeConfig {
        BrakeConfig {
            mass_kg: 1500.0,
            brake_response_time_s: response,
            ..BrakeConfig::default()
        }
    }

    #[test]
    fn physical_limits_and_validation() {
        let dry = BrakeConfig::default();
        dry.validate().unwrap();
        close(dry.physical_limit(1.0), 12000.0 / 1450.0);
        let heavy = BrakeConfig {
            mass_kg: 2400.0,
            ..dry
        };
        close(heavy.physical_limit(1.0), 5.0);
        for car in [dry, heavy] {
            close(car.physical_limit(0.4), 0.4 * GRAVITY);
        }
        reference(0.0).validate().unwrap();
        for bad in [
            BrakeConfig {
                mass_kg: 0.0,
                ..dry
            },
            BrakeConfig {
                max_brake_force_n: f64::INFINITY,
                ..dry
            },
            BrakeConfig {
                tire_mu_dry: -1.0,
                ..dry
            },
            BrakeConfig {
                emergency_decel: 0.0,
                ..dry
            },
            reference(-0.01),
            reference(f64::NAN),
        ] {
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn design_stop_and_contact_examples() {
        let car = reference(0.0);
        let immediate = integrate(car, 1.0, 12.0, 0.0, -18.0, 3.0);
        let stop = immediate.at(3.0);
        close(stop.stop_time_s.unwrap(), 1.5);
        close(stop.travel_m, 9.0);
        close(stop.speed, 0.0);
        close(stop.peak_decel, 8.0);
        close(stop.decel_mps2, 0.0);
        let waiting = integrate(car, 1.0, 12.0, 0.0, 0.0, 0.5).at(0.5);
        close(waiting.travel_m, 6.0);
        let delayed = immediate.at((12.0 - 48.0_f64.sqrt()) / 8.0);
        close(waiting.travel_m + delayed.travel_m, 12.0);
        close(delayed.speed, 48.0_f64.sqrt());
        let low_grip =
            integrate(car, 5.0 / GRAVITY, 12.0, 0.0, -18.0, 3.0).at((12.0 - 24.0_f64.sqrt()) / 5.0);
        close(low_grip.travel_m, 12.0);
        close(low_grip.speed, 24.0_f64.sqrt());
        assert_eq!(low_grip.stop_time_s, None);
    }

    #[test]
    fn driver_limit_controls_pressure_before_surface_limit() {
        let car = BrakeConfig {
            emergency_decel: 6.0,
            ..reference(1.0)
        };
        let build = integrate(car, 4.0 / GRAVITY, 12.0, 0.0, -18.0, 1.0);
        let end = build.at(1.0);
        close(end.brake_fraction, 0.75);
        close(end.decel_mps2, 4.0);
        close(end.speed, 9.0);
        close(end.travel_m, 12.0 - 7.0 / 6.0);
        close(build.at(0.25).decel_mps2, 2.0);
        let dry = integrate(car, 1.0, end.speed, end.brake_fraction, -18.0, 0.1);
        close(dry.at(0.0).decel_mps2, 6.0);
        close(dry.at(0.1).speed, 8.4);
    }

    #[test]
    fn throttle_waits_for_pressure_release_even_when_grip_limited() {
        let release = integrate(reference(1.0), 4.0 / GRAVITY, 12.0, 1.0, 2.0, 1.5);
        close(release.at(0.5).speed, 10.0);
        close(release.at(0.75).brake_fraction, 0.25);
        close(release.at(0.75).decel_mps2, 2.0);
        close(release.at(1.0).speed, 9.0);
        close(release.at(1.5).speed, 10.0);
        close(release.at(1.5).travel_m, 12.0 - 11.0 / 6.0 + 4.75);
    }

    #[test]
    fn ramp_stops_at_zero_without_a_stationary_peak() {
        let build = integrate(reference(1.0), 1.0, 1.0, 0.0, -9.0, 2.0);
        let stop = build.at(2.0);
        close(stop.stop_time_s.unwrap(), 0.5);
        close(stop.travel_m, 1.0 / 3.0);
        close(stop.peak_decel, 4.0);
        close(stop.decel_mps2, 0.0);
        close(stop.brake_fraction, 1.0);
        let hold = integrate(reference(1.0), 1.0, 0.0, 1.0, -9.0, 2.0).at(2.0);
        close(hold.peak_decel, 0.0);
        close(hold.speed, 0.0);
        let release = integrate(reference(1.0), 1.0, 1.0, 1.0, 2.0, 1.5);
        close(release.at(1.0).stop_time_s.unwrap(), 1.0 - 0.75_f64.sqrt());
        close(release.at(1.0).speed, 0.0);
        close(release.at(1.5).speed, 1.0);
        close(release.at(1.5).travel_m - release.at(1.0).travel_m, 0.25);
    }

    #[test]
    fn querying_the_stop_root_returns_the_stationary_state() {
        let motion = integrate(reference(1.0), 1.0, 0.7, 0.0, -8.0, 1.0);
        let end = motion.at(1.0);
        let stop = motion.at(end.stop_time_s.unwrap());
        assert_eq!(stop.speed, 0.0);
        assert_eq!(stop.decel_mps2, 0.0);
        close(stop.travel_m, end.travel_m);
        close(stop.peak_decel, end.peak_decel);
        let coasting = integrate(reference(1.0), 1.0, 1e-16, 0.0, 0.0, 1.0);
        assert_eq!(coasting.at(1.0).speed, 1e-16);
    }

    #[test]
    fn arbitrary_queries_agree_with_uneven_step_subdivision() {
        let config = BrakeConfig::default();
        for (speed, pressure, request) in [
            (12.0, 0.0, -9.0),
            (0.02, 0.0, -8.0),
            (1.0, 1.0, 2.5),
            (0.1, 1.0, 2.5),
            (8.0, 0.95, -2.0),
        ] {
            let motion = integrate(config, 0.47, speed, pressure, request, 4.0);
            let mut state = motion.at(0.0);
            let mut time = 0.0;
            let mut travel = 0.0;
            let mut peak = 0.0_f64;
            for dt in [0.013, 0.077, 0.003, 0.04, 0.2, 0.198, 0.7, 1.75] {
                state =
                    integrate(config, 0.47, state.speed, state.brake_fraction, request, dt).at(dt);
                time += dt;
                travel += state.travel_m;
                peak = peak.max(state.peak_decel);
                let direct = motion.at(time);
                close(travel, direct.travel_m);
                close(state.speed, direct.speed);
                close(state.brake_fraction, direct.brake_fraction);
                close(state.decel_mps2, direct.decel_mps2);
                close(peak, direct.peak_decel);
            }
        }
    }
}
