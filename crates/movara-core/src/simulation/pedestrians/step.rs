use super::*;
impl World {
    pub(in crate::simulation) fn move_walkers(
        &self,
        signals: &JunctionSignalController,
        dt: f64,
        near: &Neighborhood,
    ) -> Result<Vec<Pedestrian>, CoreError> {
        let blocked_by_body = |user: &Pedestrian, pose: Pose3| {
            near.vehicles
                .within(pose.position, near.radius + Pedestrian::RADIUS)
                .any(|i| user.overlaps_vehicle(pose, self.road_user_at(i), self.config))
                || self.environment.hazards.iter().any(|h| {
                    h.kind.is_blocking() && h.overlaps(pose, user.footprint(), user.height())
                })
        };
        let mut pedestrians = self.pedestrians.walkers.clone();
        let mut groups = std::collections::BTreeMap::<usize, Vec<usize>>::new();
        for (i, p) in pedestrians.iter().enumerate() {
            groups.entry(p.sidewalk_index).or_default().push(i);
        }
        let mut max_displacement = 0_f64;
        let count = pedestrians.len();
        // Compute preferences against step-start positions. Reserve accepted
        // footfalls in stable actor order, including actors about to leave a crossing.
        for i in 0..pedestrians.len() {
            let (moved, rest) = pedestrians.split_at_mut(i);
            let (pedestrian, pending) = rest.split_first_mut().unwrap();
            if pedestrian.accident.is_some() {
                continue;
            }
            if pedestrian.walk.instruction == crate::simulation::PedestrianPace::Hold
                && pedestrian.sudden_cross.is_none()
            {
                pedestrian.speed = 0.;
                continue;
            }
            if matches!(
                pedestrian.behavior,
                PedestrianBehaviorState::SidewalkWalk { .. }
                    | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
            ) && !self.walk_ready(pedestrian)?
            {
                pedestrian.speed = 0.;
                continue;
            }
            let previous = pedestrian.clone();
            let group = groups
                .get(&pedestrian.sidewalk_index)
                .map_or(&[][..], Vec::as_slice);
            let sidewalk = &self.map.sidewalks[pedestrian.sidewalk_index];
            match pedestrian.behavior {
                PedestrianBehaviorState::SuddenCross { .. } => {
                    let others: Vec<_> = self
                        .pedestrians
                        .walkers
                        .iter()
                        .chain(&self.pedestrians.sidewalk_cyclists)
                        .cloned()
                        .collect();
                    self.advance_sudden_cross(pedestrian, &others, dt)?;
                }
                PedestrianBehaviorState::SidewalkWalk { .. } => {
                    if pedestrian.walk.turn_s > 0.0 {
                        pedestrian.walk.turn_s = (pedestrian.walk.turn_s - dt).max(0.0);
                        let goal = sidewalk
                            .pose(pedestrian.s_along_path, pedestrian.direction)?
                            .yaw;
                        pedestrian.pose.yaw = turn_toward(pedestrian.pose.yaw, goal, dt);
                        pedestrian.speed = 0.0;
                        continue;
                    }
                    self.advance_on_sidewalk(pedestrian, dt, group)?;
                }
                PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                    let crossing = self.map.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    // Stand on the right of the crossing entrance. Even at a
                    // single-file crossing leave the opposite landing free.
                    let yaw = crossing.heading(from_start, true);
                    let mut curb = crossing.entrance(pedestrian.sidewalk_index)?;
                    if crossing.offset < Pedestrian::RADIUS + 0.03 {
                        let tangent = sidewalk.pose(pedestrian.s_along_path, 1.)?.yaw;
                        let station = (pedestrian.s_along_path + 0.80 * (yaw - tangent).sin())
                            .clamp(0., sidewalk.length());
                        curb = sidewalk.pose(station, 1.)?;
                        curb.yaw = yaw;
                    }
                    let (sin, cos) = yaw.sin_cos();
                    let yield_curb = moved
                        .iter()
                        .chain(pending.iter())
                        .any(|other| self.curb_reserved(pedestrian, other, crosswalk_id, curb));
                    if yield_curb {
                        let space = (0.5
                            * self.map.network.view.sidewalk_widths[pedestrian.sidewalk_index]
                            - Pedestrian::RADIUS)
                            .max(0.);
                        curb.position.x -= cos * space;
                        curb.position.y -= sin * space;
                    }
                    if pedestrian.walk.enter_delay_s > 0.0
                        && crossing.color(signals) == SignalColor::Green
                    {
                        pedestrian.walk.enter_delay_s =
                            (pedestrian.walk.enter_delay_s - dt).max(0.0);
                    }
                    let entry_blocked = |other: &Pedestrian| {
                        if !matches!(other.behavior, PedestrianBehaviorState::Crossing { crosswalk_id:id, .. } if id==crosswalk_id)
                        {
                            return false;
                        }
                        if pedestrian.sidewalk_index == other.sidewalk_index {
                            other.s_along_path < 1.05
                        } else {
                            crossing.offset < Pedestrian::RADIUS + 0.03
                        }
                    };
                    let unsignalized = crossing.junction_id.is_none()
                        && signals.group_override(crossing.group).is_none();
                    if pedestrian.pose.position != curb.position
                        || normalize_angle(pedestrian.pose.yaw - yaw).abs() > 1e-6
                    {
                        pedestrian.pose = curb;
                    } else if yield_curb
                        || pedestrian.walk.enter_delay_s > 0.0
                        || crossing.color(signals) != SignalColor::Green
                        || !self.crosswalk_clear(crosswalk_id, near)
                        || (unsignalized && !self.accepts_gap(pedestrian, crossing, near))
                        || moved.iter().chain(pending.iter()).any(entry_blocked)
                    {
                        continue;
                    } else {
                        let target = crossing
                            .path_from(pedestrian.sidewalk_index)
                            .points
                            .last()
                            .expect("crossing has endpoints")
                            .xy();
                        pedestrian.s_along_path = 0.0;
                        pedestrian.walk.crossing_shift = 0.;
                        pedestrian.walk.crossing_side_mps = 0.;
                        pedestrian.behavior = PedestrianBehaviorState::Crossing {
                            crosswalk_id,
                            target,
                        };
                    }
                }
                PedestrianBehaviorState::Crossing { crosswalk_id, .. } => {
                    let crossing = self.map.pedestrian_crossings[crosswalk_id as usize]
                        .as_ref()
                        .expect("pedestrian crosses only connected routes");
                    let from_start = crossing.sidewalks[0].0 == pedestrian.sidewalk_index;
                    let path = crossing.path_from(pedestrian.sidewalk_index);
                    let end = path.length();
                    let start = pedestrian.s_along_path;

                    // Stable per-person propensity, independent of step size and iteration order.
                    let policy = self.config.walking_policy;
                    let hurried = DeterministicRng::from_seed_and_entity(
                        self.traffic.dawdle_seed ^ 0x6875727279,
                        pedestrian.id,
                    )
                    .next_f64()
                        < policy.hurry_fraction;
                    pedestrian.running = self.crossing_threat(pedestrian)
                        || (hurried
                            && (pedestrian.running
                                || crossing.color(signals) != SignalColor::Green
                                || crossing.green_expiring(
                                    signals,
                                    end - start,
                                    pedestrian.preferred_pace(),
                                )));
                    let run = match pedestrian.walk.instruction {
                        crate::simulation::PedestrianPace::Run => true,
                        crate::simulation::PedestrianPace::Walk => false,
                        _ => pedestrian.running,
                    };
                    let free = if pedestrian.walk.instruction
                        != crate::simulation::PedestrianPace::Auto
                    {
                        pedestrian.preferred_pace()
                    } else if run {
                        (pedestrian.speed.max(pedestrian.walk.pace) + Pedestrian::GAIT_ACCEL * dt)
                            .min(policy.run_speed_mps)
                    } else {
                        (pedestrian.speed - Pedestrian::GAIT_ACCEL * dt).max(pedestrian.walk.pace)
                    };
                    let pace = self.walk_speed(pedestrian, free, dt, group);
                    let (forward, side) =
                        self.crossing_velocity(pedestrian, crossing, pace, dt, near)?;
                    let travel = (forward * dt).min(end - start);
                    let shift = pedestrian.walk.crossing_shift;
                    let pose_at =
                        |s, fraction| avoidance::shifted(path, s, shift + side * dt * fraction);
                    let samples = (travel / 0.2).ceil().max(1.0) as usize;
                    let mut progress = start;
                    let mut fraction = 0.;
                    for step in 1..=samples {
                        let next = if step == samples {
                            (start + travel).min(end)
                        } else {
                            start + travel * (step as f64 / samples as f64)
                        };
                        let f = step as f64 / samples as f64;
                        if blocked_by_body(pedestrian, pose_at(next, f)?) {
                            break;
                        }
                        progress = next;
                        fraction = f;
                    }
                    pedestrian.walk.crossing_shift = shift + side * dt * fraction;
                    pedestrian.walk.crossing_side_mps = side * fraction;
                    pedestrian.speed = ((progress - start) / dt).hypot(side * fraction).min(pace);
                    if progress == end {
                        let (index, station) = crossing.sidewalks[usize::from(from_start)];
                        let sidewalk = &self.map.sidewalks[index];
                        pedestrian.running = false;
                        if let Some(route) = &mut pedestrian.walk.journey {
                            let next = route.advance();
                            debug_assert_eq!(next.from.sidewalk, index);
                        }
                        pedestrian.walk.last_crossing = Some((crosswalk_id, 8.0));
                        pedestrian.sidewalk_index = index;
                        pedestrian.pose = pose_at(end, fraction)?;
                        let landed_off_axis = pedestrian.walk.crossing_shift.abs() > 0.08;
                        pedestrian.walk.crossing_shift = 0.;
                        pedestrian.walk.crossing_side_mps = 0.;
                        let tangent = sidewalk.pose(station, 1.0)?.yaw;
                        let heading = crossing.heading(from_start, false);
                        let along = (heading - tangent).sin();
                        pedestrian.s_along_path = if landed_off_axis {
                            sidewalk.station_at(pedestrian.pose.position.xy())
                        } else {
                            (station + crossing.offset * along).clamp(0.0, sidewalk.length())
                        };
                        pedestrian.direction = if station < 0.8 {
                            1.0
                        } else if sidewalk.length() - station < 0.8 {
                            -1.0
                        } else {
                            along.signum()
                        };
                        pedestrian.behavior = PedestrianBehaviorState::SidewalkWalk {
                            waypoint_index: index,
                        };
                    } else {
                        pedestrian.s_along_path = progress;
                        pedestrian.pose = pose_at(progress, fraction)?;
                        if pedestrian.speed > 0.05 {
                            pedestrian.pose.yaw += side.atan2(forward);
                        }
                    }
                }
                PedestrianBehaviorState::SidewalkRide { .. } => {
                    unreachable!("invalid OpenDRIVE pedestrian state")
                }
            }
            let other_at = |j: usize| {
                if j < i {
                    &moved[j]
                } else {
                    &pending[j - i - 1]
                }
            };
            // A waiting walker can graze a neighbour on the last step
            // to the curb. A passer-by can also block someone arriving
            // from another strip. Slide along the tangent in both cases.
            if previous.sudden_cross.is_none()
                && self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative
                && previous.sidewalk_index == pedestrian.sidewalk_index
                && let Some(area) = sidewalk.surface
            {
                let waiting = matches!(
                    previous.behavior,
                    PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                );
                let passing = matches!(
                    previous.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                ) && matches!(
                    pedestrian.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                );
                if (waiting || passing)
                    && previous.pose.position != pedestrian.pose.position
                    && let Some(other) = near
                        .walkers
                        .within(
                            previous.pose.position,
                            max_displacement + 4. * Pedestrian::RADIUS,
                        )
                        .filter(|&j| j != i && j < count)
                        .filter(|&j| {
                            let q = other_at(j);
                            (waiting
                                || matches!(q.behavior, PedestrianBehaviorState::Crossing { .. }))
                                && swept_walk_overlap(previous.pose, pedestrian.pose, q.pose)
                        })
                        .min()
                        .map(other_at)
                    && let Some(probe) = avoidance::curb_step(
                        previous.pose.position,
                        pedestrian.pose.position,
                        other.pose.position,
                    )
                {
                    let surface = &self.map.network.view.road_surfaces[area];
                    if surface.ground(probe.xy()).is_some()
                        && surface.clear_step(previous.pose.position.xy(), probe.xy())
                    {
                        pedestrian.pose.position = probe;
                        if passing {
                            pedestrian.s_along_path = sidewalk.station_at(probe.xy());
                        }
                    }
                }
            }
            if previous.sudden_cross.is_none() {
                let mut destination = pedestrian.pose;
                let from = previous.pose.position;
                let to = destination.position;
                let delta = (to.x - from.x).hypot(to.y - from.y).hypot(to.z - from.z);
                let budget = pedestrian
                    .speed
                    .max(previous.speed)
                    .max(pedestrian.preferred_pace())
                    * dt;
                if delta > budget {
                    destination.position = blend_point(from, to, budget / delta);
                    // The physical pose may still be catching up to the path station.
                    if let Some(route) = &mut pedestrian.walk.journey {
                        route.arrived = false;
                    }
                }
                destination.yaw = turn_toward(previous.pose.yaw, destination.yaw, dt);
                pedestrian.pose = destination;
            }
            // The index contains original poses. Expand the swept query by
            // the largest accepted displacement so it includes moved walkers
            // even across a strip boundary or on a long integration step.
            let from = previous.pose.position;
            let to = pedestrian.pose.position;
            let displacement = (to.x - from.x).abs().max((to.y - from.y).abs());
            let reach = displacement + max_displacement + 2. * Pedestrian::RADIUS;
            let blocked = near
                .walkers
                .within(from, reach)
                .filter(|&j| j != i && j < count)
                .any(|j| swept_walk_overlap(previous.pose, pedestrian.pose, other_at(j).pose))
                || self
                    .pedestrians
                    .sidewalk_cyclists
                    .iter()
                    .any(|other| pedestrian.overlaps_user(pedestrian.pose, other))
                || group
                    .iter()
                    .copied()
                    .filter(|&j| j != i)
                    .any(|j| self.blocks_departure(pedestrian, &previous, other_at(j)));
            if blocked
                || (previous.sudden_cross.is_none()
                    && blocked_by_body(pedestrian, pedestrian.pose)
                    && !blocked_by_body(&previous, previous.pose))
            {
                *pedestrian = previous;
                pedestrian.speed = 0.0;
            } else {
                max_displacement = max_displacement.max(displacement);
                if pedestrian.sidewalk_index != previous.sidewalk_index {
                    groups.entry(pedestrian.sidewalk_index).or_default().push(i);
                }
            }
        }
        Ok(pedestrians)
    }
}
