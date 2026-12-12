//! CARLA 1.0 longitudinal motion planner and pedal controller, in SI units.
//! The lane simulator supplies hazard geometry and integrates the resulting pedals.
use serde::{Deserialize, Serialize};

/// A per-actor speed override, using the units of the Traffic Manager Python API.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Speed {
    /// A positive percentage reduces speed. 100 or higher requests a stop.
    Percentage(f64),
    KilometersPerHour(f64),
}

impl Speed {
    pub fn target(self, limit_mps: f64) -> f64 {
        match self {
            Self::Percentage(percent) => limit_mps * (1.0 - percent / 100.0).max(0.0),
            Self::KilometersPerHour(speed) => speed.max(0.0) / 3.6,
        }
    }
}

/// MotionPlanStage::GetLandmarkTargetVelocity, CARLA 1.0.
/// Every landmark interpolates from the same unconstrained target.
pub(crate) fn landmark_speed(target: f64, minimum: f64, distance: f64) -> f64 {
    let horizon = 3.5 * target;
    if target <= minimum || distance < 0. || distance >= horizon {
        return target;
    }
    minimum + (target - minimum) * (distance / horizon)
}

/// The output of the collision stage, projected onto the controlled vehicle's heading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hazard {
    pub margin_m: f64,
    pub relative_speed_mps: f64,
    pub projected_speed_mps: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Default, Serialize)]
pub struct Control {
    pub target_mps: f64,
    pub reference_mps: f32,
    pub throttle: f32,
    pub brake: f32,
    pub emergency: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Controller {
    last: Option<Control>,
    deviation: f32,
    collision_lock: Option<CollisionLock>,
    brake_pressure: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CollisionLock {
    id: u64,
    first_gap: f64,
    gap: f64,
}

impl Controller {
    pub fn last(&self) -> Option<Control> {
        self.last
    }

    /// Project a lead vehicle onto a straight lane and integrate the pedals
    /// with Movara's kinematic response. Return free following and actual speed.
    pub(crate) fn drive(
        &mut self,
        v: f64,
        target: f64,
        (gap, speed, id): (f64, f64, u64),
        stop: f64,
        params: crate::traffic_model::TrafficModelParams,
        dt: f64,
    ) -> (f64, f64) {
        let margin = params.min_gap_m.max(0.5);
        let tracked = self.collision_lock.filter(|lock| lock.id == id);
        let reach = tracked
            .filter(|lock| lock.gap + 4.0 - lock.first_gap < 10.0)
            .map_or(2.5 + (0.36 * v).powi(2), |lock| lock.gap + 4.0)
            .max(margin);
        // Approximate the overlap of two moving path envelopes on a lane.
        // Bound the extra reach by CARLA's diagonal detection padding for
        // its 4.9 m reference vehicle. A parked lead contributes no sweep.
        let padding = 4.9 * (std::f64::consts::SQRT_2 - 1.0);
        let sweep = (0.36 * speed.min(v).max(0.0)).powi(2).min(padding);
        let projected_gap = gap - 0.1 * (v - speed).max(0.0);
        self.collision_lock = (projected_gap <= reach + sweep).then_some(CollisionLock {
            id,
            first_gap: tracked.map_or(gap, |lock| lock.first_gap),
            gap,
        });
        let hazard = self.collision_lock.is_some().then_some(Hazard {
            margin_m: (gap - margin).max(0.0),
            relative_speed_mps: (speed - v).abs(),
            projected_speed_mps: speed,
        });
        // Model both pressure buildup and release when switching pedals.
        let previous_brake = self.brake_pressure;
        let change = dt / 0.16;
        let pressure = |control: Control| {
            f64::from(control.brake).clamp(previous_brake - change, previous_brake + change)
        };
        let integrate = |control: Control| {
            // Ignore the derivative kick when the vehicle has come to rest.
            if v == 0.0 && control.target_mps == 0.0 {
                return 0.0;
            }
            let throttle = f64::from(control.throttle);
            let drive = (4.0 * throttle).min(params.max_accel);
            let drag = 0.12 + 0.002 * v * v;
            let coast = if control.brake == 0.0 {
                0.05 * v * (1.0 - 2.0 * throttle).max(0.0)
            } else {
                0.0
            };
            let decel = 3.05 * params.comfort_decel * pressure(control).min(0.85);
            (v + (drive - drag - coast - decel) * dt).max(0.0)
        };
        let approach = (2.0 * params.comfort_decel * stop.max(0.0)).sqrt();
        // Preserve PID history exactly once, even when collecting diagnostics.
        let following = (approach < target || stop <= 0.05).then(|| {
            let mut preview = *self;
            integrate(preview.step(v, target, hazard, false, dt))
        });
        let command = self.step(v, target.min(approach), hazard, stop <= 0.05, dt);
        self.brake_pressure = pressure(command);
        let actual = integrate(command);
        (following.unwrap_or(actual), actual)
    }

    /// Execute one synchronous TM decision. A stop request supersedes collision following.
    pub fn step(
        &mut self,
        speed: f64,
        limit: f64,
        obstacle: Option<Hazard>,
        stop: bool,
        dt: f64,
    ) -> Control {
        let mut emergency = stop;
        let mut target = limit;
        if let Some(h) = obstacle.filter(|_| !stop) {
            let moving = h.relative_speed_mps > 0.001;
            emergency = h.margin_m < 0.2 || (moving && h.margin_m <= 0.2);
            if moving && !emergency {
                let follow = if h.margin_m > 2.0 * speed + 2.0 {
                    h.projected_speed_mps
                } else {
                    h.projected_speed_mps.max(12.0 / 3.6)
                };
                target = limit.min(follow.max(0.92 * speed));
            }
        }
        let previous = self.last.unwrap_or_default();
        let period = if self.last.is_none() {
            0.05
        } else {
            (dt as f32).clamp(0.01, 0.2)
        };
        let v = speed as f32;
        let goal = target as f32;
        let start = if emergency { v } else { previous.reference_mps };
        let reference = (start + 2.0 * period).max(v).min(goal).min(v + 0.15 * goal);
        let error = (reference - v) / goal.max(0.001);
        let (kp, kd) = if speed > 60.0 / 3.6 {
            (20.0, 0.01)
        } else {
            (12.0, 0.02)
        };
        let effort = kp * error
            + 0.05 * (error + self.deviation) * period
            + kd * (error - self.deviation) / period;
        self.deviation = error;
        let mut throttle = effort.clamp(0.0, 0.85);
        let mut brake = (-effort).clamp(0.0, 0.7);
        if emergency {
            throttle = 0.0;
            brake = 1.0;
        } else {
            if v < 2.0 {
                throttle = throttle.min(previous.throttle + 1.7 * period);
            }
            if throttle > 0.0 && (throttle - previous.throttle).abs() < 0.01 {
                throttle = previous.throttle;
            }
            if brake > 0.0 && (brake - previous.brake).abs() < 0.01 {
                brake = previous.brake;
            }
        }
        let control = Control {
            target_mps: target,
            reference_mps: reference,
            throttle,
            brake,
            emergency,
        };
        self.last = Some(control);
        control
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landmark_envelope_is_continuous_and_never_accelerates() {
        assert_eq!(landmark_speed(10., 4., 35.), 10.);
        assert_eq!(landmark_speed(10., 4., 17.5), 7.);
        assert_eq!(landmark_speed(10., 4., 0.), 4.);
        assert_eq!(landmark_speed(10., 4., -1.), 10.);
        assert_eq!(landmark_speed(2., 4., 0.), 2.);
        assert_eq!(landmark_speed(0., 0., 0.), 0.);
    }

    #[test]
    fn hazard_response_and_stop_precedence() {
        let hazard = Hazard {
            margin_m: 5.0,
            relative_speed_mps: 10.0,
            projected_speed_mps: 0.0,
        };
        let mut planner = Controller::default();
        let c = planner.step(10.0, 13.0, Some(hazard), false, 0.05);
        assert!((c.target_mps - 9.2).abs() < 1e-6);
        assert!(!c.emergency);
        let c = planner.step(3.0, 13.0, Some(hazard), false, 0.05);
        assert_eq!(c.target_mps, 12.0 / 3.6);
        let c = planner.step(
            3.0,
            13.0,
            Some(Hazard {
                margin_m: 0.1,
                ..hazard
            }),
            false,
            0.05,
        );
        assert!(c.emergency);
        assert_eq!((c.throttle, c.brake), (0.0, 1.0));
        let c = planner.step(3.0, 13.0, Some(hazard), true, 0.05);
        assert_eq!(c.target_mps, 13.0);
        assert!(c.emergency);
    }
}
