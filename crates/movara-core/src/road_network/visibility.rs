//! Instantaneous pedestrian visibility through the motor vehicle population.

use super::{NetworkPedestrian, NetworkVehicle, OpenWorldTraffic};
use crate::opendrive::parameter_error;
use crate::{CoreError, Pose3, Vec3};

impl OpenWorldTraffic {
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
        // Poses are ground projections. Approximate the driver's eye and
        // the pedestrian's torso with one point each, not a full silhouette.
        let mut eye = vehicle.pose.position;
        eye.z += 0.8 * vehicle.dimensions(self.config).2;
        let mut torso = pedestrian.pose.position;
        torso.z += 0.6 * pedestrian.height();
        self.vehicles
            .iter()
            .filter(|v| v.id != vehicle.id)
            .filter_map(|v| {
                let t = segment_entry(eye, torso, v.pose, v.dimensions(self.config))?;
                Some((t, v.id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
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
    use std::f64::consts::FRAC_PI_2;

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
}
