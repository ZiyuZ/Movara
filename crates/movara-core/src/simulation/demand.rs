//! Deterministic OD demand. Admission is explicit at tick zero and after each
//! successful simulation step, independent of how many frames a client reads.
use super::{MotorRoute as Route, RoadNetwork, RoutePolicy, World};
use crate::{CoreError, TrafficModelPreset, road_layout::parameter_error};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, CoreError>;

/// One passenger stop on a recurring OD movement. Store coordinates and a
/// stable lane key in the plan. Resolve the station on each compiled network.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Deserialize, Serialize, Debug, Clone, PartialEq)]
pub struct FlowStop {
    #[cfg_attr(feature = "ts-export", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Outbound destination displayed when the bus opens at a terminus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional, type = "string"))]
    pub next_headsign: Option<crate::Headsign>,
    pub at: super::population::Location,
    /// Zero pins the itinerary to the specified lane without a passenger call.
    pub seconds: f64,
}

impl FlowStop {
    pub fn valid_duration(&self) -> bool {
        self.seconds == 0. || (1.0..=86400.).contains(&self.seconds)
    }
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct Flow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<crate::VehicleModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headsign: Option<crate::Headsign>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<FlowStop>,
    pub entry: usize,
    pub exit: usize,
    #[serde(default)]
    pub policy: RoutePolicy,
    pub rate: u32,
    #[serde(default)]
    pub start_s: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<std::num::NonZeroU32>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    Light,
    Normal,
    Busy,
}

// Prefer direct trips into the network. The chord/path ratio penalizes loops,
// and a forward exit heading gives through traffic a larger share than turns.
fn weight(net: &RoadNetwork, r: &Route) -> f64 {
    let start = &net.driving_lanes[r.lanes[0]].polyline;
    let end = &net.driving_lanes[r.exit].polyline;
    let a = start[0];
    let b = start[1];
    let c = end[end.len() - 2];
    let d = end[end.len() - 1];
    let heading = (b.y - a.y).atan2(b.x - a.x);
    let turn = (d.y - c.y).atan2(d.x - c.x) - heading;
    let direct = ((d.x - a.x).hypot(d.y - a.y) / r.distance.max(1.)).clamp(0.05, 1.);
    // Prefer an entrance and exit aligned with the intended movement.
    // Keep all pairs available for explicit demand and larger samples.
    let mut weight = direct * direct * (1.1 + turn.cos());
    for pair in r.lanes.windows(2) {
        let lane = &net.driving_lanes[pair[0]];
        if lane.left_adjacent_lane == Some(pair[1]) || lane.right_adjacent_lane == Some(pair[1]) {
            weight *= if lane.length < 4. * lane.speed_limit {
                0.1
            } else {
                0.5
            };
        }
    }
    weight
}

// Several consecutive connectors can make up a single junction movement.
fn revisits_junction(net: &RoadNetwork, route: &Route) -> bool {
    let mut visited = BTreeSet::new();
    let mut previous = None;
    for &lane in &route.lanes {
        let current = net.driving_lanes[lane].junction_id;
        if current != previous && current.is_some_and(|id| !visited.insert(id)) {
            return true;
        }
        previous = current;
    }
    false
}

// Only propose a draft. Generation and playback use independent RNG streams.
pub fn generate(
    net: &RoadNetwork,
    seed: u64,
    density: Density,
    occupied: &[usize],
) -> Result<Vec<Flow>> {
    generate_count(net, seed, density, occupied, None)
}

/// Explicit counts sample distinct OD pairs, spreading across entries before
/// splitting an entry again. Density still sets the total rate of each entry.
pub fn generate_count(
    net: &RoadNetwork,
    seed: u64,
    density: Density,
    occupied: &[usize],
    count: Option<usize>,
) -> Result<Vec<Flow>> {
    let mut ranked = vec![];
    let nominal = match density {
        Density::Light => 160.,
        Density::Normal => 360.,
        Density::Busy => 700.,
    };
    let mut flows = Vec::new();
    let permissions = super::lane_permissions::LanePermissions::build(net)?;
    for &entry in &net.entry_lanes {
        if !net.is_motor_entry(entry) || occupied.contains(&entry) {
            continue;
        }
        let mut rng = crate::DeterministicRng::from_seed_and_entity(seed, entry as u64);
        let mut options = net
            .routes_with_permissions(entry, &permissions)?
            .into_iter()
            .map(|r| {
                let key = -(1. - rng.next_f64()).ln() / weight(net, &r);
                (r.exit, key, revisits_junction(net, &r))
            })
            .collect::<Vec<_>>();
        // A particular exit lane can require driving around a block even when
        // another lane leads there directly. Keep loops only when unavoidable.
        if options.iter().any(|o| !o.2) {
            options.retain(|o| !o.2);
        }
        // Weighted sampling without replacement avoids duplicate flows.
        options.sort_by(|a, b| a.1.total_cmp(&b.1));
        let Some(&(primary, _, _)) = options.first() else {
            continue;
        };
        let rate = (nominal * rng.next_range_f64(0.72, 1.28)).round() as u32;
        if count.is_some() {
            let priority = rng.next_u64();
            let first = rng.next_range_f64(0., 3600. / f64::from(rate)) as u32;
            for (rank, (exit, _, _)) in options.into_iter().take(rate as usize).enumerate() {
                ranked.push((rank, priority, entry, exit, rate, first));
            }
            continue;
        }
        let turn = if options.len() > 1 && rng.next_f64() < 0.55 {
            (f64::from(rate) * rng.next_range_f64(0.18, 0.40)).round() as u32
        } else {
            0
        };
        let first = rng.next_range_f64(0., 3600. / f64::from(rate)) as u32;
        flows.push(Flow {
            model: None,
            headsign: None,
            stops: vec![],
            policy: RoutePolicy::Adaptive,
            entry,
            exit: primary,
            rate: rate - turn,
            start_s: first,
            count: None,
        });
        if turn > 0 {
            flows.push(Flow {
                model: None,
                headsign: None,
                stops: vec![],
                policy: RoutePolicy::Adaptive,
                entry,
                exit: options[1].0,
                rate: turn,
                start_s: first + (3600 / rate).max(1),
                count: None,
            });
        }
    }
    if let Some(n) = count {
        if n == 0 || n > ranked.len() {
            return Err(parameter_error(
                "flow_count",
                format!("Available OD pairs: {}", ranked.len()),
            ));
        }
        ranked.sort_unstable();
        ranked.truncate(n);
        let mut counts = BTreeMap::new();
        for &(_, _, entry, _, _, _) in &ranked {
            *counts.entry(entry).or_insert(0u32) += 1;
        }
        for (rank, _, entry, exit, rate, first) in ranked {
            let total = counts[&entry];
            let i = rank as u32;
            flows.push(Flow {
                model: None,
                headsign: None,
                stops: vec![],
                entry,
                exit,
                rate: rate / total + u32::from(i < rate % total),
                start_s: first + i * (3600 / rate).max(1),
                policy: RoutePolicy::Adaptive,
                count: None,
            });
        }
    }
    Ok(flows)
}

#[derive(Debug, Clone)]
pub struct Stream {
    hz: u32,
    calls: std::sync::Arc<[super::routing::CurbCall]>,
    route: Route,
    flow: Flow,
    admitted: u64,
    extra: std::collections::VecDeque<u64>,
    extra_admitted: u64,
}

impl World {
    pub(super) fn validate_demand_model(&self, preset: TrafficModelPreset) -> Result<()> {
        if preset == TrafficModelPreset::CarlaTm
            && (self
                .demand
                .streams
                .iter()
                .any(|s| s.flow.policy != RoutePolicy::Fixed)
                || self
                    .traffic
                    .vehicles
                    .iter()
                    .filter_map(|v| v.motor_trip())
                    .any(|trip| trip.policy() != RoutePolicy::Fixed))
        {
            return Err(parameter_error("demand", "CARLA TM requires a fixed route"));
        }
        Ok(())
    }

    /// Bind the schedule to this compiled network. Use a fixed clock of `hz` ticks per second.
    pub fn configure_demand(&mut self, flows: Vec<Flow>, hz: u32) -> Result<()> {
        if hz == 0 {
            return Err(parameter_error("hz", "expected a positive tick rate"));
        }
        if self
            .pedestrians
            .walk_streams
            .iter()
            .any(|s| u64::from(s.schedule().rate.get()) > 3600 * u64::from(hz))
        {
            return Err(parameter_error(
                "demand",
                "Choose at most one pedestrian per simulation step for each flow",
            ));
        }
        if self.traffic_model() == TrafficModelPreset::CarlaTm
            && flows.iter().any(|f| f.policy != RoutePolicy::Fixed)
        {
            return Err(parameter_error("demand", "CARLA TM requires a fixed route"));
        }
        let net = &self.map.network;
        let mut by_entry = BTreeMap::new();
        let mut requested = BTreeSet::new();
        self.demand.streams = flows
            .into_iter()
            .map(|f| {
                if f.rate == 0 || u64::from(f.rate) > 3600 * u64::from(hz) {
                    return Err(parameter_error(
                        "demand",
                        "Choose a positive flow up to one vehicle per simulation step",
                    ));
                }
                let options = match by_entry.entry(f.entry) {
                    std::collections::btree_map::Entry::Vacant(slot) => slot
                        .insert(net.routes_with_permissions(f.entry, &self.map.lane_permissions)?),
                    std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
                };
                let mut route = net
                    .route_for_exit(options, f.exit, f.policy)
                    .filter(|_| requested.insert((f.entry, f.exit, f.policy)))
                    .cloned()
                    .ok_or_else(|| {
                        parameter_error(
                            "demand",
                            "Choose a reachable exit without an existing flow from this entry",
                        )
                    })?;
                if let Some(model) = f.model
                    && !model.fits(&net.driving_lanes[f.entry])
                {
                    return Err(parameter_error(
                        "model",
                        "Vehicle does not fit the entry lane",
                    ));
                }
                let calls = if !f.stops.is_empty() {
                    if f.policy != RoutePolicy::Fixed {
                        return Err(parameter_error(
                            "stop",
                            "Passenger stops require a fixed route",
                        ));
                    }
                    let (service, calls) = self
                        .map
                        .route_via_curb(f.entry, f.exit, &f.stops, f.model)?;
                    route = service;
                    calls.into()
                } else {
                    Default::default()
                };
                Ok(Stream {
                    hz,
                    calls,
                    route,
                    flow: f,
                    admitted: 0,
                    extra: Default::default(),
                    extra_admitted: 0,
                })
            })
            .collect::<Result<_>>()?;
        self.demand.demand_hz = hz;
        Ok(())
    }
    pub fn demand(&self) -> &[Stream] {
        &self.demand.streams
    }
}

impl Stream {
    pub(super) fn due_at(&self, time: f64) -> bool {
        self.next_due((time * f64::from(self.hz)).round() as u64 + 1)
            .is_some()
    }
    pub fn path(&self) -> &[usize] {
        &self.route.lanes
    }

    // Count scheduled departures, including vehicles still waiting outside.
    fn planned(&self, tick: u64) -> u64 {
        let start = u64::from(self.flow.start_s) * u64::from(self.hz);
        let Some(elapsed) = tick.checked_sub(start) else {
            return 0;
        };
        let intervals =
            u128::from(elapsed) * u128::from(self.flow.rate) / (3600 * u128::from(self.hz));
        let total = (intervals as u64).saturating_add(1);
        self.flow
            .count
            .map_or(total, |n| total.min(u64::from(n.get())))
    }

    // Compare (tick * rate) exactly. Equal requests prefer a scheduled car.
    fn next_due(&self, tick: u64) -> Option<(u128, Option<u64>)> {
        let rate = u128::from(self.flow.rate);
        let regular = (self.admitted < self.planned(tick)).then(|| {
            (u128::from(self.flow.start_s) * rate + 3600 * u128::from(self.admitted))
                * u128::from(self.hz)
        });
        if let Some(&when) = self.extra.front().filter(|&&t| t <= tick) {
            let extra = u128::from(when) * rate;
            if regular.is_none_or(|due| extra < due) {
                return Some((extra, Some(when)));
            }
        }
        regular.map(|due| (due, None))
    }
    /// Total requests and admissions, including additional vehicles.
    pub fn counts(&self, tick: u64) -> [u64; 2] {
        [
            self.planned(tick) + self.extra_admitted + self.extra.len() as u64,
            self.admitted + self.extra_admitted,
        ]
    }
    pub fn additional_counts(&self) -> [u64; 2] {
        [
            self.extra.len() as u64 + self.extra_admitted,
            self.extra_admitted,
        ]
    }
}

/// Identity of an actual admission, including its source in the configured demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admission {
    pub vehicle: u64,
    pub stream: usize,
    pub requested_at: Option<u64>,
}

// One queue per lane. Compare exact due times without
// accumulating floating point error. Equal times keep the user's list order.
impl World {
    /// Request one additional vehicle at the current simulation tick. Service
    /// uses the same safety checks and entry order as regular departures.
    pub fn request_vehicle(&mut self, index: usize, tick: u64) -> Result<()> {
        let stream = self
            .demand
            .streams
            .get_mut(index)
            .ok_or_else(|| parameter_error("demand", "Unknown flow"))?;
        if stream.extra.back().is_some_and(|&prior| prior > tick) {
            return Err(parameter_error(
                "demand",
                "Departure requests must be chronological",
            ));
        }
        stream.extra.push_back(tick);
        Ok(())
    }
    pub(crate) fn admit_at_time(&mut self, seconds: f64) -> Result<()> {
        if !self.demand.streams.is_empty() || !self.pedestrians.walk_streams.is_empty() {
            let tick = (seconds * f64::from(self.demand.demand_hz) + 1e-7).floor() as u64;
            self.admit_demand(tick)?;
        }
        Ok(())
    }
    pub fn admit_demand(&mut self, tick: u64) -> Result<Vec<Admission>> {
        self.admit_walkers(tick)?;
        let streams = &self.demand.streams;
        let mut heads = BTreeMap::<usize, (usize, u128, Option<u64>)>::new();
        for (i, s) in streams.iter().enumerate() {
            let Some((due, requested)) = s.next_due(tick) else {
                continue;
            };
            let candidate = (i, due, requested);
            heads
                .entry(s.path()[0])
                .and_modify(|head| {
                    if due * u128::from(streams[head.0].flow.rate)
                        < head.1 * u128::from(s.flow.rate)
                    {
                        *head = candidate;
                    }
                })
                .or_insert(candidate);
        }
        let mut admissions = Vec::new();
        for (entry, (index, _, requested_at)) in heads {
            let model = self.demand.streams[index].flow.model;
            if let Some(id) = self.enter_model(entry, model)? {
                self.traffic.vehicles.last_mut().unwrap().headsign =
                    self.demand.streams[index].flow.headsign;
                let path = self.demand.streams[index].route.lanes.clone();
                self.assign_trip(id, &path, self.demand.streams[index].flow.policy)?;
                if !self.demand.streams[index].calls.is_empty() {
                    self.traffic
                        .vehicles
                        .last_mut()
                        .unwrap()
                        .motor_trip_mut()
                        .unwrap()
                        .calls = self.demand.streams[index].calls.clone();
                }
                if self.traffic_model() == TrafficModelPreset::MovaraNative {
                    let car = self.traffic.vehicles.last().unwrap();
                    debug_assert_eq!(car.id, id);
                    let params = super::lane_change::driver_parameters(
                        self.traffic_model_params(),
                        car.driver_profile,
                    );
                    if let Some(distance) = self.map.lane_permissions.distance_to_change(
                        &self.map.network,
                        &path,
                        0.,
                        car.dimensions(self.config).0 + params.min_gap_m,
                        car.upcoming_stop(),
                    ) {
                        let braking =
                            params.comfort_decel * self.effective_friction_at(car.pose.position);
                        let speed = car.speed.min((2. * braking * distance).sqrt());
                        self.traffic.vehicles.last_mut().unwrap().speed = speed;
                    }
                }
                let stream = &mut self.demand.streams[index];
                if requested_at.is_some() {
                    stream.extra.pop_front();
                    stream.extra_admitted += 1;
                } else {
                    stream.admitted += 1;
                }
                admissions.push(Admission {
                    vehicle: id,
                    stream: index,
                    requested_at,
                });
            }
        }
        Ok(admissions)
    }
}
