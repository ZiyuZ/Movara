//! The path describes the axle midpoint. A tangent at this point is the
//! direction of velocity, not the orientation of the vehicle body.
use super::{DirectedLane, Vehicle, World, lane_velocity};
use crate::math::{Pose3, Vec3, normalize_angle};

pub(super) const MAX_STEER: f64 = 0.6;
pub(super) const STEER_RATE: f64 = 1.6;

impl Vehicle {
    pub(super) fn wheelbase(&self, length: f64) -> f64 {
        self.vehicle_model
            .map_or(length * 0.62, |m| m.dimensions().3)
    }

    pub(super) fn travel_pose(&self) -> Pose3 {
        Pose3 {
            yaw: self.course.unwrap_or(self.pose.yaw),
            ..self.pose
        }
    }

    pub(super) fn road_velocity(&self) -> Vec3 {
        lane_velocity(self.travel_pose(), self.speed)
    }

    pub(super) fn yaw_rate(&self, length: f64) -> f64 {
        let Some(course) = self.course else { return 0. };
        2. * self.speed * (course - self.pose.yaw).sin() / self.wheelbase(length)
    }

    /// Recover front tyre angle from the direction of travel at the
    /// midpoint, using the same bicycle geometry as manual control.
    pub(super) fn steer_along(&mut self, yaw: f64, dt: f64) {
        let course = self.pose.yaw;
        self.pose.yaw = yaw;
        self.course = Some(course);
        let (sin, cos) = (course - yaw).sin_cos();
        let target = (2. * sin).atan2(cos).clamp(-MAX_STEER, MAX_STEER);
        self.steering_angle +=
            (target - self.steering_angle).clamp(-STEER_RATE * dt, STEER_RATE * dt);
    }
}

/// Let d be the displacement of the body centre and a half the yaw change.
/// Projecting the rear axle's displacement on the normal to the mean
/// heading gives d_y cos(a) - d_x sin(a) = wheelbase sin(a).
/// This is exact on a steady-radius arc. It also preserves the heading at
/// zero travel, including a stop inside a junction or during a lane change.
pub(super) fn rolling_yaw(from: Pose3, to: Pose3, wheelbase: f64) -> f64 {
    let x = to.position.x - from.position.x;
    let y = to.position.y - from.position.y;
    let (sin, cos) = from.yaw.sin_cos();
    let along = x * cos + y * sin;
    let across = y * cos - x * sin;
    if across.abs() < 1e-12 {
        return from.yaw;
    }
    normalize_angle(from.yaw + 2. * across.atan2(wheelbase + along))
}

impl World {
    /// Driver's route within sight, with the starting station in each
    /// section and the path distance from here to that point. Do not choose
    /// a branch for an undecided driver or follow an upcoming lane change
    /// as if it were a longitudinal connection.
    pub(super) fn driving_sections<'a>(
        &'a self,
        car: &'a Vehicle,
        horizon: f64,
    ) -> impl Iterator<Item = (&'a DirectedLane, f64, f64)> + 'a {
        let net = &self.map.network;
        let path = car.motor_trip().map(|t| t.remaining()).unwrap_or_default();
        let mut lane = &net.driving_lanes[car.lane_index];
        let mut from = car.s_along_lane;
        let mut approach = car.approach;
        let mut offset = 0.;
        // Bound even a chain of very short or degenerate connectors.
        (0..8).map_while(move |hop| {
            if hop > 0 {
                offset += (lane.length - from).max(0.);
                if offset >= horizon {
                    return None;
                }
                let planned = if path.get(hop - 1) == Some(&lane.index) {
                    path.get(hop).copied()
                } else if hop == 1 {
                    car.planned_successor
                } else {
                    None
                };
                let mut candidates = net.motor_successors_from(lane, approach);
                let next = if let Some(n) = planned {
                    candidates.find(|&candidate| candidate == n)?
                } else {
                    candidates.next().filter(|_| candidates.next().is_none())?
                };
                approach = net.next_approach(approach, lane.index, next);
                lane = &net.driving_lanes[next];
                from = 0.;
            }
            Some((lane, from, offset))
        })
    }

    /// Advance the observed body over the driver's selected route. A
    /// connector can end before the far zebra. Continue onto the exit
    /// lane but never choose a branch on behalf of an undecided driver.
    pub(super) fn driving_preview(
        &self,
        car: &Vehicle,
        horizon: f64,
        spacing: f64,
    ) -> Vec<(f64, Pose3)> {
        let net = &self.map.network;
        let mut previous = car.pose;
        let wheelbase = car.wheelbase(car.dimensions(self.config).0);
        let mut samples = vec![(0., previous)];
        for (lane, from, traveled) in self.driving_sections(car, horizon) {
            let run = (lane.length - from).min(horizon - traveled);
            let count = (run / spacing).ceil().max(0.) as usize;
            for k in 1..=count {
                let advance = run * k as f64 / count as f64;
                let s = (from + advance).min(lane.length);
                let Ok(mut pose) = net.sample_lane_pose(lane.index, s) else {
                    return samples;
                };
                if let Some(offset) = car.lateral
                    && offset.active(lane.index, s)
                {
                    offset.apply(&mut pose, s);
                }
                pose.yaw = rolling_yaw(previous, pose, wheelbase);
                samples.push((traveled + advance, pose));
                previous = pose;
            }
        }
        samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ControlMode, EgoControl, RoadNetwork, TrafficModelPreset, VehicleModel, World, WorldConfig,
        parse_xodr,
    };

    // A tangent joins a 13 m radius arc without a transition spiral. Steering
    // must still wind on and unwind continuously for an imported road.
    fn corner(preset: TrafficModelPreset, model: VehicleModel) -> World {
        let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="a" length="100" junction="-1"><planView>
        <geometry s="0" x="0" y="0" hdg="0" length="30"><line/></geometry>
        <geometry s="30" x="30" y="0" hdg="0" length="18.84955592153876"><arc curvature="0.08333333333333333"/></geometry>
        <geometry s="48.84955592153876" x="42" y="12" hdg="1.5707963267948966" length="51.15044407846124"><line/></geometry>
        </planView><lanes><laneSection s="0"><right>
        <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes></road></OpenDRIVE>"#;
        let net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 2.).unwrap();
        let pose = net.sample_lane_pose(0, 17.).unwrap();
        let mut w = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 1,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                traffic_model: preset,
                ..Default::default()
            },
            723,
        )
        .unwrap();
        let v = &mut w.traffic.vehicles[0];
        v.pose = pose;
        v.s_along_lane = 17.;
        v.speed = 5.;
        v.vehicle_model = Some(model);
        w
    }

    #[test]
    fn rolling_vehicle_steers_into_a_corner_then_unwinds() {
        for preset in [
            TrafficModelPreset::IdmStandard,
            TrafficModelPreset::MovaraNative,
        ] {
            for model in [VehicleModel::Xingyuan, VehicleModel::HigerA10] {
                let mut w = corner(preset, model);
                let dt = 0.05;
                let mut peak = 0_f64;
                for _ in 0..400 {
                    let old = w.entity_snapshots()[0];
                    w.step(dt).unwrap();
                    let v = w.entity_snapshots()[0];
                    let rate = normalize_angle(v.pose.yaw - old.pose.yaw) / dt;
                    assert!(
                        (rate - old.angular_velocity.z).abs() < 0.085,
                        "{model:?} {rate} {}",
                        old.angular_velocity.z
                    );
                    assert!(
                        (v.steering_angle - old.steering_angle).abs() <= STEER_RATE * dt + 1e-10
                    );
                    assert!(v.steering_angle.abs() <= MAX_STEER);
                    let h = v.linear_velocity.y.atan2(v.linear_velocity.x);
                    if v.pose.yaw > 0.1 && v.pose.yaw < 1.3 {
                        assert!(h > v.pose.yaw);
                        assert!(v.angular_velocity.z > 0.);
                    }
                    peak = peak.max(v.steering_angle);
                    if v.pose.position.y > 32. {
                        assert!(v.steering_angle.abs() < 0.003);
                        assert!((v.pose.yaw - std::f64::consts::FRAC_PI_2).abs() < 0.003);
                        break;
                    }
                }
                let expected = (2. * (model.dimensions().3 / 27.5).asin().tan()).atan();
                assert!(
                    (peak - expected).abs() < 0.006,
                    "{model:?} {peak} vs {expected}"
                );
                assert!(w.vehicles()[0].pose.position.y > 32.);
            }
        }
    }

    #[test]
    fn taking_the_wheel_mid_corner_preserves_the_lock_and_velocity() {
        let mut w = corner(TrafficModelPreset::MovaraNative, VehicleModel::HigerA10);
        for _ in 0..240 {
            w.step(0.05).unwrap();
            if w.vehicles()[0].pose.yaw > 0.51 {
                break;
            }
        }
        let auto = w.entity_snapshots()[0];
        assert!(auto.steering_angle > 0.3);
        w.set_ego_control_mode(auto.id, ControlMode::ExternalControl)
            .unwrap();
        let handoff = w.entity_snapshots()[0];
        assert_eq!(auto.steering_angle, handoff.steering_angle);
        assert_eq!(auto.pose, handoff.pose);
        assert_eq!(auto.linear_velocity, handoff.linear_velocity);
        assert_eq!(auto.angular_velocity, handoff.angular_velocity);
        w.set_ego_control(EgoControl {
            steer: auto.steering_angle / MAX_STEER,
            ..Default::default()
        })
        .unwrap();
        w.step(0.05).unwrap();
        let held = w.entity_snapshots()[0];
        assert!((held.steering_angle - auto.steering_angle).abs() < 1e-8);
        assert!((held.angular_velocity.z - auto.angular_velocity.z).abs() < 0.003);
        w.set_ego_control_mode(auto.id, ControlMode::CoreRuleCruise)
            .unwrap();
        let returned = w.entity_snapshots()[0];
        assert_eq!(held.steering_angle, returned.steering_angle);
        assert_eq!(held.pose.yaw, returned.pose.yaw);
        w.step(0.05).unwrap();
        assert!(w.vehicles()[0].pose.yaw > returned.pose.yaw);
    }
}
