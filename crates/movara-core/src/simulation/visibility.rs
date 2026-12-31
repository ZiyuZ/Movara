//! Instantaneous geometric visibility, independent of sampling and reaction time.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use super::{Pedestrian, Vehicle, World, positive_parameter};
use crate::road_layout::parameter_error;
use crate::{CoreError, Pose3, RoadHazard, Vec3};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerceptionConfig {
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub range_m: f64,
    /// Full horizontal angle centered on the vehicle's heading.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub fov_rad: f64,
    /// Zero samples every simulation step.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub sample_period_s: f64,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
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

fn torso(pedestrian: &Pedestrian) -> Vec3 {
    let mut point = pedestrian.pose.position;
    point.z += 0.6 * pedestrian.height();
    point
}

/// Body geometry is constant across all observers during one simulation step.
pub(super) struct SightBox {
    id: u64,
    pose: Pose3,
    dims: (f64, f64, f64),
    axes: (f64, f64),
    radius: f64,
}

impl SightBox {
    pub(super) fn vehicle(world: &World, v: &Vehicle) -> Self {
        let dims = v.dimensions(world.config);
        Self {
            id: v.id,
            pose: v.pose,
            dims,
            axes: v.pose.yaw.sin_cos(),
            radius: 0.5 * (dims.0 * dims.0 + dims.1 * dims.1).sqrt() + 1e-8,
        }
    }
}

/// Closest point in the horizontal footprint of a yaw-aligned box.
fn closest_xy(pose: Pose3, length: f64, width: f64, point: Vec3, (sin, cos): (f64, f64)) -> Vec3 {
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
        .view
        .signals
        .iter()
        .filter(|l| l.dynamic && l.signal_group.is_some())
    {
        for (index, road_s) in light.placements() {
            let lane = network
                .driving_lanes
                .get(index)
                .ok_or_else(|| parameter_error("signal.lane_indices", "unknown signal lane"))?;
            let station = lane.lane_station(road_s)?;
            if lane.signal_junction_id.is_none()
                || !(0.5 * lane.length..=lane.length + 1e-6).contains(&station)
            {
                continue;
            }
            if let Some(head) = light.overhead_head(index) {
                points[index].push(head);
                points[index].extend(light.repeater_head(index));
                if let Some(posts) = light.mast.and_then(|m| m.island_posts) {
                    points[index].extend(posts.map(|mut p| {
                        p.z += 3.25;
                        p
                    }));
                }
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
    // Drivers in the bay still watch the same overhead and island heads.
    for lane in &network.driving_lanes {
        if lane.left_wait_entry
            && let [turn] = lane.successors.as_slice()
        {
            points[*turn] = points[lane.index].clone();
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

impl World {
    fn eye(&self, driver: &Vehicle) -> Vec3 {
        let mut point = driver.pose.position;
        point.z += 0.8 * driver.dimensions(self.config).2;
        point
    }
}

/// Bucket blockers once per eye. The enclosing circle conservatively spans
/// every bearing touching the body. Exact tests still use the oriented box.
const SECTORS: usize = 64;

// Project onto a diamond. Bearing increases monotonically along the four
// sides and wraps at +x, so tangent rays bound a contiguous set of bins.
fn sector(x: f64, y: f64) -> usize {
    let scale = x.abs() + y.abs();
    if scale == 0. {
        return 0;
    }
    let t = x / scale;
    let position = if y >= 0. { 1. - t } else { 3. + t };
    (position * (SECTORS as f64 / 4.)) as usize % SECTORS
}

pub(super) struct Vision<'a> {
    world: &'a World,
    driver: &'a Vehicle,
    config: PerceptionConfig,
    eye: Vec3,
    range: f64,
    pub vehicles: Vec<usize>,
    heads: [usize; SECTORS],
    axes: (f64, f64),
    dimensions: (f64, f64, f64),
    planned_change: bool,
    boxes: &'a [SightBox],
    links: Vec<(usize, usize)>,
}

impl<'a> Vision<'a> {
    pub(super) fn indexed(
        world: &'a World,
        driver: &'a Vehicle,
        config: PerceptionConfig,
        near: &'a super::spatial::Neighborhood,
    ) -> Self {
        let eye = world.eye(driver);
        let range = config.range_m.min(world.environment.state.fog_visibility_m) + 1e-9;
        let dimensions = driver.dimensions(world.config);
        let (length, width, _) = dimensions;
        let mut heads = [usize::MAX; SECTORS];

        let vehicles = near
            .vehicles
            .ordered(eye, range + (length + width) * 0.5 + near.radius);
        let mut links = Vec::with_capacity(vehicles.len() * 3);
        for &body in &vehicles {
            if body >= world.traffic.vehicles.len() {
                continue;
            }
            let v = &near.boxes[body];
            if v.id == driver.id {
                continue;
            }
            let radius = v.radius;
            let dx = v.pose.position.x - eye.x;
            let dy = v.pose.position.y - eye.y;
            let distance2 = dx * dx + dy * dy;
            let limit = range + (length + width) * 0.5 + radius;
            if distance2 > limit * limit {
                continue;
            }
            let (start, count) = if distance2 <= radius * radius {
                (0, SECTORS)
            } else {
                // Tangents to the enclosing circle, in clockwise and
                // counterclockwise order. Its radius exceeds half the box diagonal.
                let k = radius / (distance2 - radius * radius).sqrt();
                let first = sector(dx + dy * k, dy - dx * k);
                let last = sector(dx - dy * k, dy + dx * k);
                (first, 1 + (last + SECTORS - first) % SECTORS)
            };
            for i in start..start + count {
                let head = &mut heads[i % SECTORS];
                links.push((body, *head));
                *head = links.len() - 1;
            }
        }
        Self {
            world,
            driver,
            config,
            eye,
            range,
            heads,
            axes: driver.pose.yaw.sin_cos(),
            dimensions,
            planned_change: driver.planned_change(&world.map.network).is_some(),
            boxes: &near.boxes,
            vehicles,
            links,
        }
    }

    pub(super) fn can_observe(&self, target: Vec3, target_id: Option<u64>) -> bool {
        self.visible_sample(target, target_id, self.eye).visible
    }

    pub(super) fn observes_pedestrian(&self, target: &Pedestrian) -> Sight {
        self.visible_sample(torso(target), Some(target.id), self.eye)
    }

    pub(super) fn observes_vehicle(&self, target: &Vehicle) -> Sight {
        if self.driver.id == target.id {
            return Sight::default();
        }
        self.observes_body(
            target.pose,
            target.dimensions(self.world.config),
            Some(target.id),
            target.pose.yaw.sin_cos(),
        )
    }

    pub(super) fn observes_index(&self, index: usize) -> Sight {
        let target = &self.boxes[index];
        self.observes_body(target.pose, target.dims, Some(target.id), target.axes)
    }

    pub(super) fn observes_hazard(&self, target: &RoadHazard) -> Sight {
        self.observes_body(
            target.pose,
            (target.length, target.width, target.height),
            Some(target.id),
            target.pose.yaw.sin_cos(),
        )
    }

    fn observes_body(
        &self,
        pose: Pose3,
        (length, width, height): (f64, f64, f64),
        id: Option<u64>,
        axes: (f64, f64),
    ) -> Sight {
        // Range is bumper-to-bumper on a straight lane. Keep the eye inside
        // the car for occlusion and bearing, including targets at its flank.
        let (l, w, h) = self.dimensions;
        let limit = self.range + 0.5 * (l + w + length + width);
        let dx = self.eye.x - pose.position.x;
        let dy = self.eye.y - pose.position.y;
        if dx * dx + dy * dy > limit * limit {
            return Sight::default();
        }
        let sight = |mut sample: Vec3| {
            sample.z += 0.8 * height;
            let mut origin = closest_xy(self.driver.pose, l, w, sample, self.axes);
            origin.z = sample.z.clamp(origin.z, origin.z + h);
            self.lane_sight(sample, id, origin)
        };
        let nearest = sight(closest_xy(
            pose,
            length,
            width,
            self.driver.pose.position,
            axes,
        ));
        let (sin, cos) = axes;
        if nearest.occluder_id.is_none() {
            return nearest;
        }
        // When a stopped driver is checking a mandatory merge, a diagonal
        // follower can mask the near corner of even a parallel vehicle in
        // the next lane. Probe its outboard edge too. Apply the same test
        // to the narrow hypothetical rider used for coverage of empty road.
        let (forward_sin, forward_cos) = self.axes;
        let checking_rear = self.driver.stopped_s >= 1.5
            && dx * forward_cos + dy * forward_sin > 0.
            && (dy * forward_cos - dx * forward_sin).abs() > w * 0.5
            && self.planned_change;
        if !checking_rear && (sin * forward_cos - cos * forward_sin).abs() < 0.01 {
            return nearest;
        }
        // The nearest corner of a car crossing a queue can be hidden
        // behind the queue while its other end projects into our lane.
        // Test the two ends of its visible outline, with exactly the same
        // range, FOV and intervening bodies as for the closest point.
        let along = (dx * cos + dy * sin).signum() * length * 0.5;
        let across = (dy * cos - dx * sin).signum() * width * 0.5;
        for (x, y) in [(along, -across), (-along, across)] {
            let mut corner = pose.position;
            corner.x += x * cos - y * sin;
            corner.y += x * sin + y * cos;
            let sample = sight(corner);
            if sample.visible {
                return sample;
            }
        }
        nearest
    }

    pub(super) fn sees_lane(&self, target: Vec3) -> bool {
        self.lane_sight(target, None, self.eye).visible
    }

    pub(super) fn sees_rear_approach(&self, pose: Pose3) -> bool {
        let (sin, cos) = self.axes;
        let dx = pose.position.x - self.eye.x;
        let dy = pose.position.y - self.eye.y;
        dx * cos + dy * sin < 0.
            && self
                .observes_body(
                    pose,
                    crate::VehicleBody::ElectricMotorcycle.dimensions(),
                    None,
                    pose.yaw.sin_cos(),
                )
                .visible
    }

    // A close follower in the current lane can hide an empty adjacent
    // lane from the central eye. Check the same mirror ray for both the
    // coverage probe and actual vehicles. Range and FOV still apply.
    fn lane_sight(&self, target: Vec3, id: Option<u64>, origin: Vec3) -> Sight {
        let direct = self.visible_sample(target, id, origin);
        if direct.occluder_id.is_none() || !self.planned_change {
            return direct;
        }
        let (sin, cos) = self.axes;
        let dx = target.x - self.eye.x;
        let dy = target.y - self.eye.y;
        let side = dy * cos - dx * sin;
        let half = self.dimensions.1 * 0.5;
        // An approaching lane on a bend can project behind our bumper.
        // Test the mirror ray even then. A follower that covers the
        // silhouette still blocks both views.
        if dx * cos + dy * sin >= 0. {
            return direct;
        }
        // Nominal body widths exclude mirrors. Give the same outboard
        // viewpoint to coverage probes and to rear-vehicle observations.
        let mut mirror = self.eye;
        let lateral = (half + 0.16) * side.signum();
        mirror.x -= sin * lateral;
        mirror.y += cos * lateral;
        // Angular buckets are relative to the central eye. A translated
        // ray must check the nearby bodies along its own line of sight.
        let blocked = |from| {
            self.vehicles.iter().any(|&i| {
                let b = &self.boxes[i];
                b.id != self.driver.id
                    && Some(b.id) != id
                    && box_entry(from, target, b.pose, b.dims, b.axes).is_some()
            })
        };
        // A stopped motorcyclist can rise for a shoulder check. A sedan
        // directly behind can hide an entire adjacent lane from the low,
        // narrow mirrors. Test the raised sightline against all of the same
        // occluders, including the follower. Vans can still block this view.
        let shoulder_check = || {
            use crate::VehicleBody::{ElectricMotorcycle, Motorcycle};
            if self.driver.stopped_s < 1.5
                || self.driver.speed > 0.05
                || !matches!(
                    self.driver.vehicle_body,
                    Some(Motorcycle | ElectricMotorcycle)
                )
            {
                return false;
            }
            let mut upright = self.eye;
            // Lean a shoulder beyond the handlebar while standing on
            // the pegs. The eye stays within the original travel lane.
            let reach = (half + 0.22) * side.signum();
            upright.x -= sin * reach;
            upright.y += cos * reach;
            upright.z = self.driver.pose.position.z + 1.78;
            !blocked(upright)
        };
        if blocked(mirror) && !shoulder_check() {
            direct
        } else {
            Sight {
                visible: true,
                occluder_id: None,
            }
        }
    }

    fn visible_sample(&self, target: Vec3, target_id: Option<u64>, origin: Vec3) -> Sight {
        let dx = target.x - origin.x;
        let dy = target.y - origin.y;
        let dz = target.z - origin.z;
        let distance2 = dx * dx + dy * dy + dz * dz;
        if !distance2.is_finite() || distance2 > self.range * self.range {
            return Sight::default();
        }
        let eye = self.eye;
        if self.config.fov_rad < TAU {
            let (sin, cos) = self.axes;
            let dx = target.x - eye.x;
            let dy = target.y - eye.y;
            let angle = (dy * cos - dx * sin).atan2(dx * cos + dy * sin);
            if (dx != 0.0 || dy != 0.0) && angle.abs() > self.config.fov_rad * 0.5 + 1e-12 {
                return Sight::default();
            }
        }
        let mut slot = self.heads[sector(target.x - eye.x, target.y - eye.y)];
        let mut hits = std::iter::from_fn(|| {
            while let Some(&(index, next)) = self.links.get(slot) {
                let vehicle = &self.boxes[index];
                slot = next;
                if Some(vehicle.id) != target_id
                    && let Some(t) =
                        box_entry(eye, target, vehicle.pose, vehicle.dims, vehicle.axes)
                {
                    return Some((t, vehicle.id));
                }
            }
            None
        });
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
}
impl World {
    /// Return the first motor vehicle blocking the sightline to a pedestrian.
    /// Both IDs must refer to current actors. A clear segment returns `None`.
    pub fn pedestrian_occluder_by_id(
        &self,
        vehicle_id: u64,
        pedestrian_id: u64,
    ) -> Result<Option<u64>, CoreError> {
        let vehicle = self
            .traffic
            .vehicles
            .iter()
            .find(|v| v.id == vehicle_id)
            .ok_or_else(|| parameter_error("vehicle_id", "expected a motor vehicle"))?;
        let pedestrian = self
            .pedestrians
            .walkers
            .iter()
            .find(|p| p.id == pedestrian_id)
            .ok_or_else(|| parameter_error("pedestrian_id", "expected a pedestrian"))?;
        Ok(self.pedestrian_occluder(vehicle, pedestrian))
    }

    pub(super) fn pedestrian_occluder(
        &self,
        vehicle: &Vehicle,
        pedestrian: &Pedestrian,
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
        self.traffic
            .vehicles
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
    box_entry(from, to, pose, (length, width, height), pose.yaw.sin_cos())
}

fn box_entry(
    from: Vec3,
    to: Vec3,
    pose: Pose3,
    (length, width, height): (f64, f64, f64),
    (sin, cos): (f64, f64),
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
    // Most rays in a shared bin still miss this particular body.
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let cross = (pose.position.x - from.x) * dy - (pose.position.y - from.y) * dx;
    if cross * cross > radius * radius * (dx * dx + dy * dy) {
        return None;
    }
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
    use crate::VehicleBody::{DeliveryVan, Motorcycle};
    use crate::simulation::{RoutePolicy, spatial::Neighborhood};

    #[test]
    fn turning_mpv_hides_the_inside_edge_but_not_the_outside_of_a_parallel_follower() {
        use crate::VehicleModel;
        let (mut world, lane) = crate::simulation::two_lane_test_world();
        let next = world.network().driving_lanes[lane]
            .left_adjacent_lane
            .unwrap();
        // A stopped MPV is partway through
        // its shift into the queue, with its nose at the edge of our mirror.
        for (i, s) in [65., 50.995].into_iter().enumerate() {
            let pose = world.network().sample_lane_pose(lane, s).unwrap();
            let car = &mut world.traffic.vehicles[i];
            car.lane_index = lane;
            car.s_along_lane = s;
            car.pose = pose;
            car.speed = 0.;
            car.stopped_s = 4.;
            car.vehicle_model = Some([VehicleModel::ModelY, VehicleModel::Gl8][i]);
        }
        world.traffic.vehicles[1].pose.position.y -= 0.137;
        world.traffic.vehicles[1].pose.yaw = 0.4296;
        let id = world.vehicles()[0].id;
        world
            .assign_trip(id, &[lane, next], RoutePolicy::Fixed)
            .unwrap();
        let mut rider = world.vehicles()[1].clone();
        rider.id = 999;
        rider.vehicle_model = None;
        rider.vehicle_body = Some(crate::VehicleBody::ElectricMotorcycle);
        rider.pose = world.network().sample_lane_pose(lane, 31.).unwrap();
        rider.pose.position.y += 3.35;
        let sees = |world: &World, range_m, fov_rad| {
            let near = Neighborhood::new(world);
            let sight = Vision::indexed(
                world,
                &world.vehicles()[0],
                PerceptionConfig {
                    range_m,
                    fov_rad,
                    ..Default::default()
                },
                &near,
            );
            let observed = sight.observes_vehicle(&rider).visible;
            assert_eq!(observed, sight.sees_rear_approach(rider.pose));
            observed
        };
        assert!(sees(&world, 80., TAU));
        assert!(!sees(&world, 22., TAU));
        assert!(!sees(&world, 80., 3.));
        world.traffic.vehicles[1].pose.position.y += 1.;
        assert!(!sees(&world, 80., TAU));
    }

    #[test]
    fn mirror_can_see_a_merging_body_beyond_the_first_car_in_the_queue() {
        let (mut world, lane) = crate::simulation::two_lane_test_world();
        let next = world.network().driving_lanes[lane]
            .left_adjacent_lane
            .unwrap();
        for (i, s) in [65., 58.1].into_iter().enumerate() {
            let pose = world.network().sample_lane_pose(lane, s).unwrap();
            let car = &mut world.traffic.vehicles[i];
            car.lane_index = lane;
            car.s_along_lane = s;
            car.pose = pose;
            car.speed = 0.;
        }
        let id = world.vehicles()[0].id;
        world
            .assign_trip(id, &[lane, next], RoutePolicy::Fixed)
            .unwrap();
        let mut target = world.network().sample_lane_pose(lane, 37.2).unwrap();
        let sees = |pose, range_m, fov_rad| {
            Vision::indexed(
                &world,
                &world.vehicles()[0],
                PerceptionConfig {
                    range_m,
                    fov_rad,
                    ..Default::default()
                },
                &Neighborhood::new(&world),
            )
            .observes_body(pose, (4.8, 1.85, 1.45), Some(999), pose.yaw.sin_cos())
        };
        let hidden = sees(target, 70., TAU);
        assert_eq!(hidden.occluder_id, Some(world.vehicles()[1].id));
        target.position.y += 0.49;
        target.yaw = -0.436;
        assert!(sees(target, 70., TAU).visible);
        assert!(!sees(target, 70., 3.).visible);
        assert!(!sees(target, 20., TAU).visible);
    }

    #[test]
    fn rear_probe_on_a_bend_matches_a_real_rider_and_respects_obstructions() {
        use crate::VehicleModel;
        let (mut world, lane) = crate::simulation::two_lane_test_world();
        let next = world.network().driving_lanes[lane]
            .left_adjacent_lane
            .unwrap();
        for (i, s) in [65., 58.103].into_iter().enumerate() {
            let pose = world.network().sample_lane_pose(lane, s).unwrap();
            let car = &mut world.traffic.vehicles[i];
            car.lane_index = lane;
            car.s_along_lane = s;
            car.pose = pose;
            car.speed = 0.;
            car.vehicle_model = Some([VehicleModel::ModelY, VehicleModel::Su7][i]);
        }
        let id = world.vehicles()[0].id;
        world
            .assign_trip(id, &[lane, next], RoutePolicy::Fixed)
            .unwrap();
        let mut rider = world.vehicles()[1].clone();
        rider.id = 9876;
        rider.vehicle_model = None;
        rider.vehicle_body = Some(crate::VehicleBody::ElectricMotorcycle);
        rider.pose.position.x = 3.;
        rider.pose.position.y += 0.34;
        rider.pose.yaw = 0.117;
        let sees = |world: &World, range_m, fov_rad| {
            let near = Neighborhood::new(world);
            let mirror = Vision::indexed(
                world,
                &world.vehicles()[0],
                PerceptionConfig {
                    range_m,
                    fov_rad,
                    ..Default::default()
                },
                &near,
            );
            let observed = mirror.observes_vehicle(&rider).visible;
            assert_eq!(observed, mirror.sees_rear_approach(rider.pose));
            observed
        };
        assert!(sees(&world, 80., TAU));
        assert!(!sees(&world, 48., TAU));
        assert!(!sees(&world, 80., 3.));
        let bus = &mut world.traffic.vehicles[1];
        bus.vehicle_model = Some(VehicleModel::HigerA10);
        bus.s_along_lane = 55.;
        bus.pose.position.x = 55.;
        assert!(!sees(&world, 80., TAU));
    }

    #[test]
    fn shoulder_check_over_a_stopped_sedan_still_respects_vans_and_fov() {
        let (mut world, lane) = crate::simulation::two_lane_test_world();
        let net = world.network();
        let next = net.driving_lanes[lane].left_adjacent_lane.unwrap();
        for (i, s) in [65., 59.5].into_iter().enumerate() {
            let pose = world.network().sample_lane_pose(lane, s).unwrap();
            let car = &mut world.traffic.vehicles[i];
            car.lane_index = lane;
            car.s_along_lane = s;
            car.pose = pose;
            car.speed = 0.;
        }
        let driver = &mut world.traffic.vehicles[0];
        driver.vehicle_body = Some(Motorcycle);
        let id = driver.id;
        world
            .assign_trip(id, &[lane, next], RoutePolicy::Fixed)
            .unwrap();
        let sees = |world: &World, fov_rad, x| {
            let near = Neighborhood::new(world);
            let frame = Vision::indexed(
                world,
                &world.vehicles()[0],
                PerceptionConfig {
                    fov_rad,
                    ..Default::default()
                },
                &near,
            );
            frame.sees_lane(Vec3::new(x, -2.65, 1.2))
        };
        assert!(!sees(&world, TAU, 12.));
        world.traffic.vehicles[0].stopped_s = 2.;
        assert!(sees(&world, TAU, 12.));
        assert!(!sees(&world, TAU * 0.5, 12.));
        // The lane sampler stops at the first blind interval. A high roof
        // can hide the middle of the approach even when its end is visible.
        world.traffic.vehicles[1].vehicle_model = Some(crate::VehicleModel::ModelY);
        for x in 5..65 {
            assert!(sees(&world, TAU, f64::from(x)), "blind at {x}");
        }
        world.traffic.vehicles[1].vehicle_model = None;
        world.traffic.vehicles[1].vehicle_body = Some(DeliveryVan);
        assert!(!sees(&world, TAU, 12.));
    }
}
