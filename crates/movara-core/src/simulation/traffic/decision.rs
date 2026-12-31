//! Longitudinal and lateral decisions. Native drivers read only their own
//! sensor frame and the junction assignments fixed before this phase.
use super::following::Following;
use super::preview::RoadPreview;
use super::signal_approach::{ApproachSpeed, SignalDecision};
use super::*;
use crate::network::lane_permissions::MERGE_BUFFER_M;
use crate::simulation::native::RoadPace;
use crate::simulation::{braking::Motion, native::Driver};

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
        let (driver, scratch) = native.unzip();
        let view = driver.as_ref().map(|d| d.frame.as_ref());
        let perceived = view.zip(scratch).map(|(f, buffer)| buffer.project(f, self));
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
        let pace = driver.as_ref().map(|d| {
            RoadPace::new(
                original.speed,
                braking,
                friction,
                dt,
                d.config(self).braking,
            )
        });
        let RoadPreview {
            source_speed,
            road_speed,
            curve_speed,
            sign_speed,
            stop,
        } = self.road_preview(&vehicle, cruise, braking, pace, parameters);
        let sign_stop = vehicle.stop_distance(stop, dt);
        let station = vehicle.s_along_lane;
        let successors = self
            .map
            .network
            .usable_successors(lane, is_cyclist, vehicle.approach);
        let observed = perceived.unwrap_or(occupants);
        let Following {
            primary: (gap, leader_speed, leader_decel, lead_id),
            adjacent: target_leader,
        } = self.following(
            &vehicle,
            leaders_at_start,
            view,
            braking,
            source_speed,
            road_speed,
        );
        cruise = road_speed;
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
        let SignalDecision {
            pass_signal,
            mut stop_line,
            queued_at_signal,
        } = self.signal_decision(
            &vehicle,
            signals,
            view,
            ApproachSpeed {
                current: vehicle.speed,
                cruise,
                acceleration: parameters.max_accel,
                braking,
                applied: driver.as_ref().map_or(0., |d| {
                    d.config(self)
                        .braking
                        .deceleration(vehicle.brake_fraction, friction)
                }),
                leader_room: nearest_gap
                    - parameters.min_gap_m
                    - vehicle.speed * parameters.time_headway_s,
                leader_speed: nearest.1,
                dt,
            },
            (rtor_permitted && model != TrafficModelPreset::CarlaTm) || rush_light,
        );
        let mut line_reason = StopReason::Signal;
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
                queued_at_signal,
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
        let (mut conflict_stop, mut conflict_id) = if recovering {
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
        let courtesy = driver.as_ref().and_then(|d| {
            self.courtesy_stop(
                &vehicle,
                &d.frame,
                d.config(self).braking,
                braking,
                parameters.min_gap_m,
            )
        });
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
            // completing the sweep well before either stop line.
            let line = self.change_limit(lane, target, length);
            let mut end = line.min(change_end);
            let mut stripe_clear = false;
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
                } else if opening_end == Some(end) && end < line && vehicle.merge_target().is_none()
                {
                    // A solid stripe ends permission to change lanes, not to
                    // drive straight. If even full acceleration leaves room
                    // to finish, braking to rest at the stripe would force
                    // the receiving queue to brake for an imaginary obstacle.
                    // At low speed reserve the distance-limited sweep too.
                    let time = change.signal_lead_s + change.duration_s * (1. - change.progress);
                    let speed = original.speed.max(change.sweep() / change.duration_s);
                    let run = speed * time + 0.5 * parameters.max_accel * time * time;
                    stripe_clear = run + MERGE_BUFFER_M <= end - station;
                }
                cruise = cruise.min(change.completion_speed(end - station));
            }
            let stop = if stripe_clear { line } else { end };
            consider_stop((stop - station).max(0.), StopReason::LaneChange);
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
        let stop_id = match stop_reason {
            // Distinguish waiting on a stationary queue from the
            // driver's own reaction time after its leader pulls away.
            Some(StopReason::DepartureDelay) if stopped_leader(gap, leader_speed) => Some(lead_id),
            Some(StopReason::BlockedExit | StopReason::JunctionQueue) => blocker,
            Some(StopReason::MergeCourtesy) => courtesy.map(|(_, id)| id),
            Some(StopReason::Conflict) => conflict_id,
            Some(StopReason::Pedestrian) => pedestrian_id,
            Some(StopReason::Hazard) => hazard_id,
            Some(StopReason::ExternalEgo) => observed_ego.map(|car| car.id),
            _ => None,
        };
        let input = longitudinal::Constraints {
            dt,
            friction,
            parameters,
            primary: Leader {
                gap,
                speed: leader_speed,
                apparent_decel: leader_decel,
            },
            adjacent: target_leader.map(|(gap, speed, apparent_decel, _)| Leader {
                gap,
                speed,
                apparent_decel,
            }),
            nearest,
            stop_distance,
            stop_reason,
            stop_id,
            free_distance,
            cruise,
            road_speed,
            recovery: recovering || vehicle.clearance_from.is_some(),
            intent: intent.copied(),
        };
        let action = proposals.get(&vehicle.id).copied();
        let response = if let Some(driver) = driver.as_ref() {
            input.native_response(
                &vehicle,
                pace.expect("native speed profile"),
                driver.config(self).braking,
                action,
            )
        } else {
            input.reference_response(self, &mut vehicle, model, curve_speed, sign_speed)
        };
        let (travel, motion) = input.execute(self, &mut vehicle, response, driver, action);
        let limited_by_traffic = nearest_gap.is_finite() || stop_distance.is_finite();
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
        })
    }
}
