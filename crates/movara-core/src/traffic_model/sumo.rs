//! Deterministic longitudinal laws for a single SUMO-style action step.
//! Distances are bumper-to-bumper, before subtracting the standstill gap.
//! The caller supplies finite nonnegative speeds, positive braking and dt.

use super::{FollowingDecision, TrafficModelParams, TrafficModelPreset, stopping_limit};

// SUMO 1.24.0 subtracts one millimetre before solving for a stop.
const EPS: f64 = 0.001;

pub(super) fn insertion_speed(params: TrafficModelParams, friction: f64, lead: Leader) -> f64 {
    let b = params.comfort_decel * friction;
    let distance =
        lead.gap - params.min_gap_m - EPS + 0.5 * lead.speed.powi(2) / b.max(lead.apparent_decel);
    let bt = b * params.time_headway_s;
    (bt * bt + 2.0 * b * distance.max(0.0)).sqrt() - bt
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    Ballistic,
    SemiImplicitEuler,
}

#[derive(Debug, Clone, Copy)]
pub struct Leader {
    pub gap: f64,
    pub speed: f64,
    pub apparent_decel: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Motion {
    pub speed: f64,
    pub travel: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Driver {
    params: TrafficModelParams,
    friction: f64,
    krauss: bool,
}

impl TrafficModelPreset {
    /// Select the deterministic car-following law. Road rules, driver errors,
    /// collision filters and actuator limits belong to the caller.
    pub fn sumo_driver(self, params: TrafficModelParams, friction: f64) -> Option<Driver> {
        match self {
            Self::Krauss | Self::IdmStandard | Self::IdmCautious | Self::IdmAggressive => {
                Some(Driver {
                    params,
                    friction,
                    krauss: self == Self::Krauss,
                })
            }
            _ => None,
        }
    }
}

impl Integration {
    fn motion(self, speed: f64, end: f64, dt: f64) -> Motion {
        let travel = match self {
            Self::SemiImplicitEuler => end.max(0.0) * dt,
            Self::Ballistic if end < 0.0 => 0.5 * speed * dt * (speed / (speed - end)),
            Self::Ballistic => 0.5 * (speed + end) * dt,
        };
        Motion {
            speed: end.max(0.0),
            travel,
        }
    }

    fn braking_distance(self, speed: f64, b: f64, dt: f64) -> f64 {
        match self {
            Self::Ballistic => 0.5 * speed * speed / b,
            Self::SemiImplicitEuler => {
                // Sum the decreasing post-step speeds while they are positive.
                let n = (speed / (b * dt)).floor();
                n * dt * (speed - 0.5 * (n + 1.0) * b * dt)
            }
        }
    }

    fn stop_bound(self, distance: f64, v: f64, b: f64, tau: f64, dt: f64) -> f64 {
        let d = distance.max(0.0);
        match self {
            Self::Ballistic if d == 0.0 => {
                if v > 0.0 {
                    f64::NEG_INFINITY
                } else {
                    0.0
                }
            }
            Self::Ballistic if d <= 0.5 * v * tau => v - 0.5 * v * v * dt / d,
            Self::Ballistic => {
                // Solve d = tau*(v+w)/2 + w²/(2b), then integrate just dt.
                let half = 0.5 * b * tau;
                let w = (half * half + b * (2.0 * d - v * tau)).sqrt() - half;
                v + (w - v) * dt / tau
            }
            Self::SemiImplicitEuler => {
                // Invert the piecewise linear distance function. Find the
                // interval of length b*dt, then solve for the fractional speed.
                let offset = tau / dt - 0.5;
                let n = ((offset * offset + 2.0 * d / (b * dt * dt)).sqrt() - offset).floor();
                let base = n * b * dt;
                let residual = d - base * (tau + (n - 1.0) * dt * 0.5);
                base + residual / (tau + n * dt)
            }
        }
    }
}

impl Driver {
    pub(crate) fn decision(
        self,
        speed: f64,
        desired: f64,
        leader: Leader,
        stop: bool,
        dt: f64,
    ) -> FollowingDecision {
        let front = leader.gap.is_finite().then_some(leader);
        let motion = self.step(Integration::Ballistic, speed, desired, front, stop, dt);
        let space = if stop {
            leader.gap
        } else {
            leader.gap - self.params.min_gap_m
        };
        FollowingDecision {
            speed: motion.speed,
            emergency_limit: stopping_limit(speed, space, leader.speed, 2.5 * self.braking(), dt),
            stop_travel_m: if motion.speed == 0.0 {
                motion.travel
            } else {
                f64::INFINITY
            },
        }
    }

    fn braking(self) -> f64 {
        self.params.comfort_decel * self.friction
    }

    /// Required bumper gap for a lane change, before tactical adjustments.
    pub fn secure_gap(self, speed: f64, leader_speed: f64, leader_decel: f64) -> f64 {
        let b = self.braking();
        let dynamic = if self.krauss {
            0.5 * (speed.powi(2) / b - leader_speed.powi(2) / b.max(leader_decel))
        } else {
            speed * (speed - leader_speed) / (2.0 * (self.params.max_accel * b).sqrt())
        };
        self.params.min_gap_m + (speed * self.params.time_headway_s + dynamic).max(0.0)
    }

    /// Plan a fall-behind manoeuvre before asking the target follower to help.
    /// LC2013 informLeader, for normal roads without overtaking on the right.
    pub(crate) fn merge_speed(
        self,
        speed: f64,
        remaining: f64,
        seconds: f64,
        front: Option<Leader>,
        dt: f64,
    ) -> f64 {
        let plan = self
            .stop(Integration::Ballistic, speed, speed, remaining, dt)
            .speed;
        let Some(mut lead) = front else { return plan };
        if lead.gap >= self.secure_gap(speed, lead.speed, lead.apparent_decel) {
            return plan;
        }
        // Forecast a mild deceleration of the target leader.
        let next = (lead.speed - dt).max(0.);
        lead.gap += 0.5 * dt * (lead.speed + next - speed - plan);
        lead.speed = next;
        let target = self
            .follow(Integration::Ballistic, speed, speed, Some(lead), dt)
            .speed;
        if target >= speed {
            return plan;
        }
        let b = self.braking();
        let loss = (speed - target).min(b * dt);
        let decel = (loss / seconds).max(7. / 3.6).min(b);
        plan.min((speed - decel * dt).max(0.))
    }

    /// LC2013 getSpeedPreservingSecureGap: the rear gap is sufficient
    /// now, but the joining car is still blocked by its target leader.
    pub(crate) fn preserve_gap_speed(
        self,
        speed: f64,
        cruise: f64,
        joining: Leader,
        plan: f64,
        dt: f64,
    ) -> f64 {
        let next_gap = joining.gap + (plan - speed) * dt;
        let (gap, lower) = if next_gap >= self.secure_gap(speed, plan, joining.apparent_decel) {
            // Leave room for acceleration without requesting a slowdown.
            (next_gap - self.params.max_accel * dt * dt, speed)
        } else {
            (next_gap, (speed - self.braking() * dt).max(0.))
        };
        let lead = Leader {
            gap,
            speed: plan,
            ..joining
        };
        self.follow(Integration::Ballistic, speed, cruise, Some(lead), dt)
            .speed
            .max(lower)
    }

    /// LC2013 informFollower, ballistic update. A feasible gap in one
    /// second permits cooperation, never a lane change on its own.
    pub(crate) fn yield_speed(
        self,
        speed: f64,
        joining: Leader,
        plan: f64,
        seconds: f64,
        dt: f64,
    ) -> Option<f64> {
        let b = self.braking();
        // A faster joining car can clear the follower without braking
        // assistance. Keep LC2013's 10 km/h passing speed advantage.
        const PASS_ADVANTAGE: f64 = 10.0 / 3.6;
        let gain = plan - speed;
        if gain >= PASS_ADVANTAGE
            && gain * seconds > self.secure_gap(speed, plan, joining.apparent_decel) - joining.gap
        {
            return Some(plan - PASS_ADVANTAGE);
        }
        let motion = |v: f64, a: f64, t: f64| Integration::Ballistic.motion(v, v + a * t, t);
        let accel = ((plan - joining.speed) / dt).max(-joining.apparent_decel);
        let after = motion(speed, -b, 1.);
        let gap = joining.gap + motion(joining.speed, accel, 1.).travel - after.travel;
        let required = self.secure_gap(after.speed, plan, joining.apparent_decel);
        let floor = (speed - b * dt).max(0.);
        if gap < required {
            let advantage = joining.speed - speed;
            return (advantage > 0. && advantage * (seconds - 1.) > required - gap)
                .then_some(floor);
        }
        let forecast = |end: f64| joining.gap + 0.5 * dt * (joining.speed + plan - speed - end);
        let follow = |gap| {
            self.follow(
                Integration::Ballistic,
                speed,
                speed,
                Some(Leader {
                    gap,
                    speed: plan,
                    ..joining
                }),
                dt,
            )
            .speed
            .max(floor)
        };
        // Correct the constant-speed estimate once with the follower's
        // own response. If it cannot preserve the gap, use normal braking.
        let next_gap = forecast(follow(forecast(speed)));
        let advice = follow(next_gap);
        Some(
            if next_gap < self.secure_gap(advice, plan, joining.apparent_decel) {
                floor
            } else {
                advice
            },
        )
    }

    /// Advance one action step without random slowdowns. None means free flow.
    pub fn follow(
        self,
        method: Integration,
        speed: f64,
        desired: f64,
        leader: Option<Leader>,
        dt: f64,
    ) -> Motion {
        self.step(method, speed, desired, leader, false, dt)
    }

    /// Stop at the specified travel distance. A stop line has no vehicle length
    /// or standstill gap and uses the action interval as braking horizon.
    pub fn stop(
        self,
        method: Integration,
        speed: f64,
        desired: f64,
        distance: f64,
        dt: f64,
    ) -> Motion {
        let stop = Leader {
            gap: distance,
            speed: 0.0,
            apparent_decel: self.braking(),
        };
        self.step(method, speed, desired, Some(stop), true, dt)
    }

    fn step(
        self,
        method: Integration,
        v: f64,
        desired: f64,
        leader: Option<Leader>,
        stop: bool,
        dt: f64,
    ) -> Motion {
        let b = self.braking();
        let mut params = self.params;
        if stop {
            params.min_gap_m = 0.0;
            // At near-zero speed the IDM dynamic gap vanishes. Finish braking
            // inside the stopping zone rather than alternating between
            // standstill and a fresh acceleration on consecutive ticks.
            if !self.krauss && v <= 0.1 && leader.is_some_and(|l| l.gap <= 0.5) {
                return method.motion(v, v - b * dt, dt);
            }
        }
        let free = v + params.max_accel * dt;
        let candidate = if self.krauss {
            leader
                .map_or(free, |lead| {
                    let gap = lead.gap - params.min_gap_m;
                    let tau = if stop { dt } else { params.time_headway_s };
                    let available =
                        gap + method.braking_distance(lead.speed, b.max(lead.apparent_decel), dt);
                    let safe = if gap < 0.0 {
                        v - 2.5 * b * dt
                    } else {
                        // SUMO's scheduled endPos includes the stop solver's
                        // 1 mm allowance. A real leader retains the allowance.
                        let d = if stop { available } else { available - EPS };
                        method.stop_bound(d, v, b, tau, dt)
                    };
                    if gap > 0.0 && (v - safe) / dt > b + EPS {
                        // Two regimes: leader stops first, or both must be
                        // evaluated with the same stronger braking capability.
                        let required =
                            0.5 * v * v / (gap + 0.5 * lead.speed.powi(2) / lead.apparent_decel);
                        let required = if required > lead.apparent_decel {
                            0.5 * (v * v - lead.speed.powi(2)) / gap
                        } else {
                            required
                        };
                        safe.max(v - (1.2 * required).max(b) * dt)
                    } else {
                        safe
                    }
                })
                .min(free)
        } else {
            let mut gap = leader.map_or(f64::INFINITY, |l| l.gap + if stop { EPS } else { 0.0 });
            let front = leader.map_or(v, |l| l.speed);
            let mut speed = v;
            let steps = (dt / 0.25).round().max(1.0) as usize;
            let h = dt / steps as f64;
            for _ in 0..steps {
                let accel = params.compute_idm_acceleration(
                    speed,
                    desired,
                    gap.max(EPS),
                    speed - front,
                    self.friction,
                );
                speed = (speed + h * accel).max(0.0);
                gap -= (speed - front).max(0.0) * h;
            }
            if stop && leader.is_some_and(|l| l.gap < 0.01) {
                0.0
            } else {
                speed
            }
        };
        let end = candidate.min(desired.max(v - b * dt)).max(v - 2.5 * b * dt);
        let mut result = method.motion(v, end, dt);
        // A fractional stop reconstructs distance from acceleration. Preserve
        // the exact line coordinate when only roundoff separates the two.
        if stop
            && result.speed == 0.0
            && let Some(line) = leader
            && (result.travel - line.gap).abs() <= 8.0 * f64::EPSILON * line.gap
        {
            result.travel = line.gap;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passing_car_can_open_a_gap_without_making_its_follower_brake() {
        let model = TrafficModelPreset::Krauss;
        let driver = model.sumo_driver(model.default_params(), 1.).unwrap();
        // The vehicles still overlap longitudinally on distinct lanes.
        let joining = Leader {
            gap: -1.,
            speed: 10.,
            apparent_decel: 4.5,
        };
        let cap = driver.yield_speed(6., joining, 10., 2., 0.1).unwrap();
        assert!((6.0..10.0).contains(&cap));
        assert!(driver.yield_speed(10., joining, 10., 2., 0.1).is_none());
    }

    #[test]
    fn preserving_an_open_gap_accounts_for_the_joining_cars_planned_slowdown() {
        let model = TrafficModelPreset::Krauss;
        let driver = model.sumo_driver(model.default_params(), 1.).unwrap();
        let joining = Leader {
            gap: driver.secure_gap(8., 8., 4.5),
            speed: 8.,
            apparent_decel: 4.5,
        };
        let coast = driver.preserve_gap_speed(8., 10., joining, 8., 0.1);
        let slow = driver.preserve_gap_speed(8., 10., joining, 7.55, 0.1);
        assert!(coast >= 8.);
        assert!((7.55..8.).contains(&slow));
    }
}
