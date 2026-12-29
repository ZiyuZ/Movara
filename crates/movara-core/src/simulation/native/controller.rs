//! One longitudinal policy per native driver. Road targets, moving leaders
//! and fixed clearances have different semantics. Combine their bounds in
//! acceleration space without ever changing the observed vehicle.
use super::{LongitudinalCause as Cause, RoadPace};
use crate::simulation::{
    AgentAction, BrakeConfig, Vehicle,
    models::{stopping_limit, sumo::Leader},
    traffic::{
        MAX_ACCEL_JERK,
        longitudinal::{Constraints, Response},
    },
};

#[derive(Clone, Copy)]
struct Bound {
    desired: f64,
    safety: f64,
}

impl Bound {
    const OPEN: Self = Self {
        desired: f64::INFINITY,
        safety: f64::INFINITY,
    };
    fn and(self, other: Self) -> Self {
        Self {
            desired: self.desired.min(other.desired),
            safety: self.safety.min(other.safety),
        }
    }
}

struct Controller<'a> {
    input: &'a Constraints,
    speed: f64,
    comfort: f64,
    rise: f64,
}

impl Controller<'_> {
    fn acceleration_to(&self, speed: f64) -> f64 {
        (speed - self.speed) / self.input.dt
    }

    // Collision avoidance remains independent of a driver's service request.
    fn safety(&self, room: f64, other: f64) -> f64 {
        let b = 2.5 * self.input.parameters.comfort_decel * self.input.friction;
        self.acceleration_to(stopping_limit(self.speed, room, other, b, self.input.dt))
    }

    fn following(&self, lead: Leader, desired: f64) -> Bound {
        if !lead.gap.is_finite() {
            return Bound::OPEN;
        }
        let p = self.input.parameters;
        let room = lead.gap - p.min_gap_m;
        let raw = p.compute_idm_acceleration(
            self.speed,
            desired,
            lead.gap,
            self.speed - lead.speed,
            self.input.friction,
        );
        // A cut-in can leave less than the preferred time gap even when
        // speeds match. Restore the headway progressively if both vehicles
        // could still stop, allowing for the leader's own braking ability.
        let run = 0.5 * lead.speed.powi(2) / lead.apparent_decel.max(self.comfort);
        let braking = self.braking_needed(room + run).max(self.comfort);
        Bound {
            desired: raw.max(-braking),
            safety: self.safety(room, lead.speed),
        }
    }

    fn braking_needed(&self, distance: f64) -> f64 {
        let room = distance - self.speed * (self.input.dt + self.rise);
        if self.speed <= 0. {
            0.
        } else if room <= 0. {
            f64::INFINITY
        } else {
            0.5 * self.speed.powi(2) / room
        }
    }

    // A stop line already includes vehicle length and clearance. Solve
    // distance = speed * response + speed² / (2 * service) for the safe
    // approach speed, avoiding cancellation near rest. This target does
    // not have a bumper, a following headway or an IDM desired velocity.
    fn fixed_stop(&self) -> Bound {
        let distance = self.input.stop_distance;
        if !distance.is_finite() {
            return Bound::OPEN;
        }
        let dt = self.input.dt;
        let service = (0.8 * self.comfort).max(0.01);
        let response = 0.85 + dt + self.rise;
        let target =
            2. * distance / (response + (response.powi(2) + 2. * distance / service).sqrt());
        let needed = self.braking_needed(distance);
        let desired = if distance <= 1e-5 {
            self.acceleration_to(0.)
        } else {
            // The target itself falls as the car advances. Its derivative
            // is -v / (response + target/service). Tracking only the
            // instantaneous speed error overshoots at walking speed and
            // produces a final stab of brake pressure.
            let slope = -self.speed / (response + target / service);
            let track = slope + (target - self.speed) / 0.7_f64.max(dt);
            if needed > self.comfort {
                -needed
            } else {
                track.max(-self.comfort)
            }
        };
        Bound {
            desired,
            safety: self.safety(distance, 0.),
        }
    }
}

impl Constraints {
    pub fn native_response(
        &self,
        car: &Vehicle,
        pace: RoadPace,
        brakes: BrakeConfig,
        action: Option<AgentAction>,
    ) -> Response {
        let v = car.speed;
        let dt = self.dt;
        let p = self.parameters;
        let driver = Controller {
            input: self,
            speed: v,
            comfort: (p.comfort_decel * self.friction)
                .min(brakes.physical_limit(self.friction))
                .min(brakes.emergency_decel),
            rise: brakes.brake_response_time_s * (1. - car.brake_fraction),
        };
        // IDM provides free-flow propulsion up to cruise. A road speed
        // reduction belongs solely to the pace regulator. A shorter merge
        // deadline or a scripted speed action still has its own authority.
        let desired = if self.cruise >= self.road_speed && self.intent.is_none() {
            self.cruise.max(v)
        } else {
            self.cruise
        };
        let free = p
            .compute_idm_acceleration(v, desired, f64::INFINITY, 0., self.friction)
            .max(-2.5 * p.comfort_decel * self.friction)
            .min(driver.acceleration_to(desired.max(v - driver.comfort * dt)));
        let following = driver.following(self.primary, desired).and(
            self.adjacent
                .map_or(Bound::OPEN, |lead| driver.following(lead, desired)),
        );
        let stop = driver.fixed_stop();
        let traffic = following.and(stop);
        let next = |accel: f64| (v + accel * dt).max(0.);
        let proposal = action.map_or(free, |a| {
            a.acceleration_mps2
                .clamp(-brakes.emergency_decel, p.max_accel)
                .min(driver.acceleration_to(self.cruise.max(v)))
        });
        let nominal = proposal.min(traffic.desired);
        let road = driver.acceleration_to(pace.next_speed(v, self.road_speed, dt));
        let initial = if action.is_some() {
            Cause::Controller
        } else if self.intent.is_some() {
            Cause::Scenario
        } else if self.cruise < self.road_speed {
            Cause::Maneuver
        } else {
            Cause::Cruise
        };
        // Resolve all limits against the same starting speed. Preserve a
        // deterministic cause on ties for replays and braking diagnostics.
        let (safe, cause) = [
            (proposal, initial),
            (following.desired, Cause::Following),
            (stop.desired, Cause::Stop),
            (road, Cause::RoadSpeed),
            (
                car.positive_accel + MAX_ACCEL_JERK * dt,
                Cause::AccelerationRamp,
            ),
            (
                driver.acceleration_to(self.command_cap(v)),
                if self.recovery {
                    Cause::Maneuver
                } else {
                    Cause::Scenario
                },
            ),
            (traffic.safety, Cause::Safety),
        ]
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap();
        Response {
            cause,
            following_speed: next(free.min(following.desired)),
            nominal_speed: next(nominal),
            requested_speed: next(safe),
            emergency_braking: cause == Cause::Safety && safe < -1.5 * p.comfort_decel,
            stop_travel: f64::INFINITY,
        }
    }
}
