//! Passenger transfer through a gate on the right of a booked motor bay.
//! A short walkway joins a concourse guide to a specific open door.
//! All steps use the same swept-body vetoes and gait limits as a plaza walk.
use super::*;
use crate::entity::{EntityId, PassengerPickup};
use crate::{Headsign, RoadNetwork, VehicleDoor, VehicleModel};

const FRONT: usize = VehicleDoor::FrontRight as usize;
const REAR: usize = VehicleDoor::RearRight as usize;
const BOARD_S: f64 = 0.85;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::simulation) enum Access {
    Board(Option<Headsign>),
    Alight(Option<Headsign>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::simulation) enum Landing {
    Curb,
    MotorLaneRefuge,
    BoardingIsland,
}

impl Access {
    fn service(self) -> Option<Headsign> {
        match self {
            Self::Board(service) | Self::Alight(service) => service,
        }
    }

    // Longitudinal offsets behind the body centre, matching the two
    // double doors of the A10 in scripts/vehicles/bus.py.
    fn bus_gate(self) -> Option<(usize, f64)> {
        match self {
            Self::Board(Some(_)) => Some((FRONT, -4.302)),
            Self::Alight(Some(_)) => Some((REAR, 0.662)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::simulation) struct Visit {
    pub(in crate::simulation) bay: Pose3,
    access: Access,
    gate: Vec3,
    curb: f64,
    waiting: bool,
    boarding: Option<u64>,
    door_time: f64,
}

fn from_car(p: Pose3, back: f64, right: f64) -> Vec3 {
    let (s, c) = p.yaw.sin_cos();
    Vec3::new(
        p.position.x + right * s - back * c,
        p.position.y - right * c - back * s,
        p.position.z,
    )
}

// A flush apron can separate the stop lane from a raised platform. Cast
// from the actual door along the vehicle's right axis. On a turning loop
// the two doors can be alongside different parts of a rounded kerb.
fn apron_edge(
    net: &RoadNetwork,
    lane: usize,
    bay: Pose3,
    back: f64,
    half_width: f64,
) -> Option<f64> {
    let key = &net.driving_lanes[lane].key;
    let (s, c) = bay.yaw.sin_cos();
    let centre = from_car(bay, back, 0.);
    let offset = |p: Vec3| {
        let dx = p.x - centre.x;
        let dy = p.y - centre.y;
        (dx * c + dy * s, dx * s - dy * c)
    };
    net.view
        .road_surfaces
        .iter()
        .filter(|strip| {
            strip.key.road_id == key.road_id
                && strip.key.section_index == key.section_index
                && strip.key.lane_id == key.lane_id + key.lane_id.signum()
                && matches!(strip.kind.as_str(), "border" | "shoulder")
        })
        .flat_map(|strip| strip.outer_boundary.windows(2))
        .filter_map(|edge| {
            let (x0, y0) = offset(edge[0]);
            let (x1, y1) = offset(edge[1]);
            if x0 == x1 || x0 * x1 > 0. {
                return None;
            }
            let t = x0 / (x0 - x1);
            let right = y0 + t * (y1 - y0);
            let z = edge[0].z + t * (edge[1].z - edge[0].z);
            ((z - centre.z).abs() < 0.25 && right > half_width).then_some(right)
        })
        .min_by(f64::total_cmp)
}

pub(in crate::simulation) fn at_bay(bay: Pose3, pose: Pose3) -> bool {
    let (s, c) = bay.yaw.sin_cos();
    let dx = pose.position.x - bay.position.x;
    let dy = pose.position.y - bay.position.y;
    normalize_angle(pose.yaw - bay.yaw).abs() <= 0.2
        && (dx * c + dy * s).abs() <= 1.1
        && (dx * s - dy * c).abs() <= 0.45
        && (pose.position.z - bay.position.z).abs() <= 0.3
}

impl Visit {
    pub(in crate::simulation) fn new(
        net: &RoadNetwork,
        lane: usize,
        station: f64,
        entrance: Vec3,
        landing: Landing,
        access: Access,
    ) -> Result<Self, CoreError> {
        let refuge = landing == Landing::MotorLaneRefuge;
        let island = landing == Landing::BoardingIsland;
        if !refuge && net.driving_lanes[lane].right_adjacent_lane.is_some() {
            return Err(map_error("Use the curb lane for a pickup"));
        }
        let bay = net.sample_lane_pose(lane, station)?;
        let (s, c) = bay.yaw.sin_cos();
        let dx = entrance.x - bay.position.x;
        let dy = entrance.y - bay.position.y;
        let right = dx * s - dy * c;
        let behind = -dx * c - dy * s;
        let back = if let Some((_, offset)) = access.bus_gate() {
            if (behind - offset).abs() > 0.6 || refuge {
                return Err(map_error(
                    "Place the bus gate beside the front boarding or middle exit door",
                ));
            }
            offset
        } else if island {
            return Err(map_error("Use a scheduled bus for a boarding island"));
        } else if (0.25..=1.6).contains(&behind) {
            behind
        } else {
            return Err(map_error(
                "Put the pickup gate beside the right rear door of the bay",
            ));
        };
        // Admission is only for a short, level gate next to the curb.
        // A passenger may not cross an intervening road to find a car.
        let minimum = if refuge || island { 2.1 } else { 3.2 };
        if !(minimum..=10.).contains(&right) || (entrance.z - bay.position.z).abs() > 0.25 {
            return Err(map_error(
                "Put the passenger gate on the sidewalk to the right of the bay",
            ));
        }
        // A cycle track or another road can run beside the outermost
        // motor lane. The guide must lead all the way across that road,
        // via a crossing, before the final unsignalled approach.
        let door = from_car(bay, back, 1.25);
        for other in &net.driving_lanes {
            if other.index == lane {
                continue;
            }
            for (pair, width) in other.polyline.windows(2).zip(other.widths.windows(2)) {
                let (a, b) = (pair[0], pair[1]);
                let clearance = 0.5 * width[0].max(width[1]) + Pedestrian::RADIUS;
                if a.z.min(b.z) <= door.z + 1.5
                    && a.z.max(b.z) >= door.z - 1.5
                    && walk_area::segment_clearance2(door.xy(), entrance.xy(), a.xy(), b.xy())
                        < clearance * clearance
                {
                    return Err(map_error("The pickup gate crosses another traffic lane"));
                }
            }
        }
        let curb = if refuge {
            // The single-file landing includes a half-metre edge.
            right - 0.5
        } else {
            let half = net.sample_lane_geometry(lane, station)?.width * 0.5;
            let outer = apron_edge(net, lane, bay, back, half);
            if island {
                // On a marked island the separating strip carries the
                // queue. The passenger steps down at the motor-lane edge.
                // The opposite edge must leave the cycle track clear.
                if outer.is_none_or(|edge| right + Pedestrian::RADIUS > edge) {
                    return Err(map_error("Keep the boarding queue inside the separator"));
                }
                half
            } else {
                outer.unwrap_or(half)
            }
        };
        if right < curb + Pedestrian::RADIUS {
            return Err(map_error("Place the passenger gate behind the kerb"));
        }
        Ok(Self {
            bay,
            access,
            gate: if refuge || island {
                entrance
            } else {
                let wait = 3.75_f64.min(right - 0.95).max(curb + 0.55).min(right);
                from_car(bay, back, wait)
            },
            curb,
            waiting: false,
            boarding: None,
            door_time: 0.,
        })
    }

    pub(super) fn boarded(&self) -> bool {
        self.boarding.is_some() && self.door_time >= BOARD_S
    }

    pub(in crate::simulation) fn towards(self, gate: Vec3) -> Box<Self> {
        Box::new(Self { gate, ..self })
    }

    pub(in crate::simulation) fn departure(&self, world: &World) -> Option<(u64, Pose3)> {
        world.traffic.vehicles.iter().find_map(|car| {
            let position = self.door(world, car, 1.6)?;
            if world.pedestrians.alighted.contains_key(&car.id) {
                return None;
            }
            let mut pose = car.pose;
            pose.position = position;
            pose.yaw = normalize_angle(car.pose.yaw - PI * 0.5);
            Some((car.id, pose))
        })
    }

    pub(in crate::simulation) fn accepts(&self, car: &Vehicle, outbound: Option<Headsign>) -> bool {
        let bus = car.vehicle_model == Some(VehicleModel::HigerA10);
        match self.access.service() {
            Some(service) => bus && outbound.or(car.headsign) == Some(service),
            None => !bus,
        }
    }

    fn door(&self, world: &World, car: &Vehicle, minimum_stop: f64) -> Option<Vec3> {
        let doors = car.doors?;
        let (length, width, _) = car.dimensions(world.config);
        let (index, back) = self.access.bus_gate().unwrap_or((REAR, 0.19 * length));
        if car.speed.abs() > 0.04
            || car.accident.is_some()
            || !self.accepts(car, None)
            || (!matches!(self.access, Access::Alight(Some(_)))
                && world.pedestrians.boarded.contains_key(&car.id))
            || !doors.requested[index]
            || doors.fraction[index] < 0.95
            || !at_bay(self.bay, car.pose)
        {
            return None;
        }
        // Don't start a transfer in the final seconds of an automatic
        // stop. A driver in manual control can hold the door open.
        if self.boarding != Some(car.id)
            && car.curb_remaining > 0.
            && car.curb_remaining < minimum_stop
        {
            return None;
        }
        Some(from_car(
            car.pose,
            back,
            width * 0.5 + Pedestrian::RADIUS + 0.11,
        ))
    }
}

impl Pedestrian {
    pub(super) fn alighting_target(&self) -> Option<Vec3> {
        Some(self.walk.journey.as_ref()?.alighting.as_ref()?.gate)
    }

    /// SidewalkWalk also covers the last steps between the lane and the
    /// pavement. Use distance from its edge so seeking and late joins agree.
    pub(in crate::simulation) fn transfer_curb_fraction(&self) -> Option<f64> {
        let journey = self.walk.journey.as_ref()?;
        let visit = journey
            .alighting
            .as_ref()
            .or_else(|| journey.pickup.as_ref().filter(|_| journey.arrived))?;
        let (s, c) = visit.bay.yaw.sin_cos();
        let dx = self.pose.position.x - visit.bay.position.x;
        let dy = self.pose.position.y - visit.bay.position.y;
        Some((0.5 + (dx * s - dy * c - visit.curb) / 0.45).clamp(0., 1.))
    }

    pub(super) fn leave_door(&mut self, target: Vec3, dt: f64) {
        let pace = self.preferred_pace().min(1.28);
        if self.gate_step(target, pace, dt) {
            self.walk.journey.as_mut().unwrap().alighting = None;
        }
    }

    fn gate_step(&mut self, target: Vec3, pace: f64, dt: f64) -> bool {
        let prev = self.pose.position;
        let dx = target.x - prev.x;
        let dy = target.y - prev.y;
        let distance = dx.hypot(dy);
        if distance < 0.02 {
            self.speed = 0.;
            return true;
        }
        let desired = dy.atan2(dx);
        let prior = self.pose.yaw;
        self.pose.yaw = desired;
        let forward = normalize_angle(desired - prior).cos().clamp(0., 1.);
        let speed = pace
            .min((2. * 1.8 * distance).sqrt())
            .min(self.speed + Pedestrian::GAIT_ACCEL * dt)
            * forward;
        self.speed = speed.min(distance / dt);
        self.pose.position = blend_point(prev, target, self.speed * dt / distance);
        false
    }

    pub fn pickup(&self) -> Option<PassengerPickup> {
        let visit = self.walk.journey.as_ref()?.pickup.as_ref()?;
        Some(PassengerPickup {
            bay: visit.bay.position,
            bus_service: visit.access.service(),
            heading: visit.bay.yaw,
            waiting: visit.waiting,
            boarding: visit.boarding.map(EntityId),
        })
    }

    pub(in crate::simulation) fn at_pickup_gate(&self) -> bool {
        self.walk
            .journey
            .as_ref()
            .is_some_and(|j| j.arrived && j.pickup.is_some())
    }

    pub(super) fn in_curb_transfer(&self) -> bool {
        self.at_pickup_gate() || self.alighting_target().is_some()
    }
}

impl World {
    pub(super) fn approach_pickup(&self, person: &mut Pedestrian, dt: f64) {
        let pace = person.preferred_pace().min(1.28);
        let visit = person
            .walk
            .journey
            .as_mut()
            .unwrap()
            .pickup
            .as_mut()
            .unwrap();
        let mut target = visit.gate;
        if visit.boarding.is_some() || visit.waiting {
            let door = self.traffic.vehicles.iter().find_map(|car| {
                let pos = visit.door(self, car, 5.8)?;
                // One party per door. Let the first waiting passenger use
                // the gate if two requests name the same bay.
                if self.pedestrians.walkers.iter().any(|p| {
                    p.id != person.id
                        && p.pickup().is_some_and(|q| {
                            q.boarding == Some(EntityId(car.id))
                                || (q.waiting
                                    && q.bay == visit.bay.position
                                    && q.bus_service == visit.access.service()
                                    && p.id < person.id)
                        })
                }) {
                    return None;
                }
                Some((car.id, pos))
            });
            if let Some((id, pos)) = door {
                target = pos;
                visit.boarding = Some(id);
            } else {
                visit.boarding = None;
                visit.door_time = 0.;
            }
        }
        let arrived = person.gate_step(target, pace, dt);
        let visit = person
            .walk
            .journey
            .as_mut()
            .unwrap()
            .pickup
            .as_mut()
            .unwrap();
        visit.waiting = arrived && visit.boarding.is_none();
        if arrived {
            person.pose.yaw = visit.bay.yaw + PI * 0.5;
            if visit.boarding.is_some() {
                visit.door_time += dt;
            }
            return;
        }
        visit.door_time = 0.;
    }

    pub(in crate::simulation) fn complete_pickups(&mut self) {
        let cars = &self.traffic.vehicles;
        let lookup = |id| {
            cars.binary_search_by_key(&id, |v| v.id)
                .ok()
                .map(|i| &cars[i])
        };
        let entrance = |car: &Vehicle| {
            if car.vehicle_model == Some(VehicleModel::HigerA10) {
                FRONT
            } else {
                REAR
            }
        };
        self.pedestrians.alighted.retain(|&id, _| {
            lookup(id).is_some_and(|v| v.doors.is_some_and(|d| d.fraction[REAR] > 0.))
        });
        let boarded = &mut self.pedestrians.boarded;
        boarded.retain(|&id, _| {
            lookup(id).is_some_and(|v| v.doors.is_some_and(|d| d.fraction[entrance(v)] > 0.))
        });
        self.pedestrians.walkers.retain(|p| {
            if p.at_pickup_gate()
                && !self.ego.drives(p.id)
                && p.accident.is_none()
                && p.has_arrived()
                && let Some(id) = p.pickup().and_then(|q| q.boarding)
                && lookup(id.0)
                    .is_some_and(|car| car.doors.is_some_and(|d| d.requested[entrance(car)]))
            {
                boarded.insert(id.0, p.id);
                return false;
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flush_turning_apron_ends_at_the_raised_platform() {
        let xml = include_str!("../../../tests/data/plaza_crossing.xodr")
            .replace(r#"id="-2" type="sidewalk""#, r#"id="-2" type="border""#);
        let net = RoadNetwork::from_xodr(&crate::parse_xodr(&xml).unwrap(), 1.).unwrap();
        let lane = net
            .driving_lanes
            .iter()
            .find(|l| l.key.lane_id == -1)
            .unwrap();
        let bus = Access::Board(Some("83".to_string().try_into().unwrap()));
        let gate = |y| {
            Visit::new(
                &net,
                lane.index,
                26.,
                Vec3::new(30.302, y, 0.),
                Landing::Curb,
                bus,
            )
        };
        assert!(gate(-5.4).is_err());
        let visit = gate(-6.12).unwrap();
        assert!((visit.curb - 3.75).abs() < 0.01);
        assert!(visit.gate.y < -6.);

        let boarding = |y| {
            Visit::new(
                &net,
                lane.index,
                26.,
                Vec3::new(30.302, y, 0.),
                Landing::BoardingIsland,
                bus,
            )
        };
        let visit = boarding(-4.4).unwrap();
        assert!((visit.curb - 1.75).abs() < 0.01);
        assert!((visit.gate.y + 4.4).abs() < 0.01);
        assert!(boarding(-5.45).is_err());
    }

    #[test]
    fn booking_requires_a_clear_path_from_the_curb() {
        let xml = include_str!("../../../tests/data/plaza_crossing.xodr");
        for kind in ["sidewalk", "driving", "biking"] {
            let source = xml.replace(
                r#"id="-2" type="sidewalk"#,
                &format!(r#"id="-2" type="{kind}"#),
            );
            let network = RoadNetwork::from_xodr(&crate::parse_xodr(&source).unwrap(), 1.).unwrap();
            let lane = network
                .driving_lanes
                .iter()
                .find(|l| l.key.lane_id == -1)
                .unwrap();
            let booking = Visit::new(
                &network,
                lane.index,
                26.,
                Vec3::new(25., -8.17, 0.),
                Landing::Curb,
                Access::Board(None),
            );
            assert_eq!(booking.is_ok(), kind == "sidewalk", "{kind}");
        }
    }
}
