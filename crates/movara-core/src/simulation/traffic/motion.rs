use super::*;
impl World {
    pub(super) fn center_clearance(&self, length: f64, id: u64) -> f64 {
        self.vehicle_by_id(id).map_or(length, |leader| {
            (length + leader.dimensions(self.config).0) / 2.0
        })
    }

    pub(super) fn propose_road_motion(
        &self,
        dt: f64,
        plan: LanePlan,
        signals: &JunctionSignalController,
        pedestrians: &[Pedestrian],
        intents: &BTreeMap<EntityId, crate::events::VehicleIntent>,
        proposals: &BTreeMap<u64, crate::simulation::AgentAction>,
    ) -> Result<ProposedMotion, CoreError> {
        let LanePlan {
            mut planned,
            mut occupants,
            mut jobs,
        } = plan;
        let mut rng = self.traffic.rng;
        let mut cyclist_rng = self.traffic.cyclist_rng;
        let motor_model = self.traffic_model();
        let need_live_poses =
            motor_model != TrafficModelPreset::MovaraNative || !self.traffic.cyclists.is_empty();
        let mut occupied_poses: BTreeMap<_, _> = if need_live_poses {
            self.road_users()
                .map(|v| (v.id, body(v, self.config)))
                .collect()
        } else {
            BTreeMap::new()
        };
        let external_ego = self.ego.external_id();
        let native = motor_model == TrafficModelPreset::MovaraNative;
        let mut paths = BTreeMap::new();
        let mut leaving = HashSet::new();
        let mut trip_events = Vec::new();
        let mut vehicles = Vec::with_capacity(self.traffic.vehicles.len());
        let mut cyclists = Vec::with_capacity(self.traffic.cyclists.len());
        if let Some(actor) = self.external_ego() {
            if actor.is_cyclist() {
                cyclists.push(actor.clone());
            } else {
                vehicles.push(actor.clone());
            }
        }
        let mut despawned_count = 0;
        // Following uses the same time slice for every driver, including new lane
        // reservations. Keep live occupancy for conflict and collision resolution.
        let mut admission = if motor_model != TrafficModelPreset::CarlaTm {
            self.junction_admission(&mut planned, &occupants, signals, dt)
        } else {
            BTreeMap::new()
        };
        self.resolve_standoffs(&mut planned, signals, &mut admission)?;
        let shared_stops = self.shared_stops(&planned, &occupants, signals);
        let leaders_at_start = occupants.clone();
        let inputs = DecisionInputs {
            dt,
            leaders_at_start: &leaders_at_start,
            signals,
            pedestrians,
            intents,
            proposals,
            admission: &admission,
            shared_stops: &shared_stops,
        };
        update_independently(&mut jobs, |scratch: &mut LaneScratch, job| {
            job.decision = Some(self.decide_motion(
                &planned[job.index],
                Some((&mut job.driver, scratch)),
                &occupants,
                inputs,
            )?);
            Ok(())
        })?;
        // Keep inactive driver state for a control handoff or an accident.
        let mut drivers = if native {
            self.traffic
                .vehicles
                .iter()
                .filter(|v| {
                    v.accident.is_some() || v.curb_remaining > 0. || Some(v.id) == external_ego
                })
                .filter_map(|v| Some((v.id, self.traffic.native_drivers.get(&v.id)?.clone())))
                .collect()
        } else {
            self.traffic.native_drivers.clone()
        };
        let mut ready = jobs.into_iter();
        let mut transitions = LaneScratch::default();
        // Integrate in lane order. Non-native controllers still read the live
        // reservations left by the preceding vehicles.
        for original in &planned {
            let lane = &self.map.network.driving_lanes[original.lane_index];
            let is_cyclist = original.is_cyclist();
            let lane_signs = self.rules_for(is_cyclist);
            if original.accident.is_some() || original.curb_remaining > 0. {
                let mut vehicle = original.clone();
                if original.curb_remaining > 0. {
                    vehicle.drive_doors(dt, original.curb_remaining);
                }
                vehicle.curb_remaining = (vehicle.curb_remaining - dt).max(0.);
                vehicle.longitudinal_step = None;
                vehicle.realized_acceleration = Vec3::ZERO;
                if is_cyclist {
                    cyclists.push(vehicle);
                } else {
                    vehicles.push(vehicle);
                }
                continue;
            }
            vacate(&mut occupants, original);
            let mut perceived = None;
            let Decision {
                mut vehicle,
                travel,
                motion,
                mut limited_by_traffic,
                braking,
                pass_signal,
                keep_clear,
                recovering,
                can_recover,
            } = if native && !is_cyclist {
                let job = ready.next().expect("native driver has a decision");
                debug_assert_eq!(planned[job.index].id, original.id);
                let decision = job.decision.expect("native decision");
                // Re-project the same sample for a lane transition. This lets
                // workers retain their lane buffers instead of handing a full
                // network-sized table to each driver reaching a lane end.
                if decision.vehicle.s_along_lane + decision.travel >= lane.length {
                    perceived = Some(transitions.project(&job.driver.frame, self));
                }
                drivers.insert(original.id, job.driver);
                decision
            } else {
                self.decide_motion(original, None, &occupants, inputs)?
            };
            let observed = perceived.unwrap_or(&occupants);
            let mut s = vehicle.s_along_lane + travel;
            let intent = intents.get(&EntityId(vehicle.id));
            let (length, width, height) = vehicle.dimensions(self.config);
            let rect = Footprint::Rectangle { length, width };
            let safety_clearance = Footprint::Rectangle {
                length: length + 2. * SAFETY_MARGIN_M,
                width: width + 2. * SAFETY_MARGIN_M,
            };
            let model = if is_cyclist {
                TrafficModelPreset::IdmStandard
            } else {
                motor_model
            };
            let enforce_limit_at_transition = matches!(
                model,
                TrafficModelPreset::Krauss | TrafficModelPreset::Gipps
            );
            let route_rng = if is_cyclist {
                &mut cyclist_rng
            } else {
                &mut rng
            };
            let safety = SweptObbSafetyFilter {
                scenery: Some(&self.map.scenery),
                footprint: rect,
                clearance: safety_clearance,
                height,
                vehicles: &occupied_poses,
                external_ego,
                pedestrians,
                hazards: &self.environment.hazards,
            };
            if let Some(mut change) = vehicle.lane_change {
                let (fraction, pose) = if let Some(motion) = motion {
                    paths.insert(
                        vehicle.id,
                        DrivenPath {
                            motion,
                            segments: Vec::new(),
                            lateral: None,
                            change: original.lane_change,
                        },
                    );
                    change = change.at(motion, dt, travel);
                    (1.0, change.pose(&self.map.network, s, vehicle.speed, true)?)
                } else {
                    let lead = change.signal_lead_s;
                    let progress =
                        ((dt - lead).max(0.0) / change.duration_s).min(1.0 - change.progress);
                    let pose_at = |fraction: f64| {
                        let lateral =
                            ((dt * fraction - lead).max(0.0) / change.duration_s).min(progress);
                        let partial = crate::simulation::LaneChange {
                            progress: change.progress + lateral,
                            ..change
                        };
                        partial.pose(
                            &self.map.network,
                            original.s_along_lane + travel * fraction,
                            original.speed + (vehicle.speed - original.speed) * fraction,
                            false,
                        )
                    };
                    let (fraction, pose) =
                        safety.clip_lane_change(original, travel, progress, pose_at)?;
                    let effective_dt = dt * fraction;
                    change.signal_lead_s = (lead - effective_dt).max(0.0);
                    change.progress = (change.progress
                        + ((effective_dt - lead).max(0.0) / change.duration_s).min(progress))
                    .min(1.0);
                    (fraction, pose)
                };
                if let Some(step) = &mut vehicle.longitudinal_step {
                    step.swept_clipped_m = travel * (1.0 - fraction);
                }
                vehicle.s_along_lane = original.s_along_lane + travel * fraction;
                vehicle.pose = pose;
                if motion.is_none() {
                    vehicle.speed = vehicle
                        .speed
                        .min((2.0 * travel * fraction / dt - original.speed).max(0.0));
                }
                let left = lane.left_adjacent_lane == Some(change.target_lane);
                vehicle.left_blinker = left;
                vehicle.right_blinker = !left;
                vehicle.lane_change = Some(change);
                if change.progress >= 1.0 - 1e-9 {
                    vehicle.lane_index = change.target_lane;
                    vehicle.carla_tm_advance_route(change.target_lane);
                    vehicle.s_along_lane =
                        change.target_station(&self.map.network, vehicle.s_along_lane);
                    vehicle.lane_change = None;
                    vehicle.lane_change_cooldown_s = COOLDOWN_S;
                    vehicle.departure_delay_s = None;
                }
                update_vehicle_motion(
                    &mut vehicle,
                    original,
                    paths.get(&original.id),
                    self,
                    dt,
                    fraction < 1.0,
                    limited_by_traffic,
                )?;
                vehicle.brake_light |= vehicle.carla_tm_control().is_some_and(|c| c.brake > 0.0)
                    || intent.is_some_and(|intent| intent.decel.is_some());
                occupy(&self.map.network, &mut occupants, &vehicle);
                if need_live_poses {
                    occupied_poses.insert(vehicle.id, body(&vehicle, self.config));
                }
                vehicles.push(vehicle);
                continue;
            }
            let mut exited = false;
            let mut lane_start_s = vehicle.s_along_lane;
            let mut path = Vec::new();
            loop {
                let lane = &self.map.network.driving_lanes[vehicle.lane_index];
                let rules = &lane_signs[lane.index];
                if motion.is_none()
                    && !path.is_empty()
                    && let Some((_, distance)) =
                        rules.stop(0.0, length * 0.5, vehicle.served_stop())
                    && s >= distance
                {
                    s = distance;
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                }
                if motion.is_none() {
                    let end = s.min(lane.length);
                    vehicle.speed = vehicle.speed.min(rules.speed(lane, end, braking));
                    // A single integration step may cross the speed boundary.
                    if lane.speed_limit_at(end) < lane.speed_limit_at(lane_start_s) {
                        vehicle.speed = vehicle.speed.min(rules.limit_at(lane, end));
                    }
                }
                // Reference models impose a discrete stop. For the native
                // model the same integrated motion must drive position, speed,
                // conflict occupancy and the swept impact test. A painted
                // line cannot absorb kinetic energy. Record actual crossings
                // after contact resolution in settle_motion.
                if motion.is_none()
                    && !(path.is_empty() && pass_signal)
                    && red_or_yellow(lane, signals)
                {
                    let stop = self.signal_stop(lane, length);
                    limited_by_traffic |= s > stop.max(lane_start_s);
                    s = s.min(stop.max(lane_start_s));
                    if s >= stop {
                        limited_by_traffic = true;
                        vehicle.speed = 0.0;
                    }
                    break;
                }
                if s < lane.length {
                    break;
                }
                let successors =
                    self.map
                        .network
                        .usable_successors(lane, is_cyclist, vehicle.approach);
                let total_count = successors.clone().count();
                if total_count == 0 {
                    if lane.merge_into.is_some() {
                        s = self.signal_stop(lane, length).max(lane_start_s);
                        vehicle.speed = 0.;
                        limited_by_traffic = true;
                        break;
                    }
                    exited = true;
                    s = lane.length;
                    break;
                }
                let mut available = successors.clone().filter(|&next| {
                    !keep_clear || self.junction_exit(&vehicle, next, observed) == Exit::Clear
                });
                let open_count = available.clone().count();
                if motion.is_none() && open_count == 0 && !lane.is_junction_lane {
                    s = self.signal_stop(lane, length).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let planned = vehicle
                    .planned_successor
                    .filter(|next| successors.clone().any(|candidate| candidate == *next));
                if motion.is_none()
                    && let Some(next) = planned
                    && open_count > 0
                    && !available.clone().any(|open| open == next)
                {
                    s = self.signal_stop(lane, length).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let next = if let Some(next) = planned {
                    next
                } else if open_count == 0 {
                    successors
                        .clone()
                        .nth((route_rng.next_u64() % total_count as u64) as usize)
                        .expect("usable successor")
                } else {
                    available
                        .nth((route_rng.next_u64() % open_count as u64) as usize)
                        .expect("available successor")
                };
                // A large tick can cross another lane, and uncommitted forks
                // can choose a shared exit only at the boundary. Recheck live
                // occupancy there. Native drivers retain their physical motion.
                if motion.is_none()
                    && lane.opposing_lane.is_none()
                    && self
                        .map
                        .network
                        .has_oncoming_traffic(next, |other| !occupants[other].is_empty())
                {
                    s = (lane.length - 0.5 * length - SIGNAL_STOP_MARGIN).max(lane_start_s);
                    vehicle.speed = 0.;
                    limited_by_traffic = true;
                    break;
                }
                if motion.is_none()
                    && self
                        .lane_conflict_distance(original, next, 0.0, &occupants, recovering)
                        .0
                        <= 0.0
                {
                    s = (lane.length - CONFLICT_STOP_MARGIN).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let first = observed[next]
                    .iter()
                    .filter(|other| !self.separate_strips(&vehicle, next, other.0))
                    .map(|&(id, s, _)| s - self.center_clearance(length, id) - FOLLOW_CLEARANCE_M)
                    .min_by(f64::total_cmp)
                    .filter(|_| motion.is_none());
                if let Some(first) = first
                    && first < 0.0
                {
                    s = (lane.length + first).max(lane_start_s);
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                    break;
                }
                let remaining = s - lane.length;
                if remaining == s {
                    return Err(parameter_error(
                        "dt",
                        "traffic movement exceeds lane station precision",
                    ));
                }
                path.push((vehicle.lane_index, lane_start_s, lane.length));
                vehicle.approach =
                    self.map
                        .network
                        .junction_entry(vehicle.approach, vehicle.lane_index, next);
                vehicle.lane_index = next;
                vehicle.planned_successor = vehicle
                    .trip
                    .as_ref()
                    .and_then(|t| t.remaining().get(path.len() + 1).copied());
                vehicle.carla_tm_advance_route(next);
                vehicle.departure_delay_s = None;
                lane_start_s = 0.0;
                let next_limit =
                    lane_signs[next].limit_at(&self.map.network.driving_lanes[next], remaining);
                if motion.is_none() && (enforce_limit_at_transition || next_limit == 0.0) {
                    vehicle.speed = vehicle.speed.min(next_limit);
                }
                s = if motion.is_none() && vehicle.speed == 0.0 {
                    0.0
                } else {
                    remaining
                };
                if let Some(first) = first
                    && s > first
                {
                    s = first;
                    vehicle.speed = 0.0;
                    limited_by_traffic = true;
                }
            }
            path.push((vehicle.lane_index, lane_start_s, s));
            let clipped = if motion.is_some() {
                None
            } else {
                safety.clip(&self.map.network, original, &path)?
            };
            if let Some(step) = &mut vehicle.longitudinal_step {
                let path_length = path
                    .iter()
                    .map(|(_, start, end)| (end - start).max(0.0))
                    .sum::<f64>();
                let reduction = travel - path_length;
                if reduction > 1e-9 {
                    step.path_limited_m = reduction;
                }
                if let Some((_, _, safe_distance)) = clipped {
                    step.swept_clipped_m = (path_length - safe_distance).max(0.0);
                }
            }
            if let Some((lane, station, distance)) = clipped {
                exited = false;
                if lane != vehicle.lane_index && model == TrafficModelPreset::CarlaTm {
                    // Commit only the transitions before the swept contact.
                    vehicle.carla_tm_restore_route(original, &path, lane);
                }
                vehicle.lane_index = lane;
                s = station;
                vehicle.speed = vehicle
                    .speed
                    .min((2.0 * distance / dt - original.speed).max(0.0));
            }
            if let Some(r) = vehicle.rider {
                let distance = clipped.map_or_else(
                    || path.iter().map(|(_, a, b)| (b - a).max(0.)).sum::<f64>(),
                    |(_, _, d)| d,
                );
                let lane = &self.network().driving_lanes[vehicle.lane_index];
                let mut rider = r.advance(distance, lane, s);
                let shift = rider.push_aside(dt, lane, s);
                if distance < 1e-7
                    && original.stopped_s > 0.5
                    && clipped.is_some()
                    && shift.abs() <= 1e-7
                {
                    let base = self.network().sample_lane_pose(vehicle.lane_index, s)?;
                    // Rear wheel first. If that pivot would sweep into
                    // another rider, try centring or planting the front
                    // wheel. Test each whole arc against the same bodies.
                    let mut best = 0.;
                    let mut adjusted = rider;
                    for pivot in [1., 0., -1.] {
                        if rider.straighten(dt, lane, s, pivot) == rider {
                            break;
                        }
                        let (safe, _) = safety.clip_lane_change(original, 0., dt * 0.3, |f| {
                            let mut pose = base;
                            rider.straighten(dt * f, lane, s, pivot).apply(&mut pose);
                            Ok(pose)
                        })?;
                        if safe > best {
                            adjusted = rider.straighten(dt * safe, lane, s, pivot);
                            best = safe;
                            if safe >= 1. {
                                break;
                            }
                        }
                    }
                    rider = adjusted;
                } else if distance < 1e-7 && original.stopped_s > 0.5 && shift.abs() > 1e-7 {
                    let base = self.network().sample_lane_pose(vehicle.lane_index, s)?;
                    let (safe, _) =
                        safety.clip_lane_change(original, 0., shift.abs() / 3., |f| {
                            let mut trial = rider;
                            trial.snapshot.offset_m += shift * f;
                            let mut pose = base;
                            trial.apply(&mut pose);
                            Ok(pose)
                        })?;
                    rider.snapshot.offset_m += shift * safe;
                    rider.update_overlap(lane, s);
                }
                vehicle.rider = Some(rider);
            }
            if let Some(motion) = motion {
                paths.insert(
                    vehicle.id,
                    DrivenPath {
                        motion,
                        segments: path,
                        lateral: vehicle.lateral,
                        change: None,
                    },
                );
                if exited {
                    leaving.insert(vehicle.id);
                    exited = false;
                }
            }
            if exited {
                self.record_exit(&vehicle, dt, &mut trip_events)?;
                occupied_poses.remove(&vehicle.id);
                despawned_count += usize::from(!is_cyclist);
            } else {
                vehicle.s_along_lane = s;
                vehicle.pose = vehicle.lane_pose(&self.map.network, vehicle.lane_index, s)?;
                if let Some(path) = vehicle.lateral {
                    if path.active(vehicle.lane_index, s) {
                        path.apply(&mut vehicle.pose, s);
                    } else {
                        vehicle.lateral = None;
                    }
                }
                update_vehicle_motion(
                    &mut vehicle,
                    original,
                    paths.get(&original.id),
                    self,
                    dt,
                    clipped.is_some(),
                    limited_by_traffic,
                )?;
                vehicle.serve_curb();
                vehicle.brake_light |= vehicle.carla_tm_control().is_some_and(|c| c.brake > 0.0)
                    || intent.is_some_and(|intent| intent.decel.is_some());
                vehicle.yielding_time = if can_recover && (recovering || vehicle.speed < 0.15) {
                    (original.yielding_time + dt).min(YIELD_RECOVERY_DELAY)
                } else {
                    0.0
                };
                if native
                    && let Some(target) = vehicle.planned_change(&self.map.network)
                    && self.merge_request(&vehicle, target).is_some()
                {
                    let lane = &self.map.network.driving_lanes[vehicle.lane_index];
                    vehicle.left_blinker = lane.left_adjacent_lane == Some(target);
                    vehicle.right_blinker = lane.right_adjacent_lane == Some(target);
                } else {
                    let turn = lookahead_turn(&self.map.network, &vehicle)?;
                    vehicle.left_blinker = turn > TURN_SIGNAL_ANGLE;
                    vehicle.right_blinker = turn < -TURN_SIGNAL_ANGLE;
                }
                occupy(&self.map.network, &mut occupants, &vehicle);
                if need_live_poses {
                    occupied_poses.insert(vehicle.id, body(&vehicle, self.config));
                }
                if is_cyclist {
                    cyclists.push(vehicle);
                } else {
                    vehicles.push(vehicle);
                }
            }
        }
        vehicles.sort_unstable_by_key(|vehicle| vehicle.id);
        cyclists.sort_unstable_by_key(|vehicle| vehicle.id);
        Ok(ProposedMotion {
            vehicles,
            cyclists,
            occupants,
            drivers,
            paths,
            leaving,
            trip_events,
            signal_passages: Vec::new(),
            despawned_count,
            rng,
            cyclist_rng,
        })
    }
}
