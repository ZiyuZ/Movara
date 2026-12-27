//! Placed participants and recurring pedestrian departures use stable lane identities.
//! A schedule owns demand, while each admitted actor gets a fresh world identity.
use super::{LaneKey, Pedestrian, PedestrianPace, RoadNetwork, WalkRoute, WalkingPath, World};
use crate::{CoreError, Vec2, Vec3, road_layout::map_error};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Population {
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
    pub name: String,
    pub start: Location,
    pub speed_mps: f64,
    pub exit: Option<LaneKey>,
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
    admitted: u64,
}
impl WalkStream {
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
        net.sidewalk_keys
            .iter()
            .position(|key| *key == self.key)
            .ok_or_else(|| map_error("The planned sidewalk no longer exists"))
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
        let path = &paths[sidewalk];
        let s = path.station_at(xy);
        let mut pose = path.pose(s, 1.)?;
        pose.position = position;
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
    pub fn plan_walk(
        &mut self,
        id: u64,
        p: &PlannedWalk,
    ) -> Result<Option<(WalkRoute, Vec<Vec3>)>, CoreError> {
        let route = if let Some(dest) = &p.destination {
            Some(self.set_pedestrian_point(id, dest.sidewalk(&self.map.network)?, dest.point())?)
        } else {
            None
        };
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
            if let Some(exit) = &c.exit {
                let car = &self.traffic.vehicles[i];
                let path = self.map.network.route_to_exit(
                    car.lane_index,
                    car.s_along_lane,
                    exit,
                    &self.map.lane_permissions,
                )?;
                self.assign_trip(car.id, &path, super::RoutePolicy::Fixed)?;
            }
        }
        for (index, p) in pop.walkers.iter().enumerate() {
            if p.schedule.is_some() {
                self.preview_walk(p)?;
                self.pedestrians.walk_streams.push(WalkStream {
                    index,
                    plan: p.clone(),
                    admitted: 0,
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
            let id = self.next_entity_id;
            let mut person = stream.plan.start.place(
                &self.map.network,
                &self.map.sidewalks,
                id,
                stream.index,
            )?;
            if self
                .pedestrians
                .walkers
                .iter()
                .any(|other| person.overlaps_user(person.pose, other))
                || self
                    .path_riders()
                    .any(|other| person.overlaps_user(person.pose, &other))
                || self.crossing_body_blocked(&person, person.pose)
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
            self.pedestrians.walk_streams[i].admitted += 1;
            self.next_entity_id += 1;
        }
        Ok(())
    }
}
