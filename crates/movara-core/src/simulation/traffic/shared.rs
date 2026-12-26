//! Single-track lane admission. Resolve both ends from one snapshot before
//! longitudinal updates, so road storage order cannot decide who enters first.
use super::*;

struct Arrival {
    id: u64,
    entrance: usize,
    hold: f64,
    committed: bool,
    ready: bool,
}

impl World {
    pub(super) fn shared_stops(
        &self,
        planned: &[Vehicle],
        occupants: &LaneOccupants,
        signals: &JunctionSignalController,
    ) -> BTreeMap<u64, f64> {
        let mut requests = Vec::new();
        for car in planned {
            let lane = &self.map.network.driving_lanes[car.lane_index];
            if lane.opposing_lane.is_some()
                || !lane
                    .successors
                    .iter()
                    .any(|&i| self.map.network.driving_lanes[i].opposing_lane.is_some())
            {
                continue;
            }
            let mut exits =
                self.map
                    .network
                    .usable_successors(lane, car.is_cyclist(), car.approach);
            let Some(entrance) = car
                .planned_successor
                .filter(|i| exits.clone().any(|next| next == *i))
                .or_else(|| exits.next().filter(|_| exits.next().is_none()))
            else {
                continue;
            };
            let Some(opposing) = self.map.network.driving_lanes[entrance].opposing_lane else {
                continue;
            };
            let length = car.dimensions(self.config).0;
            // The return path can run along the approach before the lane narrows.
            // Leave the entire geometric overlap free, including the vehicle body.
            let hold = self
                .map
                .conflict_graph
                .lane_conflicts(lane.index)
                .iter()
                .filter(|z| {
                    z.other_lane == opposing
                        || self.map.network.driving_lanes[opposing]
                            .successors
                            .contains(&z.other_lane)
                })
                .map(|z| z.my_s_enter - SIGNAL_STOP_MARGIN)
                .fold(lane.length - 0.5 * length - SIGNAL_STOP_MARGIN, f64::min)
                .max(0.);
            let committed = car.s_along_lane > hold + 1e-5;
            let braking = self.traffic.traffic_model_params.comfort_decel
                * self.effective_friction_at(car.pose.position);
            let range = CROSS_LANE_RANGE_M + car.speed.powi(2) / (2. * braking);
            let front = !occupants[lane.index]
                .iter()
                .any(|&(id, s, _)| id != car.id && s > car.s_along_lane);
            let ready = front
                && hold - car.s_along_lane <= range
                && car.accident.is_none()
                && !red_or_yellow(lane, signals)
                && car.carla_tm_queue_entry().is_none()
                && car.lane_change.is_none();
            requests.push(Arrival {
                id: car.id,
                entrance,
                hold,
                committed,
                ready,
            });
        }
        let mut stops = BTreeMap::new();
        for r in &requests {
            let occupied = self.map.network.has_oncoming_traffic(r.entrance, |other| {
                if !occupants[other].is_empty() {
                    return true;
                }
                // Keep the gate closed until the rear has cleared the far end.
                let exiting = self.map.network.driving_lanes[other]
                    .successors
                    .iter()
                    .any(|&i| {
                        self.map.network.driving_lanes[i].opposing_lane.is_none()
                            && occupants[i].iter().any(|&(id, s, _)| {
                                id != r.id
                                    && s < 0.5
                                        * self
                                            .vehicle_by_id(id)
                                            .map_or(self.config.vehicle_length, |v| {
                                                v.dimensions(self.config).0
                                            })
                                        + FOLLOW_CLEARANCE_M
                            })
                    });
                if exiting {
                    return true;
                }
                // Keep a granted vehicle moving through the throat. For two
                // fresh arrivals give the older entity priority. Newly spawned
                // traffic cannot perpetually overtake the waiting direction.
                requests.iter().any(|o| {
                    o.entrance == other
                        && o.id != r.id
                        && (o.committed || o.ready)
                        && (!o.committed, o.id) < (!r.committed, r.id)
                })
            });
            if occupied {
                stops.insert(r.id, r.hold);
            }
        }
        stops
    }
}
