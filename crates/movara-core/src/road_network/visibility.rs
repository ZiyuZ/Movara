//! Instantaneous geometric visibility, independent of sampling and reaction time.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use super::{NetworkPedestrian, NetworkVehicle, OpenWorldTraffic, positive_parameter};
use crate::opendrive::parameter_error;
use crate::{CoreError, Pose3, RoadHazard, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerceptionConfig {
    pub range_m: f64,
    /// Full horizontal angle centered on the vehicle's heading.
    pub fov_rad: f64,
    /// Zero samples every simulation step.
    pub sample_period_s: f64,
    pub reaction_delay_s: f64,
}

impl Default for PerceptionConfig {
    fn default() -> Self {
        Self {
            range_m: 120.0,
            fov_rad: TAU,
            sample_period_s: 0.0,
            reaction_delay_s: 0.0,
        }
    }
}

impl PerceptionConfig {
    pub fn validate(self) -> Result<(), CoreError> {
        positive_parameter("range_m", self.range_m)?;
        if !(self.fov_rad > 0.0 && self.fov_rad <= TAU) {
            return Err(parameter_error(
                "fov_rad",
                "expected a full angle in (0, 2π]",
            ));
        }
        for (field, value) in [
            ("sample_period_s", self.sample_period_s),
            ("reaction_delay_s", self.reaction_delay_s),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(parameter_error(field, "must be finite and nonnegative"));
            }
        }
        Ok(())
    }
}

fn torso(pedestrian: &NetworkPedestrian) -> Vec3 {
    let mut point = pedestrian.pose.position;
    point.z += 0.6 * pedestrian.height();
    point
}

/// Closest point in the horizontal footprint of a yaw-aligned box.
fn closest_xy(pose: Pose3, length: f64, width: f64, point: Vec3) -> Vec3 {
    let (sin, cos) = pose.yaw.sin_cos();
    let dx = point.x - pose.position.x;
    let dy = point.y - pose.position.y;
    let x = (dx * cos + dy * sin).clamp(-0.5 * length, 0.5 * length);
    let y = (dy * cos - dx * sin).clamp(-0.5 * width, 0.5 * width);
    Vec3::new(
        pose.position.x + x * cos - y * sin,
        pose.position.y + x * sin + y * cos,
        pose.position.z,
    )
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Sight {
    pub visible: bool,
    pub occluder_id: Option<u64>,
}

/// Index the actual OpenDRIVE light locations on each controlled approach.
/// A ground-level marker denotes a pole base. Only a missing binding warrants
/// a virtual light at the lane end; an occluded real light stays occluded.
pub(super) fn signal_samples(network: &super::RoadNetwork) -> Result<Vec<Vec<Vec3>>, CoreError> {
    let mut points = vec![Vec::new(); network.driving_lanes.len()];
    for light in network
        .signals
        .iter()
        .filter(|l| l.dynamic && l.signal_group.is_some())
    {
        for (index, road_s) in light.placements() {
            let lane = network
                .driving_lanes
                .get(index)
                .ok_or_else(|| parameter_error("signal.lane_indices", "unknown signal lane"))?;
            let station = (road_s - lane.road_s_start) * lane.road_s_direction;
            if lane.signal_junction_id.is_none()
                || !(0.5 * lane.length..=lane.length + 1e-6).contains(&station)
            {
                continue;
            }
            let surface = network
                .sample_lane_pose(index, station.min(lane.length))?
                .position;
            let mut point = light.position;
            if point.z - surface.z < 1.5 {
                point.z = surface.z + 3.0;
            }
            points[index].push(point);
        }
    }
    for lane in &network.driving_lanes {
        if lane.signal_junction_id.is_some() && points[lane.index].is_empty() {
            let mut point = network.sample_lane_pose(lane.index, lane.length)?.position;
            point.z += 3.0;
            points[lane.index].push(point);
        }
    }
    Ok(points)
}

impl OpenWorldTraffic {
    fn eye(&self, driver: &NetworkVehicle) -> Vec3 {
        let mut point = driver.pose.position;
        point.z += 0.8 * driver.dimensions(self.config).2;
        point
    }

    pub(super) fn can_observe(
        &self,
        driver: &NetworkVehicle,
        target: Vec3,
        target_id: Option<u64>,
        config: PerceptionConfig,
    ) -> bool {
        self.visible_sample(driver, target, target_id, self.eye(driver), config)
            .visible
    }

    pub(super) fn observes_pedestrian(
        &self,
        driver: &NetworkVehicle,
        target: &NetworkPedestrian,
        config: PerceptionConfig,
    ) -> Sight {
        self.visible_sample(
            driver,
            torso(target),
            Some(target.id),
            self.eye(driver),
            config,
        )
    }

    pub(super) fn observes_vehicle(
        &self,
        driver: &NetworkVehicle,
        target: &NetworkVehicle,
        config: PerceptionConfig,
    ) -> Sight {
        if driver.id == target.id {
            return Sight::default();
        }
        self.observes_body(
            driver,
            target.pose,
            target.dimensions(self.config),
            target.id,
            config,
        )
    }

    pub(super) fn observes_hazard(
        &self,
        driver: &NetworkVehicle,
        target: &RoadHazard,
        config: PerceptionConfig,
    ) -> Sight {
        self.observes_body(
            driver,
            target.pose,
            (target.length, target.width, target.height),
            target.id,
            config,
        )
    }

    fn observes_body(
        &self,
        driver: &NetworkVehicle,
        pose: Pose3,
        (length, width, height): (f64, f64, f64),
        id: u64,
        config: PerceptionConfig,
    ) -> Sight {
        // Range is bumper-to-bumper on a straight lane. Keep the eye inside
        // the car for occlusion and bearing, including targets at its flank.
        let mut sample = closest_xy(pose, length, width, driver.pose.position);
        sample.z += 0.8 * height;
        let (l, w, h) = driver.dimensions(self.config);
        let mut origin = closest_xy(driver.pose, l, w, sample);
        origin.z = sample.z.clamp(origin.z, origin.z + h);
        self.visible_sample(driver, sample, Some(id), origin, config)
    }

    fn visible_sample(
        &self,
        driver: &NetworkVehicle,
        target: Vec3,
        target_id: Option<u64>,
        origin: Vec3,
        config: PerceptionConfig,
    ) -> Sight {
        let range = config.range_m.min(self.environment.fog_visibility_m);
        let distance = (target.x - origin.x)
            .hypot(target.y - origin.y)
            .hypot(target.z - origin.z);
        if !distance.is_finite() || distance > range + 1e-9 {
            return Sight::default();
        }
        let eye = self.eye(driver);
        if config.fov_rad < TAU {
            let (sin, cos) = driver.pose.yaw.sin_cos();
            let dx = target.x - eye.x;
            let dy = target.y - eye.y;
            let angle = (dy * cos - dx * sin).atan2(dx * cos + dy * sin);
            if (dx != 0.0 || dy != 0.0) && angle.abs() > config.fov_rad * 0.5 + 1e-12 {
                return Sight::default();
            }
        }
        let mut hits = self.occluders(driver.id, eye, target, target_id);
        // Coverage probes only need a yes/no answer. Actor diagnostics also
        // identify the nearest blocker, with a stable tie-break for equal depth.
        let occluder_id = if target_id.is_some() {
            hits.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        } else {
            hits.next()
        }
        .map(|(_, id)| id);
        Sight {
            visible: occluder_id.is_none(),
            occluder_id,
        }
    }

    /// Return the first motor vehicle blocking the sightline to a pedestrian.
    /// Both IDs must refer to current actors. A clear segment returns `None`.
    pub fn pedestrian_occluder_by_id(
        &self,
        vehicle_id: u64,
        pedestrian_id: u64,
    ) -> Result<Option<u64>, CoreError> {
        let vehicle = self
            .vehicles
            .iter()
            .find(|v| v.id == vehicle_id)
            .ok_or_else(|| parameter_error("vehicle_id", "expected a motor vehicle"))?;
        let pedestrian = self
            .pedestrians
            .iter()
            .find(|p| p.id == pedestrian_id)
            .ok_or_else(|| parameter_error("pedestrian_id", "expected a pedestrian"))?;
        Ok(self.pedestrian_occluder(vehicle, pedestrian))
    }

    pub(super) fn pedestrian_occluder(
        &self,
        vehicle: &NetworkVehicle,
        pedestrian: &NetworkPedestrian,
    ) -> Option<u64> {
        self.occluders(
            vehicle.id,
            self.eye(vehicle),
            torso(pedestrian),
            Some(pedestrian.id),
        )
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, id)| id)
    }

    fn occluders(
        &self,
        observer_id: u64,
        eye: Vec3,
        target: Vec3,
        target_id: Option<u64>,
    ) -> impl Iterator<Item = (f64, u64)> + '_ {
        self.vehicles
            .iter()
            .filter(move |v| v.id != observer_id && Some(v.id) != target_id)
            .filter_map(move |v| {
                let t = segment_entry(eye, target, v.pose, v.dimensions(self.config))?;
                Some((t, v.id))
            })
    }
}

/// Intersect the segment with the three slabs of an upright, yaw-aligned box.
fn segment_entry(
    from: Vec3,
    to: Vec3,
    pose: Pose3,
    (length, width, height): (f64, f64, f64),
) -> Option<f64> {
    // Reject distant traffic before rotating into the vehicle frame.
    let radius = 0.5 * (length + width);
    if pose.position.x < from.x.min(to.x) - radius
        || pose.position.x > from.x.max(to.x) + radius
        || pose.position.y < from.y.min(to.y) - radius
        || pose.position.y > from.y.max(to.y) + radius
    {
        return None;
    }
    let (sin, cos) = pose.yaw.sin_cos();
    let local = |point: Vec3| {
        let x = point.x - pose.position.x;
        let y = point.y - pose.position.y;
        [
            x * cos + y * sin,
            y * cos - x * sin,
            point.z - pose.position.z - height * 0.5,
        ]
    };
    let mut enter = 0.0_f64;
    let mut exit = 1.0_f64;
    for ((a, b), extent) in local(from)
        .into_iter()
        .zip(local(to))
        .zip([length, width, height])
    {
        let half = 0.5 * extent;
        if a == b {
            if a.abs() > half {
                return None;
            }
            continue;
        }
        let t0 = (-half - a) / (b - a);
        let t1 = (half - a) / (b - a);
        enter = enter.max(t0.min(t1));
        exit = exit.min(t0.max(t1));
        if enter > exit {
            return None;
        }
    }
    Some(enter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HazardKind, RoadNetwork, TrafficFlowConfig, parse_xodr};
    use std::f64::consts::FRAC_PI_2;

    fn street() -> OpenWorldTraffic {
        let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="80" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes></road></OpenDRIVE>"#;
        let net = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.0).unwrap();
        OpenWorldTraffic::new(
            net,
            TrafficFlowConfig {
                target_vehicle_count: 3,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap()
    }

    #[test]
    fn finite_limits_and_nonnegative_timing() {
        let c = PerceptionConfig::default();
        c.validate().unwrap();
        for v in [f64::NAN, f64::INFINITY, -0.1] {
            assert!(PerceptionConfig { range_m: v, ..c }.validate().is_err());
            assert!(PerceptionConfig { fov_rad: v, ..c }.validate().is_err());
            assert!(
                PerceptionConfig {
                    sample_period_s: v,
                    ..c
                }
                .validate()
                .is_err()
            );
            assert!(
                PerceptionConfig {
                    reaction_delay_s: v,
                    ..c
                }
                .validate()
                .is_err()
            );
        }
        assert!(PerceptionConfig { range_m: 0.0, ..c }.validate().is_err());
        assert!(PerceptionConfig { fov_rad: 0.0, ..c }.validate().is_err());
        assert!(
            PerceptionConfig {
                fov_rad: TAU + 0.01,
                ..c
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn range_and_fog_clip_bumper_gap_for_cars_and_cargo() {
        let mut world = street();
        let config = PerceptionConfig {
            range_m: 6.0,
            ..Default::default()
        };
        let driver = world.vehicles[0].clone();
        world.vehicles[1].pose.position.x =
            driver.pose.position.x + world.config.vehicle_length + 6.0;
        assert!(
            world
                .observes_vehicle(&driver, &world.vehicles[1], config)
                .visible
        );
        world.vehicles[1].pose.position.x += 0.001;
        assert!(
            !world
                .observes_vehicle(&driver, &world.vehicles[1], config)
                .visible
        );
        world.vehicles[1].pose.position.x -= 0.002;
        world.environment.fog_visibility_m = 5.99;
        assert!(
            !world
                .observes_vehicle(&driver, &world.vehicles[1], config)
                .visible
        );
        world.vehicles.truncate(1);
        let length = HazardKind::FallenCargo.dimensions().0;
        let offset = (world.config.vehicle_length + length) * 0.5;
        world
            .spawn_hazard_ahead_of_ego(HazardKind::FallenCargo, offset + 6.0)
            .unwrap();
        assert!(
            !world
                .observes_hazard(&driver, &world.hazards[0], config)
                .visible
        );
        world.environment.fog_visibility_m = 6.0;
        assert!(
            world
                .observes_hazard(&driver, &world.hazards[0], config)
                .visible
        );
        world.hazards[0].pose.position.z = 6.0;
        assert!(
            !world
                .observes_hazard(&driver, &world.hazards[0], config)
                .visible
        );
    }

    #[test]
    fn full_angle_is_horizontal_and_relative_to_heading() {
        let mut world = street();
        world.vehicles[0].pose = Pose3::planar(0.0, 0.0, FRAC_PI_2);
        let driver = &world.vehicles[0];
        let wide = PerceptionConfig::default();
        let narrow = PerceptionConfig {
            fov_rad: FRAC_PI_2,
            ..wide
        };
        assert!(world.can_observe(driver, Vec3::new(4.0, 5.0, 20.0), None, narrow));
        assert!(world.can_observe(driver, Vec3::new(-5.0, 5.0, 1.2), None, narrow));
        assert!(!world.can_observe(driver, Vec3::new(6.0, 5.0, 1.2), None, narrow));
        let rear = Vec3::new(0.0, -2.0, 1.2);
        assert!(!world.can_observe(driver, rear, None, narrow));
        assert!(world.can_observe(driver, rear, None, wide));
        let alongside = Vec3::new(0.1, 1.0, 1.2);
        assert!(world.can_observe(driver, alongside, None, narrow));
    }

    #[test]
    fn close_target_does_not_block_itself_or_disappear_behind_the_bumper() {
        let mut world = street();
        let config = PerceptionConfig {
            range_m: 0.02,
            fov_rad: FRAC_PI_2,
            ..Default::default()
        };
        let driver = world.vehicles[0].clone();
        let near = driver.pose.position.x + world.config.vehicle_length + 0.01;
        world.vehicles[1].pose.position.x = near;
        let target = &world.vehicles[1];
        assert!(world.observes_vehicle(&driver, target, config).visible);
        let point = world.eye(target);
        let wide = PerceptionConfig::default();
        assert!(!world.can_observe(&driver, point, None, wide));
        assert!(world.can_observe(&driver, point, Some(target.id), wide));
    }

    #[test]
    fn only_intervening_vehicles_block_the_sample() {
        let mut world = street();
        let config = PerceptionConfig::default();
        let driver = world.vehicles[0].clone();
        world.pedestrians[0].pose = Pose3::planar(30.0, -1.75, 0.0);
        world
            .spawn_hazard_ahead_of_ego(HazardKind::Cone, 22.0)
            .unwrap();
        assert!(!world.observes_vehicle(&driver, &driver, config).visible);
        assert!(
            world
                .observes_vehicle(&driver, &world.vehicles[1], config)
                .visible
        );
        assert!(
            !world
                .observes_vehicle(&driver, &world.vehicles[2], config)
                .visible
        );
        assert!(
            !world
                .observes_hazard(&driver, &world.hazards[0], config)
                .visible
        );
        assert!(
            !world
                .observes_pedestrian(&driver, &world.pedestrians[0], config)
                .visible
        );
        world.vehicles[1].pose.position.z = 5.0;
        assert!(
            world
                .observes_vehicle(&driver, &world.vehicles[2], config)
                .visible
        );
        assert!(
            world
                .observes_hazard(&driver, &world.hazards[0], config)
                .visible
        );
        assert!(
            world
                .observes_pedestrian(&driver, &world.pedestrians[0], config)
                .visible
        );
    }

    #[test]
    fn sightline_clips_to_the_rotated_body_and_both_endpoints() {
        let from = Vec3::new(0.0, 0.0, 1.2);
        let to = Vec3::new(10.0, 0.0, 1.2);
        let dims = (4.0, 2.0, 1.5);
        let entry = |x, y, yaw| segment_entry(from, to, Pose3::planar(x, y, yaw), dims);
        assert_eq!(entry(5.0, 1.5, 0.0), None);
        assert!((entry(5.0, 1.5, FRAC_PI_2).unwrap() - 0.4).abs() < 1e-12);
        assert_eq!(entry(-2.5, 0.0, 0.0), None);
        assert_eq!(entry(12.5, 0.0, 0.0), None);
    }

    #[test]
    fn sloping_sightline_must_intersect_the_roof_within_the_footprint() {
        let from = Vec3::new(0.0, 0.0, 3.0);
        let to = Vec3::new(10.0, 0.0, 1.0);
        let entry = |x| segment_entry(from, to, Pose3::planar(x, 0.0, 0.0), (4.0, 2.0, 1.5));
        assert_eq!(entry(4.0), None);
        assert_eq!(entry(7.0), Some(0.75));
    }

    #[test]
    fn sampled_track_expires_and_never_reads_hidden_motion() {
        let mut world = street();
        world.set_traffic_model(crate::TrafficModelPreset::MovaraNative);
        let driver = &world.vehicles[0].clone();
        let mut sensor = super::super::native::Driver::default();
        let id = world.vehicles[2].id;
        let lane = world.vehicles[2].lane_index;
        let old = world.vehicles[2].s_along_lane;
        world.vehicles[2].speed = 4.;
        world.vehicles[1].pose.position.z = 5.;
        sensor.observe(&world, driver).unwrap();
        world.vehicles[1].pose.position.z = 0.;
        world.vehicles[2].pose.position.x += 10.;
        world.vehicles[2].s_along_lane += 10.;
        world.vehicles[2].speed = 0.;
        for time in [0.02, 0.2, 0.4, 0.5, 0.52] {
            world.event_time = time;
            sensor.observe(&world, driver).unwrap();
            let lanes = sensor.frame.occupants(&world);
            let record = lanes[lane].iter().find(|t| t.0 == id);
            if time <= 0.5 {
                let (_, station, speed) = record.unwrap();
                assert!((*station - old - 4. * time).abs() < 1e-8);
                assert_eq!(*speed, 4.);
            } else {
                assert!(record.is_none());
            }
        }
        let blocker = world.vehicles[1].id;
        world.native_drivers.insert(driver.id, sensor);
        let row = world
            .native_observations(driver.id)
            .unwrap()
            .into_iter()
            .find(|r| r.id == id)
            .unwrap();
        assert_eq!(row.occluder_id, Some(blocker));
        assert!(!row.visible && !row.remembered && !row.available);
    }
}
