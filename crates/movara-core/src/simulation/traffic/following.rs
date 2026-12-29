//! Resolve the primary and lane-change leaders using a single observation time.
use super::*;
use crate::simulation::native::Frame;

// Gap between bumpers, speed, apparent braking and observed entity.
type Observation = (f64, f64, f64, u64);

pub(super) struct Following {
    pub primary: Observation,
    pub adjacent: Option<Observation>,
}

impl World {
    pub(super) fn following(
        &self,
        vehicle: &Vehicle,
        leaders_at_start: &LaneOccupants,
        view: Option<&Frame>,
        braking: f64,
        source_speed: f64,
        road_speed: f64,
    ) -> Following {
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        let is_cyclist = vehicle.is_cyclist();
        let (length, width, height) = vehicle.dimensions(self.config);
        let station = vehicle.s_along_lane;
        let remaining = lane.length - station;
        let model = if is_cyclist {
            TrafficModelPreset::IdmStandard
        } else {
            self.traffic_model()
        };
        let successors = self
            .map
            .network
            .usable_successors(lane, is_cyclist, vehicle.approach);
        let apparent_decel = |id| {
            if view.is_some() {
                return braking;
            }
            self.vehicle_by_id(id)
                .map_or(braking, |car| self.apparent_decel(car))
        };
        let leader = |index: usize, at: f64, cruise: f64| {
            let ahead = if let Some(r) = vehicle.rider {
                self.rider_leader(vehicle, r, &leaders_at_start[index])
            } else {
                let ahead = Neighbors::at(&leaders_at_start[index], vehicle.id, at).ahead;
                if view.is_none()
                    && !self.traffic.cyclists.is_empty()
                    && let Some(right) = self.network().driving_lanes[index].right_adjacent_lane
                {
                    leaders_at_start[right]
                        .iter()
                        .filter_map(|&(id, ..)| self.rider_encroachment(self.vehicle_by_id(id)?))
                        .filter(|(target, (_, s, _))| *target == index && *s >= at)
                        .map(|(_, occupant)| occupant)
                        .chain(ahead)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                } else {
                    ahead
                }
            };
            ahead.map_or(
                (f64::INFINITY, cruise, braking, 0),
                |(id, station, speed)| {
                    (
                        station - at - self.center_clearance(length, id),
                        speed,
                        apparent_decel(id),
                        id,
                    )
                },
            )
        };
        let (mut gap, mut leader_speed, mut leader_decel, mut lead_id) =
            leader(lane.index, station, source_speed);
        let target_leader = vehicle.lane_change.map(|change| {
            let target = &self.map.network.driving_lanes[change.target_lane];
            let at = change.target_station(&self.map.network, station);
            leader(target.index, at, road_speed)
        });
        // A long merge can have two distinct connector IDs over the same
        // strip of pavement. Use the same observation time as normal following.
        for zone in self.map.conflict_graph.lane_conflicts(lane.index) {
            if zone.my_s_enter - station > CROSS_LANE_RANGE_M {
                break;
            }
            if zone.kind != ConflictKind::Merging || zone.my_s_exit < lane.length {
                continue;
            }
            let other = &self.map.network.driving_lanes[zone.other_lane];
            for &(id, s, v) in &leaders_at_start[zone.other_lane] {
                if id != vehicle.id
                    && let Some(ahead) = merged_headway(lane, station, other, s, zone)
                    && ahead > 0.0
                {
                    let mut distance = ahead - self.center_clearance(length, id);
                    // A leader pulling away on the adjacent strip need not
                    // trigger a bumper-to-bumper emergency stop. Count only
                    // the room still available before the physical overlap.
                    if model == TrafficModelPreset::MovaraNative
                        && lane.taper_lane.is_some()
                        && lane.taper_lane == other.taper_lane
                        && station < zone.my_s_enter
                        && v > vehicle.speed
                    {
                        let theirs = self
                            .vehicle_by_id(id)
                            .map_or(width, |v| v.dimensions(self.config).1);
                        let room =
                            taper::stopping_station(lane, zone.my_s_enter, length, width, theirs)
                                - station;
                        if room > 0. {
                            distance = distance.max(room.min(v - vehicle.speed));
                        }
                    }
                    if distance < gap {
                        (gap, leader_speed, leader_decel, lead_id) =
                            (distance, v, apparent_decel(id), id);
                    }
                }
            }
        }
        // Projection may span several short sections. Use only leaders
        // actually perceived by this driver and the selected path, never
        // vehicles in another branch or across an unmade lane change.
        let mut check_ahead = |next: usize, distance: f64, ordinary: bool| {
            let leader = ordinary
                .then(|| {
                    leaders_at_start[next]
                        .iter()
                        .filter(|other| {
                            other.0 != vehicle.id && !self.separate_strips(vehicle, next, other.0)
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .copied()
                })
                .flatten();
            let branch = if view.is_some() && !is_cyclist {
                self.diverging_leader(
                    vehicle,
                    &self.network().driving_lanes[next],
                    -distance,
                    leaders_at_start,
                )
            } else {
                None
            };
            for (id, first, speed) in leader.into_iter().chain(branch) {
                let distance = distance + first - self.center_clearance(length, id);
                if distance < gap {
                    (gap, leader_speed, leader_decel, lead_id) =
                        (distance, speed, apparent_decel(id), id);
                }
            }
        };
        if view.is_some() && !is_cyclist {
            let horizon = (2. * vehicle.speed + vehicle.speed.powi(2) / (2. * braking.max(0.1)))
                .max(CURVE_LOOKAHEAD_M);
            // Normal following on the current lane is already accounted for.
            if lane.taper_lane.is_some() || lane.is_junction_lane {
                check_ahead(lane.index, -station, false);
            }
            for (section, _, distance) in self.driving_sections(vehicle, horizon).skip(1) {
                check_ahead(section.index, distance, true);
            }
        } else if let Some(next) = vehicle
            .planned_successor
            .filter(|next| {
                (vehicle.trip.is_some() || model == TrafficModelPreset::CarlaTm)
                    && lane.successors.contains(next)
            })
            .or_else(|| {
                (successors.clone().count() == 1)
                    .then(|| successors.clone().next())
                    .flatten()
            })
        {
            check_ahead(next, lane.length - station, true);
        }
        // The first metres of a turn still overlap the straight exit.
        // On a mixed approach a rider must leave room for a peer already
        // turning, even when they will take different connectors.
        if is_cyclist && !lane.bicycle_only && remaining < 12. && !lane.is_junction_lane {
            for next in successors.clone() {
                if !self.network().driving_lanes[next].is_junction_lane {
                    continue;
                }
                for &(id, at, speed) in &leaders_at_start[next] {
                    if at < 4. && id != vehicle.id {
                        let distance = remaining + at - self.center_clearance(length, id);
                        if distance < gap {
                            (gap, leader_speed, leader_decel, lead_id) =
                                (distance, speed, apparent_decel(id), id);
                        }
                    }
                }
            }
        }
        if let Some(frame) = view
            && (lane.is_junction_lane || remaining < 40.)
        {
            for body in &frame.nearby {
                if !lane.is_junction_lane && remaining >= CROSS_LANE_RANGE_M && !body.tail_crosses {
                    continue;
                }
                if let Some((distance, speed, id)) =
                    body.following_gap(vehicle, (length, width, height))
                    && distance < gap
                    && id != lead_id
                {
                    (gap, leader_speed, leader_decel, lead_id) =
                        (distance, speed, apparent_decel(id), id);
                }
            }
        }
        Following {
            primary: (gap, leader_speed, leader_decel, lead_id),
            adjacent: target_leader,
        }
    }
}
