//! Placed participants and recurring pedestrian departures use stable lane identities.
//! A schedule owns demand, while each admitted actor gets a fresh world identity.
use super::{
    LaneKey, Pedestrian, PedestrianPace, RoadNetwork, WalkRoute, WalkingPath, World,
    pedestrians::pickup::{Access, Landing, Visit},
};
use crate::{CoreError, Vec2, Vec3, road_layout::map_error};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Population {
    /// Repeating mix for generated traffic. Placed vehicles select their model directly.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub fleet: Option<Vec<crate::FleetEntry>>,
    pub regulate: bool,
    pub vehicles: Vec<PlacedVehicle>,
    pub walkers: Vec<PlannedWalk>,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    pub key: LaneKey,
    pub x: f64,
    pub y: f64,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedVehicle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub model: Option<crate::VehicleModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "string"))]
    pub headsign: Option<crate::Headsign>,
    pub name: String,
    pub start: Location,
    pub speed_mps: f64,
    pub exit: Option<LaneKey>,
    /// Ordered via lanes and curb visits before the chosen exit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub stops: Option<Vec<super::demand::FlowStop>>,
    /// Optional voluntary curb occupation at the initial position.
    #[serde(default)]
    pub curb_stop: Option<CurbStop>,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurbStop {
    pub seconds: f64,
    pub loading: bool,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedWalk {
    pub name: String,
    pub start: Location,
    pub destination: Option<Location>,
    /// Motor bay served by an unobstructed gate at the end of this plaza walk.
    /// The destination is on the passenger concourse, not on the road.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub pickup: Option<Location>,
    /// Start this scheduled walk when a car opens its rear passenger
    /// door at the bay. The start is the safe landing on a plaza guide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub dropoff: Option<Location>,
    /// Match a specific bus headsign. Board at the front, alight in the middle.
    /// An ordinary booking uses the right rear door of a passenger car.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "string"))]
    pub bus_service: Option<crate::Headsign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub backpack: Option<crate::entity::Backpack>,
    pub pace: PedestrianPace,
    #[serde(default)]
    pub speed_mps: Option<f64>,
    pub schedule: Option<WalkSchedule>,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WalkSchedule {
    pub rate: NonZeroU32,
    pub start_s: u32,
    pub count: Option<NonZeroU32>,
}
#[derive(Debug, Clone)]
pub(super) struct WalkStream {
    index: usize,
    plan: PlannedWalk,
    dropoff: Option<Visit>,
    ready: bool,
    admitted: u64,
}
impl WalkStream {
    pub(super) fn open_bay(
        &self,
        target: Option<Vec3>,
        car: &super::Vehicle,
        outbound: Option<crate::Headsign>,
    ) -> Option<crate::Pose3> {
        let visit = self.dropoff.as_ref()?;
        if !visit.accepts(car, outbound) {
            return None;
        }
        let here = car.pose.position;
        let bay = visit.bay;
        let spot = target.unwrap_or(here);
        let position = bay.position;
        let distance = (spot.x - position.x).hypot(spot.y - position.y);
        (self.ready
            && (here.z - position.z).abs() <= 0.3
            && (here.x - position.x).hypot(here.y - position.y) <= 32.
            && distance <= if target.is_some() { 1.2 } else { 2.5 })
        .then_some(bay)
    }

    pub(super) fn schedule(&self) -> &WalkSchedule {
        self.plan
            .schedule
            .as_ref()
            .expect("only scheduled walks create streams")
    }
}
impl Population {
    pub fn validate(&self) -> Result<(), CoreError> {
        let mut names = std::collections::BTreeSet::new();
        for p in &self.walkers {
            if p.name.trim().is_empty() || !names.insert(p.name.trim()) {
                return Err(map_error("Choose a unique pedestrian name"));
            }
            let pace = p
                .speed_mps
                .map(PedestrianPace::from_speed)
                .transpose()?
                .unwrap_or(p.pace);
            if p.schedule.is_some() && (p.destination.is_none() || pace == PedestrianPace::Hold) {
                return Err(map_error(
                    "Walking flows require a destination and a moving pace",
                ));
            }
            if p.schedule.is_some() && p.destination.as_ref() == Some(&p.start) {
                return Err(map_error("Choose a different pedestrian destination"));
            }
            if p.dropoff.is_some() && p.schedule.is_none() {
                return Err(map_error(
                    "Schedule a walking flow for passengers leaving a car",
                ));
            }
            if p.bus_service.is_some() && p.pickup.is_none() && p.dropoff.is_none() {
                return Err(map_error(
                    "Choose a pickup or dropoff bay for a bus service",
                ));
            }
        }
        names.clear();
        for car in &self.vehicles {
            if car.name.trim().is_empty() || !names.insert(car.name.trim()) {
                return Err(map_error("Choose a unique vehicle name"));
            }
            if !car.speed_mps.is_finite() || car.speed_mps < 0. {
                return Err(map_error("Invalid initial speed"));
            }
        }
        Ok(())
    }
}
impl Location {
    pub(super) fn point(&self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }
    pub fn sidewalk(&self, net: &RoadNetwork) -> Result<usize, CoreError> {
        // A guide has no physical lane. Lane zero is reserved for the
        // reference line and can never be a sidewalk in OpenDRIVE.
        if self.key.road_id == "plaza"
            && self.key.lane_id == 0
            && !self.key.opposite
            && self.key.section_index < net.view.plaza_walks.len()
        {
            return Ok(net.sidewalk_keys.len() + self.key.section_index);
        }
        net.sidewalk_keys
            .iter()
            .position(|key| *key == self.key)
            .ok_or_else(|| map_error("The planned sidewalk no longer exists"))
    }
    fn guide_station(&self, path: &WalkingPath) -> Result<f64, CoreError> {
        let xy = self.point();
        xy.validate_finite("plaza")?;
        let s = path.station_at(xy);
        let p = path.pose(s, 1.)?.position;
        if (p.x - self.x).hypot(p.y - self.y) > path.half_width - Pedestrian::RADIUS {
            return Err(map_error("Choose a point on the plaza guide"));
        }
        Ok(s)
    }
    pub(super) fn motor_position(&self, net: &RoadNetwork) -> Result<(usize, f64), CoreError> {
        let lane = net
            .driving_lanes
            .iter()
            .find(|l| l.key == self.key && !l.bicycle_only && !l.is_junction_lane)
            .ok_or_else(|| map_error("Choose a motor lane outside a junction"))?;
        let (d, s) = lane
            .polyline
            .windows(2)
            .enumerate()
            .map(|(i, w)| {
                let (t, d) = super::walk_area::projection(self.point(), w[0].xy(), w[1].xy());
                (
                    d,
                    lane.stations[i] + (lane.stations[i + 1] - lane.stations[i]) * t,
                )
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .ok_or_else(|| map_error("Missing vehicle lane"))?;
        if !d.is_finite() || d > 4. {
            return Err(map_error("Reposition the vehicle on its lane"));
        }
        if lane.closed_motor {
            return Err(map_error("The vehicle lane is closed to motor traffic"));
        }
        Ok((lane.index, s))
    }
    pub(super) fn place(
        &self,
        net: &RoadNetwork,
        paths: &[WalkingPath],
        id: u64,
        index: usize,
    ) -> Result<Pedestrian, CoreError> {
        let sidewalk = self.sidewalk(net)?;
        let xy = self.point();
        let path = &paths[sidewalk];
        let (s, pose) = if sidewalk >= net.sidewalk_keys.len() {
            let s = self.guide_station(path)?;
            (s, path.pose(s, 1.)?)
        } else {
            let area = net
                .view
                .road_surfaces
                .iter()
                .find(|s| s.kind == "sidewalk" && s.key == self.key)
                .ok_or_else(|| map_error("Missing sidewalk surface"))?;
            let position = area
                .ground(xy)
                .ok_or_else(|| map_error("Choose a point inside the sidewalk"))?;
            if !area.clear_step(xy, xy) {
                return Err(map_error("Keep at least 0.35 m from the curb"));
            }
            let s = path.station_at(xy);
            let mut pose = path.pose(s, 1.)?;
            pose.position = position;
            (s, pose)
        };
        Ok(Pedestrian {
            id,
            pose,
            planned: Some(index),
            sidewalk_index: sidewalk,
            s_along_path: s,
            behavior: crate::PedestrianBehaviorState::SidewalkWalk {
                waypoint_index: sidewalk,
            },
            speed: 0.,
            running: false,
            direction: 1.,
            accident: None,
            sudden_cross: None,
            cyclist: false,
            walk: Default::default(),
        })
    }
}

impl World {
    fn passenger_gate(
        &self,
        bay: &Location,
        landing: &Location,
        access: Access,
    ) -> Result<Visit, CoreError> {
        let sidewalk = landing.sidewalk(&self.map.network)?;
        if sidewalk < self.map.network.sidewalk_keys.len() {
            return Err(map_error("Use a plaza guide for the passenger gate"));
        }
        let path = &self.map.sidewalks[sidewalk];
        let entry = path.pose(landing.guide_station(path)?, 1.)?.position;
        let (lane, s) = bay.motor_position(&self.map.network)?;
        let landing = if self.map.refuge_at(lane, s) == Some(sidewalk) {
            Landing::MotorLaneRefuge
        } else if self
            .map
            .pedestrian_crossings
            .iter()
            .flatten()
            .any(|c| c.sidewalks.iter().any(|&(id, _)| id == sidewalk))
        {
            // Only a marked refuge crossing can attach directly to a
            // plaza guide. A nearby cycle lane on its own is insufficient.
            Landing::BoardingIsland
        } else {
            Landing::Curb
        };
        Visit::new(&self.map.network, lane, s, entry, landing, access)
    }

    pub fn plan_walk(
        &mut self,
        id: u64,
        p: &PlannedWalk,
    ) -> Result<Option<(WalkRoute, Vec<Vec3>)>, CoreError> {
        let transfer = if let Some(bay) = &p.pickup {
            let end = p
                .destination
                .as_ref()
                .ok_or_else(|| map_error("Choose a pickup gate"))?;
            Some(self.passenger_gate(bay, end, Access::Board(p.bus_service))?)
        } else {
            None
        };
        let route = if let Some(dest) = &p.destination {
            let sidewalk = dest.sidewalk(&self.map.network)?;
            if sidewalk >= self.map.network.sidewalk_keys.len() {
                let goal = super::SidewalkPosition {
                    sidewalk,
                    s: dest.guide_station(&self.map.sidewalks[sidewalk])?,
                };
                let (index, from) = self.walk_start(id)?;
                let preview = self.pedestrian_route_preview(from, goal)?;
                self.assign_walk(index, Some(preview.0.clone()), Vec::new());
                Some(preview)
            } else {
                Some(self.set_pedestrian_point(id, sidewalk, dest.point())?)
            }
        } else {
            None
        };
        let person = self
            .pedestrians
            .walkers
            .iter_mut()
            .find(|person| person.id == id)
            .ok_or_else(|| map_error("Missing pedestrian"))?;
        person.walk.backpack = p.backpack;
        if p.dropoff.is_some() && person.walk.journey.is_none() {
            return Err(map_error("A passenger leaving a car needs a walking route"));
        }
        if let Some(visit) = transfer {
            let journey = person
                .walk
                .journey
                .as_mut()
                .ok_or_else(|| map_error("A pickup needs a walking route to the gate"))?;
            journey.pickup = Some(Box::new(visit));
        }
        if let Some(speed) = p.speed_mps {
            self.set_pedestrian_speed(id, speed)?;
        } else {
            self.set_pedestrian_pace(id, p.pace)?;
        }
        Ok(route)
    }
    /// Query a departure without occupying space or consuming a runtime ID.
    pub fn preview_walk(
        &mut self,
        p: &PlannedWalk,
    ) -> Result<Option<(WalkRoute, Vec<Vec3>)>, CoreError> {
        if let Some(bay) = &p.dropoff {
            self.passenger_gate(bay, &p.start, Access::Alight(p.bus_service))?;
        }
        let preview = p.start.place(
            &self.map.network,
            &self.map.sidewalks,
            self.next_entity_id,
            usize::MAX,
        )?;
        self.pedestrians.walkers.push(preview);
        let result = self.plan_walk(self.next_entity_id, p);
        self.pedestrians.walkers.pop();
        result
    }
    pub(super) fn bind_population(&mut self, pop: &Population) -> Result<(), CoreError> {
        for (i, c) in pop.vehicles.iter().enumerate() {
            if let Some(stops) = c.stops.as_deref().filter(|s| !s.is_empty()) {
                let car = &self.traffic.vehicles[i];
                let net = &self.map.network;
                let exit = net
                    .exit_lanes
                    .iter()
                    .copied()
                    .find(|&i| Some(&net.driving_lanes[i].key) == c.exit.as_ref())
                    .ok_or_else(|| {
                        crate::road_layout::parameter_error("stops", "Choose an exit lane")
                    })?;
                let route_from = |s| {
                    self.map
                        .route_via_from((car.lane_index, s), exit, stops, c.model)
                };
                let (mut route, mut calls) = route_from(car.s_along_lane)?;
                let first = calls.first().map(|c| (c.lane, c.align_at));
                if let Some(later) = self.missed_launch(car, &route.lanes, first) {
                    (route, calls) = route_from(later)?;
                }
                self.assign_trip(car.id, &route.lanes, super::RoutePolicy::Fixed)?;
                self.traffic.vehicles[i].motor_trip_mut().unwrap().calls = calls.into();
            } else if let Some(exit) = &c.exit {
                let car = &self.traffic.vehicles[i];
                let route_from = |s| {
                    self.map.network.route_to_exit(
                        car.lane_index,
                        s,
                        exit,
                        &self.map.lane_permissions,
                    )
                };
                let mut path = route_from(car.s_along_lane)?;
                if let Some(later) = self.missed_launch(car, &path, None) {
                    path = route_from(later)?;
                }
                self.assign_trip(car.id, &path, super::RoutePolicy::Fixed)?;
            }
        }
        for (index, p) in pop.walkers.iter().enumerate() {
            if p.schedule.is_some() {
                self.preview_walk(p)?;
                self.pedestrians.walk_streams.push(WalkStream {
                    index,
                    plan: p.clone(),
                    dropoff: p
                        .dropoff
                        .as_ref()
                        .map(|bay| {
                            self.passenger_gate(bay, &p.start, Access::Alight(p.bus_service))
                        })
                        .transpose()?,
                    admitted: 0,
                    ready: false,
                });
            } else {
                let id = self
                    .pedestrians
                    .walkers
                    .iter()
                    .find(|v| v.planned == Some(index))
                    .unwrap()
                    .id;
                self.plan_walk(id, p)?;
            }
        }
        Ok(())
    }
    pub fn walking_counts(&self) -> impl Iterator<Item = (usize, u64)> + '_ {
        self.pedestrians
            .walk_streams
            .iter()
            .map(|s| (s.index, s.admitted))
    }
    pub(super) fn admit_walkers(&mut self, tick: u64) -> Result<(), CoreError> {
        if self.pedestrians.walk_streams.is_empty() {
            return Ok(());
        }
        self.pedestrians.walkers.retain(|p| {
            self.ego.drives(p.id)
                // Only complete_pickups can retire a booked traveller. A door
                // command can still abort the last step into the vehicle.
                || p.at_pickup_gate()
                || !p.has_arrived()
                || !self
                    .pedestrians
                    .walk_streams
                    .iter()
                    .any(|s| Some(s.index) == p.planned)
        });
        let hz = u64::from(self.demand.demand_hz);
        for i in 0..self.pedestrians.walk_streams.len() {
            let stream = &self.pedestrians.walk_streams[i];
            let schedule = stream.schedule();
            let start = u64::from(schedule.start_s) * hz;
            if tick < start
                || schedule
                    .count
                    .is_some_and(|n| stream.admitted >= u64::from(n.get()))
                || u128::from(tick - start) * u128::from(schedule.rate.get())
                    < u128::from(stream.admitted) * 3600 * u128::from(hz)
            {
                continue;
            }
            // A booking stream can have only one passenger at a time.
            // Keep the next departure pending when service is delayed.
            if stream.plan.pickup.is_some()
                && self
                    .pedestrians
                    .walkers
                    .iter()
                    .any(|p| p.planned == Some(stream.index))
            {
                continue;
            }
            if stream.dropoff.is_some() {
                self.pedestrians.walk_streams[i].ready = true;
            }
            let stream = &self.pedestrians.walk_streams[i];
            let departure = if let Some(visit) = &stream.dropoff {
                let Some((car, door)) = visit.departure(self) else {
                    continue;
                };
                Some((car, door, *visit))
            } else {
                None
            };
            let id = self.next_entity_id;
            let mut person = stream.plan.start.place(
                &self.map.network,
                &self.map.sidewalks,
                id,
                stream.index,
            )?;
            // Check the actual spawn pose, including fleet traffic and walkers
            // already on the pavement. Route planning still starts at the guide.
            let pose = departure.map_or(person.pose, |(_, pose, _)| pose);
            if self
                .pedestrians
                .walkers
                .iter()
                .any(|other| person.overlaps_user(pose, other))
                || self
                    .path_riders()
                    .any(|other| person.overlaps_user(pose, &other))
                || self.crossing_body_blocked(&person, pose)
            {
                continue;
            }
            let plan = stream.plan.clone();
            let mut rng = crate::DeterministicRng::from_seed_and_entity(
                self.traffic.driver_mix.seed ^ 0x7761_6c6b,
                id,
            );
            person.walk.pace = rng.next_range_f64(1.2, 1.45);
            self.pedestrians.walkers.push(person);
            if let Err(e) = self.plan_walk(id, &plan) {
                self.pedestrians.walkers.pop();
                return Err(e);
            }
            if let Some((car, door, visit)) = departure {
                let person = self.pedestrians.walkers.last_mut().unwrap();
                let journey = person
                    .walk
                    .journey
                    .as_mut()
                    .ok_or_else(|| map_error("Missing passenger departure route"))?;
                journey.alighting = Some(visit.towards(person.pose.position));
                person.pose = door;
                person.speed = 0.;
                self.pedestrians.alighted.insert(car, id);
            }
            self.pedestrians.walk_streams[i].admitted += 1;
            self.pedestrians.walk_streams[i].ready = false;
            self.next_entity_id += 1;
        }
        Ok(())
    }
}
