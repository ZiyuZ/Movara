//! Signed bicycle kinematics at the body centre. Integrate into the candidate
//! vehicle buffer so failed steps never publish a partial driving update.
use super::*;
use crate::contact::PoseSample;
use crate::math::normalize_angle;

use crate::simulation::steering::{MAX_STEER, STEER_RATE};
const GRAVITY: f64 = 9.81;

impl World {
    pub(in crate::simulation) fn drive_ego(
        &self,
        vehicles: &mut [Vehicle],
        cyclists: &mut [Vehicle],
        pedestrians: &mut [Pedestrian],
        dt: f64,
    ) -> Result<(EgoState, Vec<PoseSample>), CoreError> {
        let mut state = self.ego.clone();
        let mut samples = Vec::new();
        if state.mode != ControlMode::ExternalControl {
            return Ok((state, samples));
        }
        let Some(car) = vehicles.iter_mut().find(|v| state.drives(v.id)) else {
            return self.move_active_user(state, cyclists, pedestrians, dt);
        };
        let input = state.control;
        let old_velocity = state.velocity;
        let start_speed = car.speed;
        let brakes = (self.traffic_model() == crate::TrafficModelPreset::MovaraNative).then(|| {
            self.traffic
                .native_drivers
                .get(&car.id)
                .map_or(self.config.native_driver, |driver| driver.config(self))
                .braking
        });
        let (length, width, height) = car.dimensions(self.config);
        let wheelbase = car.wheelbase(length);
        let door_interlock = car.drive_doors(dt, 0.);
        if car.doors.is_some_and(|d| {
            d.fraction[3] == 1.
                || (car.vehicle_model == Some(crate::VehicleModel::HigerA10) && d.fraction[1] == 1.)
        }) && let Some(trip) = &mut state.itinerary
        {
            MotorTrip::manual_call(trip, self.network(), car);
        }
        if car.doors.is_none() {
            state.finish_bus_call();
        }
        let locked = car.accident.is_some() || !self.contacts.ego_contacts.is_empty();
        samples.push(PoseSample {
            t: 0.,
            pose: car.pose,
        });
        if locked || door_interlock {
            state.velocity = Vec3::ZERO;
            state.angular_velocity = Vec3::ZERO;
            car.speed = 0.;
            car.positive_accel = 0.;
            car.realized_acceleration = Vec3::ZERO;
            car.brake_light = true;
            samples.push(PoseSample {
                t: dt,
                pose: car.pose,
            });
            return Ok((state, samples));
        }
        let mut t = 0.;
        while t < dt {
            // Resolve changes of grip and steering inside coarse host steps.
            // Keep sweep chords short on tight turns and at high speeds.
            let h = (dt - t).min(0.001).min(0.03 / car.speed.abs().max(1.));
            if t + h == t {
                return Err(CoreError::InvalidDt { dt });
            }
            let old_speed = car.speed;
            let grip = self.effective_friction_at(car.pose.position);
            let turn = input.steer * MAX_STEER;
            let old_angle = state.steering;
            state.steering += (turn - old_angle).clamp(-STEER_RATE * h, STEER_RATE * h);
            let direction = if input.reverse { -1. } else { 1. };
            let reversing = direction * old_speed < 0.;
            let slope = GRAVITY * car.pose.pitch.sin();
            let pedal = if reversing {
                input.brake.max(input.throttle)
            } else {
                input.brake
            };
            let acceleration = if pedal > 0. || car.brake_fraction > 0. {
                // Hold off propulsion until the previous controller's brake
                // pressure has drained. Signed speed and grade belong to the
                // bicycle model, while pedal travel and grip are shared.
                let decel = if let Some(config) = brakes {
                    let sample = crate::simulation::braking::integrate(
                        config,
                        grip,
                        old_speed.abs(),
                        car.brake_fraction,
                        -pedal * config.emergency_decel,
                        h,
                    )
                    .at(h);
                    car.brake_fraction = sample.brake_fraction;
                    (old_speed.abs() - sample.speed) / h
                } else {
                    pedal * 9. * grip
                };
                -old_speed.signum() * (decel - old_speed.signum() * slope).max(0.)
            } else {
                let power = if input.reverse { 2. } else { 3.8 };
                direction * (power * input.throttle * grip + direction * slope).max(0.)
                    - 0.0015 * old_speed * old_speed.abs()
            };
            let next = old_speed + acceleration * h;
            let stopped = old_speed * next < 0.;
            let moving_time = if stopped {
                -old_speed / acceleration
            } else {
                h
            };
            car.speed = if stopped || (old_speed == 0. && input.brake > 0.) {
                0.
            } else {
                next
            };
            let travel = old_speed.midpoint(car.speed) * moving_time;
            let k = curvature(
                old_angle.midpoint(state.steering),
                wheelbase,
                old_speed,
                grip,
            );
            let yaw_change = k * travel;
            let half = yaw_change * 0.5;
            let chord = if half.abs() < 1e-9 {
                travel
            } else {
                travel * half.sin() / half
            };
            // The tracked point lies midway between the two axles.
            let beta = (k * wheelbase * 0.5).asin();
            let (sin, cos) = (car.pose.yaw + beta + half).sin_cos();
            car.pose.position.x += cos * chord;
            car.pose.position.y += sin * chord;
            car.pose.yaw = normalize_angle(car.pose.yaw + yaw_change);
            if let Some((lane, s)) = self.map.surface_near(car.pose.position) {
                let road = self.network().sample_lane_pose(lane, s)?;
                let delta = car.pose.yaw - road.yaw;
                let grade = -road.pitch.tan();
                let cross = road.roll.tan();
                let (sy, cy) = road.yaw.sin_cos();
                let dx = car.pose.position.x - road.position.x;
                let dy = car.pose.position.y - road.position.y;
                car.pose.position.z =
                    road.position.z + (dx * cy + dy * sy) * grade + (dy * cy - dx * sy) * cross;
                car.pose.pitch = -(grade * delta.cos() + cross * delta.sin()).atan();
                car.pose.roll = (cross * delta.cos() - grade * delta.sin()).atan();
                car.lane_index = lane;
                car.s_along_lane = s;
            } else {
                car.pose.pitch = 0.;
                car.pose.roll = 0.;
            }
            state.angular_velocity.z =
                car.speed * curvature(state.steering, wheelbase, car.speed, grip);
            t += h;
            samples.push(PoseSample { t, pose: car.pose });
        }
        state.blocked = self.map.scenery.clip(
            &mut samples,
            Footprint::Rectangle { length, width },
            height,
            state.blocked,
            self.scenario.event_time,
        );
        if state.blocked.is_some() {
            car.pose = samples.last().unwrap().pose;
            car.speed = 0.;
            state.angular_velocity = Vec3::ZERO;
            if let Some((index, s)) = self.map.surface_near(car.pose.position) {
                car.lane_index = index;
                car.s_along_lane = s;
            }
        }
        if let Some(before) = self.vehicle_by_id(car.id)
            && before.lane_index != car.lane_index
        {
            car.approach =
                self.network()
                    .junction_entry(before.approach, before.lane_index, car.lane_index);
            if let Some(trip) = &mut state.itinerary {
                MotorTrip::follow_manual(trip, car.lane_index);
            }
        }
        let k = curvature(
            state.steering,
            wheelbase,
            car.speed,
            self.effective_friction_at(car.pose.position),
        );
        let beta = (k * wheelbase * 0.5).asin();
        car.steering_angle = state.steering;
        car.course = Some(normalize_angle(car.pose.yaw + beta));
        let (sin, cos) = (car.pose.yaw + beta).sin_cos();
        let vz = car.speed * (car.pose.roll.tan() * beta.sin() - car.pose.pitch.tan() * beta.cos());
        state.velocity = Vec3::new(car.speed * cos, car.speed * sin, vz);
        car.realized_acceleration = Vec3::new(
            (state.velocity.x - old_velocity.x) / dt,
            (state.velocity.y - old_velocity.y) / dt,
            (state.velocity.z - old_velocity.z) / dt,
        );
        car.positive_accel = ((car.speed - start_speed) / dt).max(0.);
        car.brake_light = input.brake > 0. || car.brake_fraction > 0. || state.blocked.is_some();
        car.signal(input.turn_signal);
        Ok((state, samples))
    }
}

// Limit lateral acceleration to the available surface grip.
fn curvature(angle: f64, wheelbase: f64, speed: f64, grip: f64) -> f64 {
    let limit = GRAVITY * grip / speed.powi(2).max(0.01);
    let slip = (angle.tan() * 0.5).atan();
    (2. * slip.sin() / wheelbase).clamp(-limit, limit)
}
