use super::*;
use crate::network::lane_permissions::MERGE_BUFFER_M;
use crate::simulation::LaneChange;
use crate::simulation::lane_change::shared_spacing;

struct Obstruction {
    id: u64,
    lane: usize,
    station: f64,
    half_length: f64,
}

impl World {
    // A late second merge may no longer have room to stagger the two
    // queues. Give the crossing stream its gap before entering the middle
    // lane. Keep the bus's full sweep so its front stays clear of the
    // lane beyond. Include other drivers already taking the same space.
    fn blocks_next_queue(
        &self,
        car: &Vehicle,
        change: LaneChange,
        occupants: &LaneOccupants,
    ) -> bool {
        let length = car.dimensions(self.config).0;
        if length <= 6. {
            return false;
        }
        let Some(next) = self.next_merge(car, change.target_lane) else {
            return false;
        };
        let run = change.sweep() + car.speed * change.signal_lead_s + MERGE_BUFFER_M;
        if car.s_along_lane + run <= next.wait {
            return false;
        }
        let source = &self.network().driving_lanes[car.lane_index];
        let other = &self.network().driving_lanes[next.target];
        let at = source.parallel_station(other, car.s_along_lane);
        let end = source.parallel_station(other, car.s_along_lane + run);
        let horizon = change.signal_lead_s + change.duration_s;
        let params = self.traffic_model_params();
        let crossing = &occupants[next.target];
        // A stationary queue on the far side may itself be waiting to
        // merge into this middle lane. Until its leader commits, even a
        // full throttle launch cannot carry that queue past its last
        // legal start. Projecting through the line can lock three queues
        // together. Once committed it also occupies the middle lane,
        // where the live gap reservation takes precedence.
        let waiting_at = if car.stopped_s >= 1. {
            crossing
                .iter()
                .filter_map(|&(id, s, speed)| {
                    if speed >= 0.01 || s >= at {
                        return None;
                    }
                    let other = self.vehicle_by_id(id)?;
                    if other.stopped_s < 1.
                        || other.lane_index != next.target
                        || other.lane_change.is_some()
                        || other.planned_change(self.network()) != Some(change.target_lane)
                    {
                        return None;
                    }
                    let window = self.map.lane_permissions.deadline(
                        self.network(),
                        other.motor_trip()?.remaining(),
                        other.merge_target(),
                    )?;
                    Some((s, s.max(window.last_start)))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
        } else {
            None
        };
        crossing.iter().any(|&(id, s, speed)| {
            let gap = self.center_clearance(length, id) + params.min_gap_m;
            let mut reach = s + speed * horizon + 0.5 * params.max_accel * horizon * horizon;
            if let Some((head, limit)) = waiting_at
                && s <= head
                && speed < 0.01
            {
                reach = reach.min(limit);
            }
            s - end < gap && reach - at > -gap
        })
    }

    // A skewed wreck can obstruct both lanes, including an externally
    // controlled vehicle whose last assigned lane no longer matches its pose.
    fn obstructions(&self) -> Result<Vec<Obstruction>, CoreError> {
        let mut result = vec![];
        let mut add = |id, pose: Pose3, length: f64, width: f64| -> Result<(), CoreError> {
            for p in self.map.nearby_lanes(pose.position) {
                let road = self.network().sample_lane_pose(p.lane, p.station)?;
                let (sin, cos) = (pose.yaw - road.yaw).sin_cos();
                let reach =
                    0.5 * (self.config.vehicle_width + length * sin.abs() + width * cos.abs());
                if p.distance_squared <= reach * reach {
                    result.push(Obstruction {
                        id,
                        lane: p.lane,
                        station: p.station,
                        half_length: 0.5 * (length * cos.abs() + width * sin.abs()),
                    });
                }
            }
            Ok(())
        };
        for v in self.vehicles().iter().filter(|v| v.accident.is_some()) {
            let (l, w, _) = v.dimensions(self.config);
            add(v.id, v.pose, l, w)?;
        }
        for h in self
            .environment
            .hazards
            .iter()
            .filter(|h| h.kind.is_blocking())
        {
            add(h.id, h.pose, h.length, h.width)?;
        }
        Ok(result)
    }

    pub(super) fn plan_lane_changes(
        &self,
        dt: f64,
        signals: &JunctionSignalController,
        proposals: &BTreeMap<u64, crate::simulation::AgentAction>,
        near: &crate::simulation::spatial::Neighborhood,
    ) -> Result<LanePlan, CoreError> {
        let blocks = self.obstructions()?;
        let motor_model = self.traffic_model();
        let mut occupants = vec![Vec::new(); self.map.network.driving_lanes.len()];
        // An externally controlled pose has no current lane station.
        let mut by_lane: Vec<_> = self
            .road_users()
            .filter(|v| !self.ego.drives(v.id))
            .collect();
        by_lane.sort_by(|a, b| {
            a.lane_index
                .cmp(&b.lane_index)
                .then_with(|| b.s_along_lane.total_cmp(&a.s_along_lane))
                .then(a.id.cmp(&b.id))
        });
        for vehicle in &by_lane {
            occupy(&self.map.network, &mut occupants, vehicle);
        }
        if let Some(car) = self.external_ego().filter(|v| v.accident.is_some()) {
            occupy(self.network(), &mut occupants, car);
        }
        let pairs = self.riding_pairs(&occupants);
        let native = motor_model == TrafficModelPreset::MovaraNative;
        // Job slots follow the fixed lane order throughout perception and planning.
        let mut jobs = Vec::new();
        if native {
            jobs.reserve(by_lane.len());
            for (index, v) in by_lane.iter().enumerate() {
                if !v.is_cyclist() && v.accident.is_none() && v.curb_remaining <= 0. {
                    jobs.push(DriverJob {
                        index,
                        driver: self
                            .traffic
                            .native_drivers
                            .get(&v.id)
                            .cloned()
                            .unwrap_or_default(),
                        decision: None,
                    });
                }
            }
            update_independently(&mut jobs, |_: &mut (), job| {
                job.driver.observe_near(self, by_lane[job.index], near)
            })?;
        }
        let mut samples = jobs.iter();
        let mut scratch = LaneScratch::default();
        let mut planned = Vec::with_capacity(by_lane.len());
        let delays = by_lane
            .iter()
            .any(|v| v.review_due(self.scenario.event_time))
            .then(|| crate::simulation::routing::Delays::observe(&self.traffic.vehicles));
        for original in by_lane {
            let mut vehicle = original.clone();
            vehicle.lane_change_cooldown_s = (vehicle.lane_change_cooldown_s - dt).max(0.0);
            if let Some(next) = proposals.get(&vehicle.id).and_then(|a| a.next_lane_index) {
                vehicle.planned_successor = Some(next);
            }
            let alternative = delays
                .as_ref()
                .and_then(|d| self.review_trip(&mut vehicle, d));
            let route_selected = native
                && vehicle.planned_successor.is_some_and(|i| {
                    self.map.network.driving_lanes[vehicle.lane_index]
                        .successors
                        .contains(&i)
                });
            if vehicle.accident.is_some() || vehicle.curb_remaining > 0. {
                planned.push(vehicle);
                continue;
            }
            if vehicle.is_cyclist() {
                self.plan_rider(&mut vehicle, &occupants, pairs.get(&original.id).copied())?;
                planned.push(vehicle);
                continue;
            }
            let driver = if native {
                samples.next().map(|j| &j.driver)
            } else {
                None
            };
            let lane = &self.map.network.driving_lanes[vehicle.lane_index];
            let can_change = driver.is_none()
                || (vehicle.lane_change.is_none()
                    && (lane.left_adjacent_lane.is_some() || lane.right_adjacent_lane.is_some()));
            let required = vehicle.planned_change(&self.map.network);
            let view = driver.map(|d| d.frame.as_ref());
            let range = (vehicle.speed * 5.)
                .clamp(30., 90.)
                .min(self.environment.state.fog_visibility_m);
            let station = vehicle.s_along_lane;
            let blockage = blocks
                .iter()
                .filter(|b| {
                    b.lane == lane.index
                        && b.station >= station
                        && b.station - station <= range
                        && view.is_none_or(|f| {
                            f.crashes.contains(&b.id) || f.hazards.iter().any(|h| h.id == b.id)
                        })
                })
                .min_by(|a, b| a.station.total_cmp(&b.station));
            let bypass =
                vehicle.lane_change.is_none() && blockage.is_some() && !lane.is_junction_lane;
            let consider_change = bypass
                || (vehicle.trip.is_none()
                    && self.signals.lane_signs[lane.index].keep_right(station))
                || if vehicle.trip.is_some() {
                    required.is_some() || alternative.is_some()
                } else {
                    vehicle.carla_tm_lane_changes() && !route_selected
                };
            if consider_change && can_change {
                let perceived = view.map(|f| scratch.project(f, self));
                let observed = perceived.unwrap_or(&occupants);
                let mut proposal = alternative;
                let mut yielding = None;
                let requested = required.or_else(|| proposal.as_ref().map(|(r, _)| r.lanes[0]));
                if let Some(block) = blockage.filter(|_| bypass) {
                    for index in [lane.left_adjacent_lane, lane.right_adjacent_lane]
                        .into_iter()
                        .flatten()
                    {
                        let target = &self.network().driving_lanes[index];
                        let end = lane.parallel_station(target, block.station)
                            + block.half_length
                            + vehicle.dimensions(self.config).0;
                        if target.bicycle_only
                            || target.is_junction_lane
                            || end >= target.length
                            || blocks.iter().any(|other| {
                                other.lane == index
                                    && other.station + other.half_length
                                        >= lane.parallel_station(target, station)
                                    && other.station - other.half_length <= end
                            })
                        {
                            continue;
                        }
                        yielding = self.plan_lane_change(
                            &mut vehicle,
                            observed,
                            signals,
                            view,
                            dt,
                            Some(index),
                        )?;
                        if vehicle.lane_change.is_none() {
                            continue;
                        }
                        proposal = None;
                        if vehicle.trip.is_some() && required != Some(index) {
                            let Some(route) = self.bypass_route(&vehicle, index, end) else {
                                vehicle.lane_change = None;
                                continue;
                            };
                            proposal = Some((route, 0.));
                        }
                        break;
                    }
                } else {
                    yielding = self.plan_lane_change(
                        &mut vehicle,
                        observed,
                        signals,
                        view,
                        dt,
                        requested,
                    )?;
                }
                // Drivers decide from delayed observations. Commit against
                // the live target lane in stable order so concurrent proposals
                // from opposite sides cannot claim the same gap.
                if (native || bypass || !blocks.is_empty())
                    && original.lane_change.is_none()
                    && let Some(change) = vehicle.lane_change
                {
                    let station = change.target_station(&self.map.network, vehicle.s_along_lane);
                    let horizon = change.signal_lead_s + change.duration_s;
                    let length = vehicle.dimensions(self.config).0;
                    let min_gap =
                        driver_parameters(self.traffic_model_params(), vehicle.driver_profile)
                            .min_gap_m;
                    let margin = length + min_gap;
                    let unsafe_gap = |id: u64, s: f64, v: f64| {
                        let gap = s - station;
                        // Only the stopped neighbour explicitly checked
                        // against the turning body may remain alongside at
                        // launch. Reject a stale request or a new reservation.
                        if gap < 0.
                            && v < 0.01
                            && let Some(seen) = yielding.filter(|body| body.id == id)
                            && let Some(other) = self.vehicle_by_id(id)
                            && other.lane_index == change.target_lane
                            && (other.left_blinker || other.right_blinker)
                            && self.merge_request(other, lane.index).is_some()
                            && (other.pose.position.x - seen.pose.position.x)
                                .hypot(other.pose.position.y - seen.pose.position.y)
                                < 0.01
                            && (other.pose.yaw - seen.pose.yaw).abs() < 0.001
                        {
                            return false;
                        }
                        let projected = gap + (v - vehicle.speed) * horizon;
                        let body = self.center_clearance(length, id);
                        let required = if gap < 0.
                            && v < 0.01
                            && vehicle.speed < 0.01
                            && occupants[lane.index].iter().any(|&(i, at, _)| {
                                i == id && vehicle.s_along_lane - at >= body + min_gap - 0.01
                            }) {
                            shared_spacing(
                                lane,
                                &self.map.network.driving_lanes[change.target_lane],
                                vehicle.s_along_lane,
                                body,
                                min_gap,
                            )
                        } else {
                            body + min_gap
                        };
                        gap.abs().min(projected * gap.signum()) < required
                    };
                    if occupants[change.target_lane]
                        .iter()
                        .any(|&(id, s, v)| unsafe_gap(id, s, v))
                        || (native && self.blocks_next_queue(&vehicle, change, &occupants))
                        || self.external_ego().is_some_and(|ego| {
                            self.map
                                .surface_near(ego.pose.position)
                                .is_some_and(|(lane, s)| {
                                    lane == change.target_lane && unsafe_gap(ego.id, s, ego.speed)
                                })
                        })
                        || blocks.iter().any(|b| {
                            b.lane == change.target_lane
                                && b.station + b.half_length >= station - margin
                                && b.station - b.half_length <= station + range
                        })
                    {
                        vehicle.lane_change = None;
                    } else if bypass && vehicle.trip.is_none() {
                        vehicle.planned_successor = None;
                    }
                }
                if vehicle.lane_change.is_some()
                    && let Some((route, gain)) = proposal
                {
                    vehicle.motor_trip_mut().unwrap().propose_change(
                        route,
                        gain,
                        self.scenario.event_time,
                    );
                }
            } else {
                vehicle.lc2013 = Default::default();
            }
            if original.lane_change.is_none()
                && let Some(change) = vehicle.lane_change
            {
                occupants[change.target_lane].push((
                    vehicle.id,
                    change.target_station(&self.map.network, vehicle.s_along_lane),
                    vehicle.speed,
                ));
            }
            planned.push(vehicle);
        }
        if motor_model == TrafficModelPreset::CarlaTm {
            crate::simulation::carla_driver::plan(
                &self.map.network,
                &self.map.carla_tm_crossings,
                &mut planned,
                self.scenario.event_time,
                self.traffic.dawdle_seed,
            );
        }
        Ok(LanePlan {
            planned,
            occupants,
            jobs,
        })
    }
}
