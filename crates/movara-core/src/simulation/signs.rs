//! Lane-local traffic rules. Stations increase in the direction of travel.

use super::{CROSS_LANE_RANGE_M, DirectedLane, RoadNetwork, TrafficSign, Vehicle};
use crate::error::CoreError;
use crate::road_layout::map_error;

const WARNING_SPEED: f64 = 8.0;
const WARNING_RANGE: f64 = 12.0;
const STOP_DWELL: f64 = 1.0;
const STOP_TOLERANCE: f64 = 0.6;
pub(super) const FRONT_CLEARANCE_M: f64 = 0.5;

#[derive(Debug, Clone, Copy)]
struct Marker {
    index: usize,
    station: f64,
    sign: TrafficSign,
    stop_edge: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct LaneSigns {
    markers: Vec<Marker>,
    lights: Vec<f64>,
    /// Station where the lane centerline enters the painted stop stripe.
    pub stop_edge: Option<f64>,
    stop_stencils: Vec<f64>,
    inherited_limit: Option<f64>,
    yield_on_entry: bool,
}

impl LaneSigns {
    pub fn build(net: &RoadNetwork) -> Result<Vec<Self>, CoreError> {
        let mut lanes = vec![Self::default(); net.driving_lanes.len()];
        for (index, signal) in net.view.signals.iter().enumerate() {
            let rule = signal.sign.or_else(|| signal.conditional.map(|c| c.sign));
            if rule.is_none() && signal.signal_group.is_none() {
                continue;
            }
            for (id, road_s) in signal.placements() {
                let lane = net.driving_lanes.get(id).ok_or_else(|| {
                    map_error(format!("signal {} references unknown lane {id}", signal.id))
                })?;
                let station = lane.lane_station(road_s)?;
                if let Some(sign) = rule {
                    lanes[id].markers.push(Marker {
                        index,
                        station,
                        sign,
                        stop_edge: None,
                    });
                } else {
                    lanes[id].lights.push(station);
                }
            }
        }
        for mark in &net.view.pavement_marks {
            if matches!(
                mark.kind,
                crate::road_layout::PavementKind::StopLine
                    | crate::road_layout::PavementKind::YieldLine
            ) {
                // One transverse stripe can span several lanes. Road station
                // alone cannot distinguish the opposite approach or a bridge.
                for lane in &net.driving_lanes {
                    let signs = &mut lanes[lane.index];
                    if lane.signal_group.is_none() && signs.markers.is_empty() {
                        continue;
                    }
                    let Ok(s) = lane.lane_station(mark.road_s) else {
                        continue;
                    };
                    let pose = net.sample_lane_pose(lane.index, s)?;
                    let (sin, cos) = mark.heading.sin_cos();
                    let dx = pose.position.x - mark.center.x;
                    let dy = pose.position.y - mark.center.y;
                    let normal = (pose.yaw - mark.heading).sin().abs();
                    if normal < 0.5
                        || (dx * cos + dy * sin).abs() > mark.length * 0.5
                        || (dy * cos - dx * sin).abs() > mark.width * 0.5
                        || (pose.position.z - mark.center.z).abs() > 1.0
                    {
                        continue;
                    }
                    let edge = s - mark.width * 0.5 / normal;
                    // After serving STOP the driver may still have to queue
                    // for a conflicting movement. Hold at the painted line
                    // instead of advancing into the pedestrian crossing.
                    if lane.signal_group.is_some()
                        || signs.markers.iter().any(|marker| {
                            matches!(marker.sign, TrafficSign::Yield | TrafficSign::Stop)
                                && (marker.station - s).abs() <= 1e-6
                                && lane.length - s <= CROSS_LANE_RANGE_M
                        })
                    {
                        signs.stop_edge = Some(signs.stop_edge.map_or(edge, |old| old.max(edge)));
                    }
                    for marker in &mut signs.markers {
                        if matches!(marker.sign, TrafficSign::Yield | TrafficSign::Stop)
                            && (marker.station - s).abs() <= 1e-6
                        {
                            marker.stop_edge = Some(edge);
                        }
                    }
                }
            }
            // CARLA exposes STOP road paint as a 206 speed landmark.
            if mark.kind == crate::road_layout::PavementKind::StopText
                && let Some(i) = mark.lane_index
            {
                let lane = net
                    .driving_lanes
                    .get(i)
                    .ok_or_else(|| map_error(format!("stencil {} outside network", mark.id)))?;
                lanes[i].stop_stencils.push(lane.lane_station(mark.road_s)?);
            }
        }
        for signs in &mut lanes {
            signs
                .markers
                .sort_by(|a, b| a.station.total_cmp(&b.station).then(a.index.cmp(&b.index)));
            signs.markers.dedup_by_key(|m| (m.index, m.station));
        }
        Self::select(net, &mut lanes, |_| true);
        Ok(lanes)
    }

    pub(super) fn select(net: &RoadNetwork, lanes: &mut [Self], enabled: impl Fn(usize) -> bool) {
        for lane in &mut *lanes {
            lane.markers.retain(|m| enabled(m.index));
            lane.inherited_limit = None;
            lane.yield_on_entry = false;
        }
        // A sign belongs to the incoming road. Conflicts inside an explicitly
        // connected junction belong to its connector, often well past the sign.
        // Inherit only priority, never the obligation to stop a second time.
        for lane in net.driving_lanes.iter().filter(|l| l.is_junction_lane) {
            let [from] = lane.predecessors.as_slice() else {
                continue;
            };
            let Some(approach) = net.driving_lanes.get(*from) else {
                continue;
            };
            if approach.is_junction_lane {
                continue;
            }
            lanes[lane.index].yield_on_entry = lanes[*from].markers.iter().any(|marker| {
                matches!(marker.sign, TrafficSign::Yield | TrafficSign::Stop)
                    && (approach.length - marker.station <= CROSS_LANE_RANGE_M
                        || marker.stop_edge.is_some())
            });
        }
        // Propagate in travel order. A merge or road boundary ends inheritance.
        let mut order: Vec<_> = net.driving_lanes.iter().collect();
        order.sort_by_key(|lane| {
            if lane.road_s_direction > 0.0 {
                lane.key.section_index
            } else {
                usize::MAX - lane.key.section_index
            }
        });
        for lane in order {
            let [prev] = lane.predecessors.as_slice() else {
                continue;
            };
            let Some(upstream) = net.driving_lanes.get(*prev) else {
                continue;
            };
            let end = upstream.road_at(upstream.length);
            if upstream.key.road_id == lane.key.road_id
                && upstream.road_s_direction == lane.road_s_direction
                && (end - lane.road_s_start).abs() <= 1e-6
            {
                lanes[lane.index].inherited_limit = lanes[*prev].posted_limit(upstream.length);
            }
        }
    }

    fn posted_limit(&self, s: f64) -> Option<f64> {
        self.markers
            .iter()
            .rev()
            .find_map(|marker| match marker.sign {
                TrafficSign::SpeedLimit { mps } if marker.station <= s => Some(Some(mps)),
                TrafficSign::EndSpeedLimit if marker.station <= s => Some(None),
                _ => None,
            })
            .unwrap_or(self.inherited_limit)
    }

    pub fn limit_at(&self, lane: &DirectedLane, s: f64) -> f64 {
        self.posted_limit(s)
            .unwrap_or_else(|| lane.speed_limit_at(s))
    }

    pub fn speed(&self, lane: &DirectedLane, s: f64, decel: f64) -> f64 {
        let mut limit = self
            .posted_limit(s.max(0.0))
            .or_else(|| (s < 0.).then_some(lane.speed_limit))
            .map_or(f64::INFINITY, |v| {
                (v * v + 2.0 * decel * (-s).max(0.0)).sqrt()
            });
        // Preview lower limits using the same braking envelope as signs.
        for &(at, target) in &lane.speed_changes {
            if at >= s && self.posted_limit(at).is_none() {
                limit = limit.min((target * target + 2. * decel * (at - s)).sqrt());
            }
        }
        for marker in &self.markers {
            let distance = marker.station - s;
            let (target, ahead) = match marker.sign {
                TrafficSign::SpeedLimit { mps } if distance > 0.0 => (mps, distance),
                TrafficSign::EndSpeedLimit if distance > 0. => {
                    (lane.speed_limit_at(marker.station), distance)
                }
                TrafficSign::FlashingYellow | TrafficSign::PedestrianCrossing
                    if distance >= -WARNING_RANGE =>
                {
                    (WARNING_SPEED, (distance - WARNING_RANGE).max(0.0))
                }
                _ => continue,
            };
            limit = limit.min((target * target + 2.0 * decel * ahead).sqrt());
        }
        limit
    }

    pub(super) fn keep_right(&self, station: f64) -> bool {
        self.markers.iter().any(|m| {
            m.sign == TrafficSign::KeepRight && (-12.0..=75.0).contains(&(m.station - station))
        })
    }

    pub(super) fn curb_sites(&self, length: f64) -> impl Iterator<Item = (f64, TrafficSign)> + '_ {
        self.markers.iter().filter_map(move |m| {
            let station = m.station + 5.;
            (station < length - 3.
                && matches!(
                    m.sign,
                    TrafficSign::Parking | TrafficSign::NoParking | TrafficSign::NoStopping
                )
                && self.curb_rule(station) == Some(m.sign))
            .then_some((station, m.sign))
        })
    }
    pub(super) fn curb_rule(&self, station: f64) -> Option<TrafficSign> {
        self.markers
            .iter()
            .rev()
            .find(|m| {
                m.station <= station
                    && matches!(
                        m.sign,
                        TrafficSign::Parking | TrafficSign::NoParking | TrafficSign::NoStopping
                    )
            })
            .map(|m| m.sign)
    }

    pub fn carla_tm_target(&self, car: &Vehicle, s: f64, target: f64, offset: f64) -> f64 {
        use crate::simulation::models::carla_tm::landmark_speed;
        let mut cap = target;
        for &station in &self.stop_stencils {
            cap = cap.min(landmark_speed(target, 10. / 3.6, station - s));
        }
        for &station in &self.lights {
            cap = cap.min(landmark_speed(target, 15. / 3.6, station - s));
        }
        for marker in &self.markers {
            let minimum = match marker.sign {
                TrafficSign::Stop | TrafficSign::Yield => 10. / 3.6,
                TrafficSign::SpeedLimit { mps } => car.carla_tm_cruise(mps, offset),
                TrafficSign::PedestrianCrossing => WARNING_SPEED,
                _ => continue,
            };
            cap = cap.min(landmark_speed(target, minimum, marker.station - s));
        }
        cap
    }

    pub fn must_yield(&self, enter: f64, exit: f64) -> bool {
        self.yield_on_entry
            || self.markers.iter().any(|marker| {
                matches!(marker.sign, TrafficSign::Yield | TrafficSign::Stop)
                    && marker.station >= enter - CROSS_LANE_RANGE_M
                    && marker.station <= exit
            })
    }

    // Negative stations represent an approach from the preceding lane.
    pub fn stop(&self, s: f64, half_length: f64, served: Option<usize>) -> Option<(usize, f64)> {
        self.markers.iter().find_map(|marker| {
            let target = marker
                .stop_edge
                .map_or(marker.station, |edge| edge - FRONT_CLEARANCE_M);
            (marker.sign == TrafficSign::Stop
                && Some(marker.index) != served
                && marker.station >= s)
                .then_some((marker.index, (target - s - half_length).max(0.0)))
        })
    }
}

impl Vehicle {
    pub(super) fn served_stop(&self) -> Option<usize> {
        self.stop_hold
            .filter(|(_, wait)| *wait >= STOP_DWELL)
            .map(|(id, _)| id)
    }

    pub(super) fn stop_distance(&mut self, stop: Option<(usize, f64)>, dt: f64) -> f64 {
        let Some((index, distance)) = stop else {
            self.stop_hold = None;
            return f64::INFINITY;
        };
        if self.served_stop() == Some(index) {
            return f64::INFINITY;
        }
        if distance > STOP_TOLERANCE || self.speed >= 0.15 {
            self.stop_hold = None;
            return distance;
        }
        // Count only complete stationary ticks at this marker, never time in an upstream queue.
        let elapsed = self
            .stop_hold
            .filter(|(id, _)| *id == index)
            .map_or(0.0, |(_, t)| t);
        self.stop_hold = Some((index, if self.speed == 0.0 { elapsed + dt } else { 0.0 }));
        0.0
    }
}
