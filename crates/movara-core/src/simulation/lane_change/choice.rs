//! Exit choice for ambient vehicles. A scheduled trip always owns its route.
use super::*;
use crate::math::DeterministicRng;
use std::ops::RangeInclusive;

/// Reserve time for a usable gap, signalling, the sweep and vehicle runout.
/// A fast vehicle may already be past the last legal start at 60 metres.
/// Reference models keep their original calibration.
pub(super) fn approach_window(
    speed: f64,
    timing: Timing,
    params: TrafficModelParams,
    native: bool,
) -> RangeInclusive<f64> {
    let mut distance: f64 = 60.;
    let maneuver = timing.horizon();
    // If there is already room for a complete sweep at the approach
    // speed, keep the ordinary urban choice point. Reserve acceleration
    // and a gap search only when a normal shift would run out of road.
    if native && speed * maneuver + TARGET_ROOM_M > distance {
        let closing = speed * (maneuver + params.time_headway_s);
        let reserve = 0.5 * params.max_accel * maneuver.powi(2) + TARGET_ROOM_M;
        distance = distance.max(closing + reserve);
    }
    25.0..=distance
}

impl World {
    pub(super) fn choose_exit(&self, vehicle: &mut Vehicle) {
        if vehicle.planned_successor.is_some() || vehicle.motor_trip().is_some() {
            return;
        }
        let net = self.network();
        let lane = &net.driving_lanes[vehicle.lane_index];
        let adjacent = [lane.left_adjacent_lane, lane.right_adjacent_lane]
            .into_iter()
            .flatten()
            .map(|i| &net.driving_lanes[i])
            .filter(|target| {
                self.may_change_lane(
                    vehicle,
                    target.index,
                    self.change_timing(vehicle, target.index),
                )
            });
        if !adjacent.clone().any(|target| {
            target
                .successors
                .iter()
                .any(|&i| net.driving_lanes[i].is_junction_lane)
        }) {
            return;
        }
        let mut routes: Vec<_> = std::iter::once(lane)
            .chain(adjacent)
            .flat_map(|lane| net.motor_successors_from(lane, vehicle.approach))
            .filter(|&index| {
                net.driving_lanes[index].is_junction_lane && !net.driving_lanes[index].bicycle_only
            })
            .collect();
        routes.sort_unstable();
        routes.dedup();
        if routes.iter().any(|index| !lane.successors.contains(index)) {
            let mut rng = DeterministicRng::from_seed_and_entity(lane.index as u64, vehicle.id);
            vehicle.planned_successor =
                Some(routes[(rng.next_u64() % routes.len() as u64) as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_traffic_can_prepare_before_the_last_sixty_metres() {
        let (w, _) = crate::simulation::two_lane_test_world();
        let params = w.traffic_model_params();
        let timing = Timing::preferred(DriverStyle::Standard, 22., 3.5);
        let city = Timing::preferred(DriverStyle::Standard, 10., 3.5);
        assert_eq!(approach_window(10., city, params, true), 25.0..=60.);
        let high = approach_window(22., timing, params, true);
        assert!(*high.end() > 22. * timing.horizon() + TARGET_ROOM_M);
        assert!(high.contains(&130.));
        assert!(!approach_window(22., timing, params, false).contains(&130.));
        assert_eq!(
            approach_window(
                3.,
                Timing::preferred(DriverStyle::Standard, 3., 3.5),
                params,
                true
            ),
            25.0..=60.
        );
    }
}
