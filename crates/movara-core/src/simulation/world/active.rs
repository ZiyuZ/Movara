//! Manual walking and cycling. Keep actors in their original population so
//! observation, collisions, trips and replenishment all retain their identity.
use super::*;
use crate::{contact::PoseSample, math::normalize_angle};

impl World {
    pub(super) fn active_control_mode(
        &mut self,
        id: EntityId,
        mode: ControlMode,
    ) -> Result<(), CoreError> {
        let bike = self
            .traffic
            .cyclists
            .binary_search_by_key(&id.0, |b| b.id)
            .ok();
        let walker = self.pedestrians.walkers.iter().find(|p| p.id == id.0);
        let (pose, speed, locked) = if let Some(i) = bike {
            let b = &self.traffic.cyclists[i];
            (b.pose, b.speed, b.accident.is_some())
        } else if let Some(p) = walker {
            (p.pose, p.speed, p.accident.is_some())
        } else {
            return Err(CoreError::InvalidStateTransition {
                entity_id: Some(id),
                reason: "unknown participant".into(),
            });
        };
        if mode == ControlMode::ExternalPhysics {
            return Err(ego_transition_error(
                "expected a motor vehicle in the world",
            ));
        }
        if locked || !self.contacts.ego_contacts.is_empty() {
            return Err(ego_transition_error(
                "clear the active contact before takeover",
            ));
        }
        if mode == ControlMode::ExternalControl {
            let mut state = EgoState::new(Some(id));
            state.mode = mode;
            state.return_to = self.ego.entity_id;
            state.velocity = lane_velocity(pose, speed);
            state.on_sidewalk = self.sidewalk_at(pose).is_some();
            self.ego = state;
            self.contacts.cleared_contact_ids.clear();
        } else if self.ego.drives(id.0) {
            if let Some(i) = bike {
                let sidewalk = self.sidewalk_at(pose);
                let road = if sidewalk.is_none() {
                    Some(self.automatic_takeover_pose().map_err(|_| {
                        ego_transition_error("return to a clear cycling lane or sidewalk")
                    })?)
                } else {
                    None
                };
                let b = &mut self.traffic.cyclists[i];
                b.approach = None;
                b.planned_successor = None;
                b.junction_grant = None;
                b.request_since = None;
                b.stopped_s = 0.;
                b.yielding_time = 0.;
                b.held_accel = 0.;
                b.brake_light = false;
                if let Some((lane, s, center)) = road {
                    b.lane_index = lane;
                    b.s_along_lane = s;
                    if let Some(rider) = &mut b.rider {
                        rider.rejoin(&self.map.network.driving_lanes[lane], s, center, pose);
                    }
                } else if let Some((index, s, center)) = sidewalk {
                    b.ride_sidewalk(index, s, center);
                }
            } else if let Some(p) = walker {
                let returned = self.rejoin_walk(p)?;
                if let Some(slot) = self.pedestrians.walkers.iter_mut().find(|p| p.id == id.0) {
                    *slot = returned;
                }
            }
            self.ego = EgoState::new(self.ego.return_to);
            self.contacts.cleared_contact_ids.clear();
            self.refresh_ego();
        }
        Ok(())
    }

    fn sidewalk_at(&self, pose: Pose3) -> Option<(usize, f64, Pose3)> {
        let point = pose.position;
        self.map
            .sidewalks
            .iter()
            .enumerate()
            .filter_map(|(i, path)| {
                let station = path.station_at(point.xy());
                let center = path.pose(station, 1.).ok()?;
                let delta = crate::network::walk::delta(point.xy(), center.position.xy());
                let dz = point.z - center.position.z;
                let radius = path.half_width;
                (dz.abs() < 0.8 && delta.length_squared() <= radius * radius).then_some((
                    delta.length_squared() + dz * dz,
                    i,
                    station,
                    center,
                ))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i, s, p)| (i, s, p))
    }

    fn rejoin_walk(&self, user: &Pedestrian) -> Result<Pedestrian, CoreError> {
        let mut p = user.clone();
        let destination = p.destination();
        p.sudden_cross = None;
        p.running = false;
        p.speed = 0.;
        p.walk.crossing_shift = 0.;
        p.walk.crossing_side_mps = 0.;
        p.walk.blocked_s = 0.;
        p.walk.sidestep = None;
        p.walk.motion = None;
        p.walk.last_crossing = None;
        p.walk.enter_delay_s = 0.;
        if let Some((sidewalk, s, center)) = self.sidewalk_at(p.pose) {
            p.sidewalk_index = sidewalk;
            p.s_along_path = s;
            p.direction = (p.pose.yaw - center.yaw).cos().signum();
            let from = SidewalkPosition { sidewalk, s };
            let route = destination
                .map(|to| self.pedestrian_route(from, to))
                .transpose()?;
            Self::install_walk(&mut p, route, Vec::new(), None);
            return Ok(p);
        }
        // Rejoin a marked crossing in the current direction and, for an OD
        // walker, recompute the remaining legs from the opposite landing.
        for (index, crossing) in self.map.pedestrian_crossings.iter().enumerate() {
            let Some(crossing) = crossing else { continue };
            for (i, &(sidewalk, entry)) in crossing.sidewalks.iter().enumerate() {
                let path = crossing.path_from(sidewalk);
                let station = path.station_at(p.pose.position.xy());
                let center = path.pose(station, 1.)?;
                if (center.position.z - p.pose.position.z).abs() > 0.8
                    || crate::network::walk::delta(center.position.xy(), p.pose.position.xy())
                        .length_squared()
                        > 1.5 * 1.5
                    || (center.yaw - p.pose.yaw).cos() < 0.
                {
                    continue;
                }
                let (landing, s) = crossing.sidewalks[1 - i];
                let route = if let Some(to) = destination {
                    let mut r = self.pedestrian_route(
                        SidewalkPosition {
                            sidewalk: landing,
                            s,
                        },
                        to,
                    )?;
                    r.legs.insert(
                        0,
                        WalkLeg {
                            from: SidewalkPosition { sidewalk, s: entry },
                            to_s: entry,
                            exit: WalkExit::Crosswalk(index),
                        },
                    );
                    Some(r)
                } else {
                    None
                };
                p.sidewalk_index = sidewalk;
                p.s_along_path = station;
                Self::install_walk(&mut p, route, Vec::new(), None);
                p.behavior = PedestrianBehaviorState::Crossing {
                    crosswalk_id: index as u32,
                    target: path.points.last().unwrap().xy(),
                };
                return Ok(p);
            }
        }
        Err(ego_transition_error("return to a sidewalk or crosswalk"))
    }

    pub(super) fn move_active_user(
        &self,
        mut state: EgoState,
        bikes: &mut [Vehicle],
        people: &mut [Pedestrian],
        dt: f64,
    ) -> Result<(EgoState, Vec<PoseSample>), CoreError> {
        let bike = bikes.iter_mut().find(|b| state.drives(b.id));
        let person = people.iter_mut().find(|p| state.drives(p.id));
        let (mut pose, mut speed, cycling, stopped) = if let Some(b) = &bike {
            (b.pose, b.speed, true, b.accident.is_some())
        } else if let Some(p) = &person {
            (p.pose, p.speed, false, p.accident.is_some())
        } else {
            return Err(ego_transition_error("unknown participant"));
        };
        let input = state.control;
        let previous = state.velocity;
        let locked = stopped || !self.contacts.ego_contacts.is_empty();
        let mut samples = vec![PoseSample { t: 0., pose }];
        let steps = (dt / 0.01).ceil() as usize;
        let h = dt / steps as f64;
        for i in 1..=steps {
            let old_speed = speed;
            let yaw_rate = if locked {
                speed = 0.;
                0.
            } else if cycling {
                // Short wheelbase, rolling resistance and limited cornering grip.
                let grip = self.effective_friction_at(pose.position);
                let accel = if input.brake > 0. {
                    -5.5 * input.brake * grip
                } else {
                    2.1 * input.throttle - 0.24 - 0.019 * speed * speed + 9.81 * pose.pitch.sin()
                };
                speed = (speed + accel * h).clamp(0., crate::entity::CYCLIST_MAX_SPEED);
                let limit = (3.2 * grip * 1.08 / speed.powi(2).max(0.01))
                    .atan()
                    .min(0.69);
                state.steering += (input.steer * limit - state.steering).clamp(-2.6 * h, 2.6 * h);
                speed * state.steering.tan() / 1.08
            } else {
                let policy = self.walking_policy();
                let pace = if input.brake > 0. {
                    0.
                } else if input.reverse {
                    -input.throttle * 1.05
                } else if input.throttle <= 0.5 {
                    2. * input.throttle * policy.walk_speed_mps
                } else {
                    policy.walk_speed_mps
                        + (2. * input.throttle - 1.)
                            * (policy.run_speed_mps - policy.walk_speed_mps)
                };
                speed += (pace - speed).clamp(-7. * h, 7. * h);
                input.steer * 2.5
            };
            let turn = yaw_rate * h;
            let travel = if locked {
                0.
            } else {
                old_speed.midpoint(speed) * h
            };
            let (sin, cos) = (pose.yaw + turn * 0.5).sin_cos();
            pose.position.x += travel * cos;
            pose.position.y += travel * sin;
            pose.yaw = normalize_angle(pose.yaw + turn);
            state.angular_velocity.z = yaw_rate;
            samples.push(PoseSample {
                t: i as f64 * h,
                pose,
            });
        }
        let mut sidewalk = self.sidewalk_at(pose);
        let mut lane = self.map.surface_near(pose.position);
        let mut lane_pose = lane
            .map(|(i, s)| self.network().sample_lane_pose(i, s))
            .transpose()?;
        state.on_sidewalk = sidewalk.is_some();
        if !locked {
            let ground = sidewalk.map(|(_, _, path)| path).or(lane_pose);
            if let Some(surface) = ground {
                pose.position.z = surface.position.z;
                pose.pitch = (surface.yaw - pose.yaw).cos() * surface.pitch;
            }
        }
        let first_z = samples[0].pose.position.z;
        for sample in &mut samples {
            sample.pose.position.z = first_z + (pose.position.z - first_z) * sample.t / dt;
        }
        *samples.last_mut().unwrap() = PoseSample { t: dt, pose };
        let (shape, height) = if let Some(b) = &bike {
            let (length, width, height) = b.dimensions(self.config);
            (Footprint::Rectangle { length, width }, height)
        } else {
            let p = person.as_ref().unwrap();
            (p.footprint(), p.height())
        };
        state.blocked = self.map.scenery.clip(
            &mut samples,
            shape,
            height,
            state.blocked,
            self.scenario.event_time,
        );
        if state.blocked.is_some() {
            speed = 0.;
            state.angular_velocity = Vec3::ZERO;
            pose = samples.last().unwrap().pose;
            sidewalk = self.sidewalk_at(pose);
            lane = self.map.surface_near(pose.position);
            lane_pose = lane
                .map(|(i, s)| self.network().sample_lane_pose(i, s))
                .transpose()?;
            state.on_sidewalk = sidewalk.is_some();
        }
        state.velocity = lane_velocity(pose, speed);
        if let Some(b) = bike {
            b.pose = pose;
            if let Some((i, s, center)) = sidewalk {
                b.ride_sidewalk(i, s, center);
            } else {
                if let Some(r) = &mut b.rider {
                    r.path = None;
                    r.align(lane_pose.unwrap_or(pose), pose);
                }
                if let Some((index, s)) = lane {
                    b.lane_index = index;
                    b.s_along_lane = s;
                }
            }
            b.speed = speed;
            if let Some(r) = &mut b.rider {
                r.snapshot.action = if speed > 0. {
                    riding::RidingAction::Riding
                } else {
                    riding::RidingAction::Waiting
                };
            }
            b.brake_light = input.brake > 0. || state.blocked.is_some();
            b.steering_angle = state.steering;
            b.realized_acceleration = Vec3::new(
                (state.velocity.x - previous.x) / dt,
                (state.velocity.y - previous.y) / dt,
                (state.velocity.z - previous.z) / dt,
            );
        }
        if let Some(p) = person {
            p.pose = pose;
            p.speed = speed;
            p.walk.motion = None;
            p.running = speed > 2.;
            p.sudden_cross = None;
            if let Some((index, s, _)) = sidewalk {
                p.sidewalk_index = index;
                p.s_along_path = s;
            }
            p.behavior = PedestrianBehaviorState::SidewalkWalk {
                waypoint_index: p.sidewalk_index,
            };
        }
        Ok((state, samples))
    }
}
