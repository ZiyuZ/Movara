//! Longitudinal and lateral decisions. Native drivers read only their own
//! sensor frame and the junction assignments fixed before this phase.
use super::*;
use crate::network::lane_permissions::MERGE_BUFFER_M;
use crate::simulation::{braking::Motion, native::Driver};

/// Estimate progress at normal launch power. Include a margin for reading the
/// countdown and for queues that move off more slowly than a single car.
pub(super) fn stopping_for_countdown(
    left: f64,
    distance: f64,
    speed: f64,
    cruise: f64,
    acceleration: f64,
    braking: f64,
    dt: f64,
) -> bool {
    if distance <= 0. {
        return false;
    }
    let t = (left - 0.8).max(0.);
    let accel = 0.65 * acceleration;
    let launch = t.min((cruise - speed).max(0.) / accel.max(1e-6));
    let reach = speed * t + accel * launch * (t - 0.5 * launch);
    if distance <= reach {
        return false;
    }
    // Avoid reacting to the margin itself by emergency braking at the
    // line if coasting will clear it before the displayed green ends.
    let comfortable = speed * (0.35 + speed / (2. * braking.max(0.1)));
    let coasting = speed.min(cruise) * (left - dt - 0.08);
    !(distance < comfortable && coasting > distance + 0.35)
}

#[derive(Clone, Copy)]
pub(super) struct DecisionInputs<'a> {
    pub dt: f64,
    pub leaders_at_start: &'a LaneOccupants,
    pub signals: &'a JunctionSignalController,
    pub pedestrians: &'a [Pedestrian],
    pub intents: &'a BTreeMap<EntityId, crate::events::VehicleIntent>,
    pub proposals: &'a BTreeMap<u64, crate::simulation::AgentAction>,
    pub admission: &'a BTreeMap<u64, admission::Hold>,
    pub shared_stops: &'a BTreeMap<u64, f64>,
}

pub(super) struct Decision {
    pub vehicle: Vehicle,
    pub travel: f64,
    pub motion: Option<Motion>,
    pub limited_by_traffic: bool,
    pub braking: f64,
    pub pass_signal: bool,
    pub keep_clear: bool,
    pub recovering: bool,
    pub can_recover: bool,
    pub perceived: Option<Vec<Vec<Occupant>>>,
}

impl World {
    // Keep the front of a merging vehicle behind both stop lines. At an
    // unmarked lane seam only the reference point needs to stay inside.
    pub(in crate::simulation) fn change_limit(
        &self,
        source: &DirectedLane,
        target: &DirectedLane,
        length: f64,
    ) -> f64 {
        let limit = |lane: &DirectedLane| {
            if lane.signal_junction_id.is_none()
                && self.signals.lane_signs[lane.index].stop_edge.is_none()
            {
                lane.length - SIGNAL_STOP_MARGIN
            } else {
                self.signal_stop(lane, length)
            }
        };
        limit(source).min(target.parallel_station(source, limit(target)))
    }

    pub(super) fn decide_motion(
        &self,
        original: &Vehicle,
        native: Option<(&mut Driver, &mut LaneScratch)>,
        occupants: &LaneOccupants,
        inputs: DecisionInputs<'_>,
    ) -> Result<Decision, CoreError> {
        let DecisionInputs {
            dt,
            leaders_at_start,
            signals,
            pedestrians,
            intents,
            proposals,
            admission,
            shared_stops,
        } = inputs;
        let motor_model = self.traffic_model();
        let motor_parameters = self.traffic_model_params();
        let mut vehicle = original.clone();
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        let is_cyclist = vehicle.is_cyclist();
        let lane_signs = self.rules_for(is_cyclist);
        let (driver, mut scratch) = native.unzip();
        let view = driver.as_ref().map(|d| d.frame.as_ref());
        let perceived = view
            .zip(scratch.as_deref_mut())
            .map(|(f, buffer)| buffer.project(f, self));
        let leaders_at_start = perceived.unwrap_or(leaders_at_start);
        let intent = intents.get(&EntityId(vehicle.id));
        let (length, width, height) = vehicle.dimensions(self.config);
        let rect = Footprint::Rectangle { length, width };
        let safety_clearance = Footprint::Rectangle {
            length: length + 2.0 * SAFETY_MARGIN_M,
            width: width + 2.0 * SAFETY_MARGIN_M,
        };
        let model = if is_cyclist {
            TrafficModelPreset::IdmStandard
        } else {
            motor_model
        };
        let profile = vehicle.driver_profile;
        let mut cruise = if is_cyclist {
            lane_signs[lane.index]
                .limit_at(lane, vehicle.s_along_lane)
                .min(cyclists::desired_speed(&vehicle))
        } else {
            self.motor_cruise(&vehicle)
        };
        if let Some(intent) = intent.filter(|intent| intent.decel.is_none()) {
            cruise = lane_signs[lane.index]
                .limit_at(lane, vehicle.s_along_lane)
                .min(intent.speed);
        }
        let mut parameters = if is_cyclist {
            vehicle
                .rider
                .map_or_else(cyclists::parameters, |r| r.parameters())
        } else {
            driver_parameters(motor_parameters, profile)
        };
        if model == TrafficModelPreset::CarlaTm {
            parameters.min_gap_m = vehicle.carla_tm_margin(parameters.min_gap_m);
        }
        let friction = self.effective_friction_at(original.pose.position);
        let remaining = lane.length - vehicle.s_along_lane;
        let braking = parameters.comfort_decel * friction;
        // A routine reduction in the posted speed should not require the
        // same deceleration as stopping for a queue. Use the curve approach
        // envelope, including where a low-speed exit follows a short turn.
        let easing = if view.is_some() {
            braking.min(1.5 * friction)
        } else {
            braking
        };
        let station = vehicle.s_along_lane;
        let signs = &lane_signs[lane.index];
        let mut sign_speed = signs.speed(lane, station, easing);
        let curve_limit = |index, station, offset| {
            if is_cyclist {
                self.cyclist_curve_speed(index, station, offset)
            } else {
                curve_approach_speed(
                    &self.map.network.driving_lanes[index],
                    &self.map.curve_limits[index],
                    station,
                    offset,
                )
            }
        };
        let mut curve_speed = curve_limit(lane.index, vehicle.s_along_lane, 0.0);
        let successors = self
            .map
            .network
            .usable_successors(lane, is_cyclist, vehicle.approach);
        if remaining < CURVE_LOOKAHEAD_M {
            // Before committing at a fork, allow for the tightest turn.
            // Once a native driver has chosen a usable connector, a turn
            // in a different direction must not slow the through movement.
            // A short approach and another connector can both fit inside
            // the braking distance. Anticipate bends across these seams.
            let mut selected = false;
            if view.is_some() && !is_cyclist {
                for (next, station, offset) in
                    self.driving_sections(&vehicle, CURVE_LOOKAHEAD_M).skip(1)
                {
                    selected = true;
                    curve_speed = curve_speed.min(curve_limit(next.index, station, offset));
                    sign_speed =
                        sign_speed.min(lane_signs[next.index].speed(next, -offset, easing));
                }
            }
            if !selected {
                for next in successors.clone() {
                    curve_speed = curve_speed.min(curve_limit(next, 0.0, remaining));
                }
            }
        }
        if model == TrafficModelPreset::CarlaTm {
            let target = cruise;
            let mut preview = |index: usize, s: f64| {
                cruise = cruise.min(lane_signs[index].carla_tm_target(
                    &vehicle,
                    s,
                    target,
                    parameters.speed_diff_pct,
                ));
            };
            preview(lane.index, station);
            if let Some(change) = vehicle.lane_change {
                preview(
                    change.target_lane,
                    change.target_station(&self.map.network, station),
                );
            }
            let mut distance = remaining;
            for next in vehicle.carla_tm_route() {
                if distance >= 3.5 * target {
                    break;
                }
                preview(next, -distance);
                distance += self.map.network.driving_lanes[next].length;
            }
        }
        let mut stop = signs.stop(station, length * 0.5, None);
        let mut consider = |index: usize, s: f64| {
            let rules = &lane_signs[index];
            sign_speed =
                sign_speed.min(rules.speed(&self.map.network.driving_lanes[index], s, easing));
            if let Some(candidate) = rules.stop(s, length * 0.5, None)
                && stop.is_none_or(|(_, distance)| candidate.1 < distance)
            {
                stop = Some(candidate);
            }
        };
        if let Some(change) = vehicle.lane_change {
            consider(
                change.target_lane,
                change.target_station(&self.map.network, station),
            );
        }
        if remaining < CURVE_LOOKAHEAD_M {
            let mut options = successors.clone();
            let next = vehicle
                .planned_successor
                .filter(|i| lane.successors.contains(i))
                .or_else(|| options.next().filter(|_| options.next().is_none()));
            if let Some(next) = next {
                consider(next, -remaining);
            }
        }
        let sign_stop = vehicle.stop_distance(stop, dt);
        cruise = cruise.min(curve_speed).min(sign_speed);
        let observed = perceived.unwrap_or(occupants);
        let light_stop = |lane: &DirectedLane| {
            view.map_or_else(|| red_or_yellow(lane, signals), |v| v.red_or_yellow(lane))
                .then(|| {
                    (self.signal_stop(lane, length) - original.rider.map_or(0., |r| r.setback))
                        .max(0.)
                })
        };
        let apparent_decel = |id| {
            if view.is_some() {
                return braking;
            }
            self.vehicle_by_id(id)
                .map_or(braking, |car| self.apparent_decel(car))
        };
        let leader = |index: usize, at: f64, cruise: f64| {
            let ahead = if let Some(r) = vehicle.rider {
                self.rider_leader(&vehicle, r, &leaders_at_start[index])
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
            leader(lane.index, station, cruise);
        let target_leader = vehicle.lane_change.map(|change| {
            let target = &self.map.network.driving_lanes[change.target_lane];
            let at = change.target_station(&self.map.network, station);
            curve_speed = curve_speed.min(curve_limit(target.index, at, 0.));
            cruise = cruise
                .min(lane_signs[target.index].limit_at(target, at))
                .min(curve_speed);
            leader(target.index, at, cruise)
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
                            other.0 != vehicle.id && !self.separate_strips(&vehicle, next, other.0)
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .copied()
                })
                .flatten();
            let branch = if view.is_some() && !is_cyclist {
                self.diverging_leader(
                    &vehicle,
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
            if lane.taper_lane.is_some() {
                check_ahead(lane.index, -station, false);
            }
            for (section, _, distance) in self.driving_sections(&vehicle, horizon).skip(1) {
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
            check_ahead(next, lane.length - original.s_along_lane, true);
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
                    body.following_gap(&vehicle, (length, width, height))
                    && distance < gap
                    && id != lead_id
                {
                    (gap, leader_speed, leader_decel, lead_id) =
                        (distance, speed, apparent_decel(id), id);
                }
            }
        }
        let nearest = target_leader
            .filter(|(other, ..)| *other < gap)
            .map_or((gap, leader_speed, lead_id), |(g, v, _, id)| (g, v, id));
        let nearest_gap = nearest.0;
        let mut free_distance = (nearest_gap - FOLLOW_CLEARANCE_M).max(0.0);
        let rtor = rtor_thresholds(signals.config(), profile);
        let rtor_permitted = view.is_none()
            && self.right_turn_on_red_permitted(
                original,
                lane,
                signals,
                occupants,
                pedestrians,
                rtor,
            );
        if rtor_permitted || (view.is_none() && self.in_rtor_junction_turn(lane, signals)) {
            cruise = cruise.min(rtor.max_turn_speed_mps);
        }
        if rtor_permitted
            && !lane.right_turn_only
            && let Some(r) = &mut vehicle.rider
        {
            r.snapshot.action = super::super::RidingAction::CrossingOnRed;
        }
        let rush_light = model == TrafficModelPreset::CarlaTm
            && red_or_yellow(lane, signals)
            && vehicle
                .carla_tm_ignore_light(self.traffic.dawdle_seed, parameters.ignore_lights_ratio);
        // Overshooting the clearance target is not permission to enter on red.
        let overhang = station - self.signal_line(lane, length);
        let past_line = past_signal_line(overhang, original.speed * dt, aspect(lane, signals));
        let pass_signal =
            (rtor_permitted && model != TrafficModelPreset::CarlaTm) || rush_light || past_line;
        let approach_stop = |lane: &DirectedLane, offset: f64| {
            light_stop(lane)
                .or_else(|| {
                    let left = view?.green_time(lane, self.scenario.event_time)?;
                    let distance = offset + self.signal_line(lane, length) - station;
                    stopping_for_countdown(
                        left,
                        distance,
                        original.speed,
                        cruise,
                        parameters.max_accel,
                        braking,
                        dt,
                    )
                    .then(|| self.signal_stop(lane, length))
                })
                .map(|s| s + offset)
        };
        let mut stop_line = if pass_signal {
            None
        } else {
            approach_stop(lane, 0.)
        };
        let mut line_reason = StopReason::Signal;
        // Only react to a downstream signal observed by this driver.
        if view.is_some() && stop_line.is_none() {
            stop_line = self
                .approach_sections(&vehicle)
                .find_map(|(section, offset)| approach_stop(section, offset));
        }
        if let Some(entry) = vehicle.carla_tm_queue_entry() {
            line_reason = StopReason::JunctionQueue;
            // A served STOP sign must not release a car into an occupied
            // crossing before the two-second FIFO dwell expires.
            stop_line = Some(if original.speed < 0.001 {
                station
            } else if sign_stop.is_finite() && station + sign_stop <= entry + 0.5 * length {
                // Honour the posted position, bounded by the connection entrance.
                (station + sign_stop).min(entry)
            } else {
                (entry - SIGNAL_STOP_MARGIN).max(0.0)
            });
        }
        let mut blocker = None;
        if parameters.keep_clear
            && vehicle.planned_change(&self.map.network).is_none()
            && !lane.is_junction_lane
        {
            let mut exits = successors
                .clone()
                .filter(|&i| {
                    vehicle
                        .planned_successor
                        .is_none_or(|selected| selected == i)
                })
                .map(|next| self.junction_exit(&vehicle, next, observed));
            if let Some(exit) = exits.next()
                && exit != Exit::Clear
                && exits.all(|other| other != Exit::Clear)
            {
                let junction_stop = self.signal_stop(lane, length);
                if stop_line.is_none_or(|stop| junction_stop < stop) {
                    stop_line = Some(junction_stop);
                    line_reason = StopReason::BlockedExit;
                    blocker = exit.blocker();
                }
            }
        }
        if let Some(hold) = admission.get(&vehicle.id)
            && stop_line.is_none_or(|stop| hold.station < stop)
        {
            stop_line = Some(hold.station);
            line_reason = hold.reason;
            blocker = hold.blocker;
        }
        if let Some(&hold) = shared_stops.get(&vehicle.id)
            && stop_line.is_none_or(|stop| hold < stop)
        {
            stop_line = Some(hold);
            line_reason = StopReason::SharedLane;
        }
        let signal_distance =
            stop_line.map_or(f64::INFINITY, |stop| (stop - vehicle.s_along_lane).max(0.0));
        if let Some(frame) = view
            && let Some(path) = self.plan_excursion(&vehicle, frame)?
        {
            vehicle.lateral = Some(path);
        }
        let hazard_pose = Pose3 {
            yaw: self
                .map
                .network
                .sample_lane_pose(lane.index, vehicle.s_along_lane)?
                .yaw,
            ..original.pose
        };
        let (mut hazard_distance, mut hazard_id) =
            if let (Some(path), Some(frame)) = (vehicle.lateral, view) {
                self.excursion_stop(&vehicle, path, frame)?
            } else {
                self.nearest_hazard(view, hazard_pose, (length, width, height))
            };
        if hazard_id.is_some()
            && let (Some(change), Some(frame)) = (vehicle.lane_change, view)
            && vehicle.speed <= change.sweep() / change.duration_s
            && change.clear_at_crawl(self, &vehicle, frame)?
        {
            let run = change.sweep();
            cruise = cruise.min(run / change.duration_s);
            let end = station + run * (1. - change.progress);
            let target = self.map.network.sample_lane_pose(
                change.target_lane,
                change.target_station(&self.map.network, end),
            )?;
            (hazard_distance, hazard_id) =
                self.nearest_hazard(view, target, (length, width, height));
            hazard_distance += end - station;
        }
        let queued = model != TrafficModelPreset::CarlaTm
            && lane.signal_junction_id.is_some()
            && vehicle.queue_departure(
                !pass_signal && light_stop(lane).is_some(),
                remaining,
                gap,
                leader_speed,
                dt,
                original
                    .rider
                    .map(|r| r.reaction)
                    .or(self.config.queue_reaction_s),
            );
        let conflict_distance = self.conflict_stop_distance(original, observed, false);
        let target_conflict = vehicle.lane_change.map_or((f64::INFINITY, None), |change| {
            self.lane_conflict_distance(
                original,
                change.target_lane,
                change.target_station(&self.map.network, original.s_along_lane),
                observed,
                false,
            )
        });
        let can_recover = conflict_distance.0.is_finite()
            && free_distance > CONFLICT_STOP_MARGIN
            && stop_line.is_none();
        let recovering = can_recover && original.yielding_time >= YIELD_RECOVERY_DELAY;
        let (mut conflict_stop, mut conflict_id, taper_yield) = if recovering {
            self.conflict_stop_distance(original, observed, true)
        } else {
            conflict_distance
        };
        let mut stop_distance = f64::INFINITY;
        let mut stop_reason = None;
        let mut consider_stop = |distance: f64, reason| {
            if distance < stop_distance {
                stop_distance = distance;
                stop_reason = Some(reason);
            }
        };
        if queued {
            consider_stop(0.0, StopReason::DepartureDelay);
        }
        consider_stop(signal_distance, line_reason);
        if let Some(distance) = vehicle.call_distance() {
            consider_stop(distance.max(0.), StopReason::PassengerStop);
        }
        let courtesy = view
            .and_then(|frame| self.courtesy_stop(&vehicle, frame, braking, parameters.min_gap_m));
        if let Some((distance, _)) = courtesy {
            consider_stop(distance, StopReason::MergeCourtesy);
        }
        let mut change_end = f64::INFINITY;
        let mut opening_end = None;
        if let Some(target) = vehicle.planned_change(&self.map.network) {
            let path = vehicle.motor_trip().unwrap().remaining();
            let window = self
                .map
                .lane_permissions
                .deadline(&self.map.network, path, vehicle.merge_target())
                .expect("validated lane change");
            if vehicle.lane_change.is_some() {
                let edge = self
                    .map
                    .lane_permissions
                    .openings(lane.index, target)
                    .find(|w| station >= w.first_start && station <= w.end)
                    .map_or(station, |w| w.end);
                opening_end = Some(edge);
                change_end = edge.min(window.end);
            } else {
                free_distance = free_distance.min((window.last_start - station).max(0.));
                let mut aim = self.map.lane_permissions.planned_wait(
                    &self.map.network,
                    path,
                    &window,
                    length + parameters.min_gap_m,
                );
                // A red light can hold the vehicle until the last opening.
                // Reserve the runout from the actual stop line, projected
                // onto the source (arc lengths may differ on a curved kerb).
                if let Some(frame) = view {
                    let other = &self.map.network.driving_lanes[target];
                    let end = self.change_limit(lane, other, length).min(window.end);
                    let launch = self.preferred_launch(
                        &vehicle,
                        path,
                        &window,
                        end,
                        &leaders_at_start[target],
                    );
                    aim = self
                        .improve_merge_view(
                            &vehicle,
                            frame,
                            &window,
                            aim,
                            &leaders_at_start[target],
                        )
                        .min(launch);
                    if let Some(driver) = driver.as_ref() {
                        // The preferred waiting point is a courtesy gap.
                        // A late arrival can be too close to reach it with
                        // service braking. Retain the real launch limit.
                        let rise = driver.config(self).braking.brake_response_time_s;
                        let stop = original.speed * (dt + rise * (1. - original.brake_fraction))
                            + original.speed.powi(2) / (2. * braking);
                        let latest = window.wait_at().min(window.last_start);
                        aim = aim.max((station + stop).min(latest));
                    }
                }
                consider_stop((aim - station).max(0.), StopReason::LaneChange);
            }
        } else if let Some(window) = self.map.lane_permissions.final_window(lane.index) {
            if vehicle.lane_change.is_some() {
                change_end = self
                    .map
                    .lane_permissions
                    .change_end(lane.index, station)
                    .unwrap_or(station);
            } else {
                // Drivers can stop slightly short of their aim. Aim inside
                // the opening and cap travel at the last legal launch,
                // even when only one launch station fits.
                free_distance = free_distance.min((window.last_start - station).max(0.));
                consider_stop((window.wait_at() - station).max(0.), StopReason::LaneChange);
            }
        }
        if vehicle.lane_change.is_none()
            && vehicle.planned_change(&self.map.network).is_none()
            && let Some(trip) = vehicle.motor_trip()
            && let Some(distance) = self.map.lane_permissions.distance_to_change(
                &self.map.network,
                trip.remaining(),
                station,
                length + parameters.min_gap_m,
                vehicle.upcoming_stop(),
            )
        {
            consider_stop(distance, StopReason::LaneChange);
        }
        if let Some(distance) = vehicle.lc2013.merge_stop {
            consider_stop(distance, StopReason::LaneChange);
        }
        let (pedestrian_distance, pedestrian_id, passing_walker) = if let Some(frame) = view {
            self.pedestrian_yield_distance_within(
                original,
                frame.pedestrians.iter().map(|p| p.as_ref()),
                CROSS_LANE_RANGE_M,
                view,
            )
        } else {
            self.pedestrian_yield_distance_within(original, pedestrians, CROSS_LANE_RANGE_M, None)
        };
        consider_stop(pedestrian_distance, StopReason::Pedestrian);
        if passing_walker {
            cruise = cruise.min(1.4);
        }
        if let Some(frame) = view
            && lane.is_junction_lane
        {
            if let Some((approach, at, id)) = frame.turning_merge
                && approach == lane.index
                && at - station < conflict_stop
            {
                conflict_stop = (at - station).max(0.);
                conflict_id = Some(id);
            }
            let (distance, id) = self.obstructed_turn(&vehicle, frame)?;
            if distance <= conflict_stop {
                conflict_stop = distance;
                conflict_id = id;
            }
        }
        if target_conflict.0.max(0.) < conflict_stop {
            conflict_stop = target_conflict.0.max(0.);
            conflict_id = target_conflict.1;
        }
        consider_stop(conflict_stop, StopReason::Conflict);
        consider_stop(hazard_distance, StopReason::Hazard);
        consider_stop(sign_stop, StopReason::Sign);
        if let Some(change) = vehicle.lane_change {
            let target = &self.map.network.driving_lanes[change.target_lane];
            // While the first shift is still provisional, the route
            // cursor points at the old path. Reserve the next launch on
            // the proposed route now, before we use its braking distance.
            if let Some(path) = vehicle.motor_trip().and_then(|trip| trip.pending_suffix())
                && path.first() == Some(&target.index)
                && let Some(next) =
                    self.map
                        .lane_permissions
                        .deadline(&self.map.network, path, None)
            {
                change_end = change_end.min(target.parallel_station(lane, next.last_start));
            }
            // A via point, a solid line or a subsequent merge can require
            // completing the sweep well before either stop line. Budget
            // the lateral motion against the same limit as the hard stop.
            let line = self.change_limit(lane, target, length);
            let mut end = line.min(change_end);
            if view.is_some() {
                if let Some(next) = self.next_merge(&vehicle, target.index) {
                    // A soft reservation must never strand a shift already
                    // under way. Keep its remaining lead-in and lateral run.
                    let lead = change.signal_lead_s;
                    let run = original.speed * lead
                        + 0.5 * parameters.max_accel * lead * lead
                        + change.sweep() * (1. - change.progress);
                    let finish = station + run + MERGE_BUFFER_M;
                    if finish > end
                        && let Some(edge) = opening_end
                    {
                        end = end.max(next.last.min(edge).min(line));
                    }
                    end = end.min(next.wait.max(finish));
                }
                cruise = cruise.min(change.completion_speed(end - station));
            }
            consider_stop((end - station).max(0.), StopReason::LaneChange);
        }
        // The handoff to or from physics control also has to reach the
        // observer through a sample. A pending frame keeps its own ego.
        let observed_ego = view.map_or_else(|| self.external_ego(), |f| f.ego.as_ref());
        if let Some(ego) = observed_ego {
            let preview = SweptObbSafetyFilter {
                // Test the observed ego alone. Scenery is checked on the
                // actual swept motion. A projection down the source lane
                // during a merge can otherwise attribute a kerb to an ego
                // behind us and prevent the two drivers separating.
                scenery: None,
                footprint: rect,
                clearance: safety_clearance,
                height,
                vehicles: &BTreeMap::from([(ego.id, body(ego, self.config))]),
                external_ego: Some(ego.id),
                pedestrians: &[],
                hazards: &[],
            };
            let braking = parameters.comfort_decel * friction;
            let end = (vehicle.s_along_lane
                + 0.4 * original.speed
                + original.speed.powi(2) / (2.0 * braking)
                + SAFETY_MARGIN_M
                + 0.5)
                .min(lane.length);
            if let Some((_, _, distance)) = preview.clip(
                &self.map.network,
                original,
                &[(lane.index, vehicle.s_along_lane, end)],
            )? {
                consider_stop(
                    (distance - SAFETY_MARGIN_M).max(0.0),
                    StopReason::ExternalEgo,
                );
            }
        }
        let sumo = model.sumo_driver(parameters, friction);
        let follow_speed = |gap, leader_speed, apparent_decel| {
            if model == TrafficModelPreset::CarlaTm {
                // TM uses the requested gap as the threshold for a brake
                // command. Physical clearance is enforced independently.
                return crate::simulation::models::FollowingDecision {
                    speed: f64::INFINITY,
                    emergency_limit: crate::simulation::models::stopping_limit(
                        original.speed,
                        gap - FOLLOW_CLEARANCE_M,
                        leader_speed,
                        2.5 * braking,
                        dt,
                    ),
                    stop_travel_m: f64::INFINITY,
                };
            }
            if let Some(driver) = sumo {
                return driver.decision(
                    original.speed,
                    cruise,
                    Leader {
                        gap,
                        speed: leader_speed,
                        apparent_decel,
                    },
                    false,
                    dt,
                );
            }
            model.following_decision(
                parameters,
                original.speed,
                cruise,
                (gap, leader_speed),
                friction,
                dt,
            )
        };
        let mut stop_speed = if let Some(driver) = sumo {
            driver.decision(
                original.speed,
                cruise,
                Leader {
                    gap: stop_distance,
                    speed: 0.0,
                    apparent_decel: braking,
                },
                true,
                dt,
            )
        } else if model == TrafficModelPreset::CarlaTm {
            follow_speed(stop_distance + FOLLOW_CLEARANCE_M, 0.0, braking)
        } else {
            follow_speed(stop_distance + parameters.min_gap_m, 0.0, braking)
        };
        // These targets already include clearance from the conflict.
        // A virtual stationary leader adds a full following headway on
        // top and can demand emergency braking on a comfortable approach.
        // Allow for one control tick and the actuator's pressure rise.
        // The physical and emergency limits below still take priority.
        let yielding_at_taper = taper_yield && stop_reason == Some(StopReason::Conflict);
        if (yielding_at_taper
            || matches!(
                stop_reason,
                Some(StopReason::Pedestrian | StopReason::JunctionQueue | StopReason::LaneChange)
            ))
            && let Some(driver) = driver.as_ref()
            && !proposals.contains_key(&vehicle.id)
        {
            let rise = driver.config(self).braking.brake_response_time_s;
            let reserve = original.speed * (dt + rise * (1. - original.brake_fraction));
            let room = stop_distance - reserve;
            if room > 0. {
                let decel =
                    (original.speed.powi(2) / (2. * room)).max(parameters.comfort_decel * friction);
                stop_speed.speed = stop_speed.speed.max(original.speed - decel * dt);
            }
        }
        let mut following = follow_speed(gap, leader_speed, leader_decel);
        if let Some((target_gap, target_speed, target_decel, _)) = target_leader {
            following = following.combine(follow_speed(target_gap, target_speed, target_decel));
        }
        let decision = following.combine(stop_speed);
        let agent_action = proposals.get(&vehicle.id).copied();
        let nominal_speed = if let Some(action) = agent_action {
            // The driver may command more braking than the vehicle can supply.
            let accel = action.acceleration_mps2.clamp(
                -driver
                    .as_ref()
                    .expect("native policy")
                    .config(self)
                    .braking
                    .emergency_decel,
                parameters.max_accel,
            );
            let mut proposed = (original.speed + accel * dt).clamp(0.0, cruise.max(original.speed));
            if nearest_gap.is_finite() {
                proposed = proposed.min(following.speed);
            }
            if stop_distance.is_finite() {
                proposed = proposed.min(stop_speed.speed);
            }
            vehicle.perceived_accel_timer = 0.0;
            vehicle.held_accel = 0.0;
            proposed
        } else if model == TrafficModelPreset::CarlaTm {
            let (unconstrained, actual) =
                vehicle.carla_tm_follow(cruise, nearest, stop_distance, parameters, friction, dt);
            following.speed = unconstrained;
            actual
        } else {
            decision.speed
        };
        vehicle.speed = nominal_speed;
        if agent_action.is_none()
            && view.is_none()
            && model != TrafficModelPreset::CarlaTm
            && profile.reaction_delay_s > 0.0
        {
            if vehicle.perceived_accel_timer == 0.0 {
                vehicle.held_accel = ((nominal_speed - original.speed) / dt).clamp(
                    -2.5 * parameters.comfort_decel * friction,
                    parameters.max_accel,
                );
                vehicle.perceived_accel_timer = profile.reaction_delay_s;
            }
            vehicle.perceived_accel_timer = (vehicle.perceived_accel_timer - dt).max(0.0);
            vehicle.speed =
                (original.speed + vehicle.held_accel * dt).clamp(0.0, cruise.max(original.speed));
            let held_travel = (0.5 * original.speed + 0.5 * vehicle.speed) * dt;
            // Unfiltered braking can override slow perception near a vehicle or stop line.
            if nearest_gap < 4.0
                || stop_distance <= 4.0
                || held_travel >= stop_distance.min(free_distance)
            {
                vehicle.speed = vehicle.speed.min(nominal_speed);
            }
        }
        vehicle.speed = vehicle.speed.min(vehicle.lc2013.speed_cap());
        // Emergency braking always overrides held reactions.
        let emergency_braking = vehicle.speed > decision.emergency_limit
            || vehicle.carla_tm_control().is_some_and(|c| c.emergency);
        vehicle.speed = vehicle.speed.min(decision.emergency_limit);
        if model == TrafficModelPreset::Krauss {
            // Sample per driver and reaction interval, not per integration
            // tick or position in the update order. Use the tick midpoint.
            let interval =
                ((self.scenario.event_time + 0.5 * dt) / parameters.time_headway_s) as u64;
            let seed = DeterministicRng::from_seed_and_entity(self.traffic.dawdle_seed, vehicle.id)
                .next_u64();
            let draw = DeterministicRng::from_seed_and_entity(seed, interval).next_f64();
            vehicle.speed = (vehicle.speed
                - parameters.dawdle * parameters.max_accel.min(vehicle.speed) * dt * draw)
                .max(0.0);
        }
        // Follow the curve envelope with bounded service braking. Physical
        // conflicts can still demand stronger braking later in the step.
        let curve_braking = parameters.comfort_decel * friction;
        vehicle.speed = vehicle
            .speed
            .min(curve_speed.max(original.speed - curve_braking * dt));
        let jerk = if is_cyclist { 1.6 } else { MAX_ACCEL_JERK };
        let accel_limit = original.positive_accel + jerk * dt;
        if model != TrafficModelPreset::CarlaTm {
            vehicle.speed = vehicle.speed.min(original.speed + accel_limit * dt);
        }
        if is_cyclist {
            vehicle.speed = vehicle.speed.min(crate::entity::CYCLIST_MAX_SPEED);
        }
        if recovering || vehicle.clearance_from.is_some() {
            vehicle.speed = vehicle.speed.min(YIELD_RECOVERY_SPEED);
        }
        if let Some(intent) = intent {
            let cap = (original.speed - intent.decel.unwrap_or(parameters.comfort_decel) * dt)
                .max(intent.speed);
            vehicle.speed = vehicle.speed.min(cap);
        }
        // A newly placed vehicle or a late lane change can miss the start
        // of the sign's approach envelope. A posted limit is a cruise
        // target, not a stationary obstacle. Avoid requesting an impulse
        // from the native brake actuator to reach it in a single tick.
        // A lower speed required by actual traffic still takes precedence.
        let sign_target = if driver.is_some() {
            sign_speed.max(original.speed - braking * dt)
        } else {
            sign_speed
        };
        vehicle.speed = vehicle.speed.min(sign_target);
        let mut step = crate::simulation::LongitudinalStep {
            native_driver: None,
            agent_action,
            start_speed: original.speed,
            leader_id: nearest_gap.is_finite().then_some(nearest.2),
            leader_gap_m: nearest_gap.is_finite().then_some(nearest_gap),
            stop_reason,
            stop_id: match stop_reason {
                // Distinguish waiting on a stationary queue from the
                // driver's own reaction time after its leader pulls away.
                Some(StopReason::DepartureDelay) if stopped_leader(gap, leader_speed) => {
                    Some(lead_id)
                }
                Some(StopReason::BlockedExit | StopReason::JunctionQueue) => blocker,
                Some(StopReason::MergeCourtesy) => courtesy.map(|(_, id)| id),
                Some(StopReason::Conflict) => conflict_id,
                Some(StopReason::Pedestrian) => pedestrian_id,
                Some(StopReason::Hazard) => hazard_id,
                Some(StopReason::ExternalEgo) => observed_ego.map(|car| car.id),
                _ => None,
            },
            stop_distance_m: stop_reason.map(|_| stop_distance),
            requested_travel_m: 0.0,
            travel_limited_m: 0.0,
            path_limited_m: 0.0,
            swept_clipped_m: 0.0,
            following_speed: following.speed,
            nominal_speed,
            requested_speed: vehicle.speed,
            emergency_braking,
            travel_limited: false,
            swept_clipped: false,
        };
        let (travel, motion) = if let Some(driver) = driver {
            let stop_id = step.stop_id;
            let trajectory = driver.actuate(
                self,
                &mut step,
                crate::simulation::native::DrivingConditions {
                    stop_id,
                    friction,
                    dt,
                    pressure: original.brake_fraction,
                    leader_speed: nearest.1,
                    parameters,
                },
            );
            let sample = trajectory.at(dt);
            vehicle.speed = sample.speed;
            step.requested_travel_m = sample.travel_m;
            vehicle.longitudinal_step = Some(step);
            vehicle.apply_brake_sample(sample, self.scenario.event_time);
            (sample.travel_m, Some(trajectory))
        } else {
            let mut requested = (0.5 * original.speed + 0.5 * vehicle.speed) * dt;
            if vehicle.speed == 0.0 {
                requested = requested.min(decision.stop_travel_m);
            }
            let travel = requested.min(free_distance).min(stop_distance);
            step.requested_travel_m = requested;
            step.travel_limited_m = requested - travel;
            step.travel_limited = travel < requested;
            vehicle.longitudinal_step = Some(step);
            (travel, None)
        };
        let limited_by_traffic = nearest_gap.is_finite() || stop_distance.is_finite();
        if step.travel_limited {
            vehicle.speed = 0.0;
        }
        let s = vehicle.s_along_lane + travel;
        if !s.is_finite() {
            return Err(parameter_error("dt", "traffic movement is not finite"));
        }
        Ok(Decision {
            vehicle,
            travel,
            motion,
            limited_by_traffic,
            braking,
            pass_signal,
            keep_clear: parameters.keep_clear,
            recovering,
            can_recover,
            perceived: scratch.filter(|_| s >= lane.length).map(LaneScratch::take),
        })
    }
}
