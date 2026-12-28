//! Native following and priority on the two sides of a shared taper.
use super::*;

pub(super) fn shared_start(lane: &DirectedLane, other: &DirectedLane, zone: &ConflictZone) -> bool {
    zone.my_s_enter == 0.
        && zone.other_s_enter == 0.
        && !lane.predecessors.is_empty()
        && lane.predecessors == other.predecessors
        && lane.key.road_id == other.key.road_id
        && lane.taper_lane.is_some()
        && lane.taper_lane == other.taper_lane
}

// The graph encloses 4.4 m cars on 2.2 m corridors. Reserve the
// additional nose and width of a bus before the nominal overlap.
fn extension(lane: &DirectedLane, length: f64, width: f64, their_width: f64) -> f64 {
    let wider = (0.5 * (width + their_width) - 2.2).max(0.);
    super::priority::overhang(length) + 0.25 * lane.length * wider
}

pub(super) fn stopping_station(
    lane: &DirectedLane,
    enter: f64,
    length: f64,
    width: f64,
    their_width: f64,
) -> f64 {
    let extra = extension(lane, length, width, their_width);
    (enter - extra - CONFLICT_STOP_MARGIN).max(0.)
}

impl World {
    // When two lane paths start as one, a stopped leader can block
    // both paths. Keep its rear bumper in the following model until
    // the strips have physically separated. This also applies while
    // the following driver is still approaching the common seam.
    pub(super) fn diverging_leader(
        &self,
        car: &Vehicle,
        lane: &DirectedLane,
        station: f64,
        occupants: &LaneOccupants,
    ) -> Option<Occupant> {
        lane.taper_lane?;
        let width = car.dimensions(self.config).1;
        let mut first: Option<Occupant> = None;
        for zone in self.map.conflict_graph.lane_conflicts(lane.index) {
            if zone.my_s_enter > 0. {
                break;
            }
            let other = &self.map.network.driving_lanes[zone.other_lane];
            if !shared_start(lane, other, zone) {
                continue;
            }
            for &(id, at, speed) in &occupants[zone.other_lane] {
                if id == car.id {
                    continue;
                }
                let (length, theirs, _) = self
                    .vehicle_by_id(id)
                    .map_or((self.config.vehicle_length, width, 0.), |v| {
                        v.dimensions(self.config)
                    });
                if at > zone.other_s_exit + extension(other, length, width, theirs) {
                    continue;
                }
                let s = other.parallel_station(lane, at);
                if s > station && first.is_none_or(|(_, a, _)| s < a) {
                    first = Some((id, s, speed))
                }
            }
        }
        first
    }

    // A main road's width can change twice before the end of the driver's
    // stopping distance. Follow observed positions upstream only along
    // unambiguous approaches. Never infer a hidden driver's next turn.
    fn approaching_taper<'a>(
        &'a self,
        lane: &'a DirectedLane,
        horizon: f64,
        occupants: &'a LaneOccupants,
    ) -> impl Iterator<Item = Occupant> + 'a {
        let mut arm = lane;
        let mut offset = 0.;
        (0..8)
            .map_while(move |hop| {
                if hop != 0 {
                    let [prev] = arm.predecessors.as_slice() else {
                        return None;
                    };
                    let upstream = &self.map.network.driving_lanes[*prev];
                    if upstream.successors.as_slice() != [arm.index] || offset >= horizon {
                        return None;
                    }
                    offset += upstream.length;
                    arm = upstream;
                }
                let start = -offset;
                Some(
                    occupants[arm.index]
                        .iter()
                        .map(move |&(id, s, v)| (id, start + s, v)),
                )
            })
            .flatten()
    }

    pub(super) fn taper_stop(
        &self,
        vehicle: &Vehicle,
        occupants: &LaneOccupants,
        recovering: bool,
    ) -> (f64, Option<u64>) {
        let (length, width, _) = vehicle.dimensions(self.config);
        let speed = vehicle.speed;
        let horizon = (speed * 3.5).max(super::priority::crossing_range(
            speed,
            self.apparent_decel(vehicle),
        )) + length;
        for (lane, start, offset) in self.driving_sections(vehicle, horizon) {
            let Some(ending) = lane.taper_lane else {
                continue;
            };
            let s = start - offset;
            for zone in self.map.conflict_graph.lane_conflicts(lane.index) {
                let other = &self.map.network.driving_lanes[zone.other_lane];
                if other.taper_lane != Some(ending) || !shared_exit(lane, other, zone) {
                    continue;
                }
                let enter = zone.my_s_enter;
                if s >= enter || enter - s > horizon {
                    continue;
                }
                let mut closest = (f64::INFINITY, None);
                for (id, at, v) in self.approaching_taper(other, horizon, occupants) {
                    if id == vehicle.id
                        || at > zone.other_s_exit
                        || (v < 0.15
                            && (vehicle.clearance_from == Some(id)
                                || (recovering && at < zone.other_s_enter - CONFLICT_STOP_MARGIN)))
                    {
                        continue;
                    }
                    // A committed leader is already handled as moving traffic.
                    if vehicle.lane_index == lane.index
                        && merged_headway(lane, s, other, at, zone).is_some()
                    {
                        continue;
                    }
                    let (their_length, their_width, _) = self
                        .vehicle_by_id(id)
                        .map_or((length, width, 0.), |v| v.dimensions(self.config));
                    let ahead = (lane.length - s) - (other.length - at);
                    let gap = ahead - 0.5 * (length + their_length);
                    // Compare front bumpers, allowing the continuing lane a
                    // small lead when the vehicles are travelling abreast.
                    let lead = ahead + 0.5 * (their_length - length);
                    let priority = if lane.key.lane_id == ending {
                        lead >= -2.5
                    } else {
                        lead > 2.5
                    };
                    if at < zone.other_s_enter && !priority {
                        continue;
                    }
                    if gap > FOLLOW_MARGIN_M + speed + (speed - v).max(0.) * 2. {
                        continue;
                    }
                    let stop = stopping_station(lane, enter, length, width, their_width) - s;
                    if stop < closest.0 {
                        closest = (stop, Some(id));
                    }
                }
                if closest.1.is_some() {
                    return closest;
                }
            }
        }
        (f64::INFINITY, None)
    }
}
