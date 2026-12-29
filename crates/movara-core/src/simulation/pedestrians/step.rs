use super::*;

// A rider turning around on a shared path must have room to finish
// pivoting. Checking only the current rectangle lets a walker step
// behind the saddle and pin the rider halfway through the turn.
fn enters_pivot(from: Pose3, to: Pose3, rider: Pose3) -> bool {
    let p = rider.position;
    let q = to.position;
    if (q.x - p.x).abs() > 1.5 || (q.y - p.y).abs() > 1.5 {
        return false;
    }
    let radius = rider_pivot_radius();
    let distance = |a: Vec3| (a.x - p.x).hypot(a.y - p.y);
    let end = distance(q);
    // A walker already inside the envelope can still clear it.
    end < radius
        && end < distance(from.position)
        && !are_vertically_separated(q.z, Pedestrian::HEIGHT, p.z, crate::entity::CYCLIST_HEIGHT)
}

/// Speed for the next complete stride, leaving enough room to reach
/// the terminal pace. Count the stride itself in the braking distance.
fn approach_pace(distance: f64, terminal: f64, dt: f64) -> f64 {
    const BRAKING: f64 = 2.2;
    let dv = 0.5 * dt * BRAKING;
    (terminal * terminal + 2. * BRAKING * distance.max(0.) + dv * dv).sqrt() - dv
}

fn pivot_step(from: Pose3, rider: Pose3, heading: f64, step: f64) -> Option<Vec3> {
    // Use the path tangent, not the bearing to the endpoint. At a seam
    // that endpoint may be exactly behind the bicycle's front wheel.
    let (sin, cos) = heading.sin_cos();
    let p = from.position;
    // A rider may brake while a walker is already level with the saddle.
    // Past that point the tangent to a *circle* cuts through the long
    // side of the bike. Follow the actual side and ease away instead.
    let (s, c) = rider.yaw.sin_cos();
    let dx = p.x - rider.position.x;
    let dy = p.y - rider.position.y;
    let along = dx * c + dy * s;
    let across = dy * c - dx * s;
    let forward = cos * c + sin * s;
    let clearance = crate::entity::CYCLIST_WIDTH * 0.5 + Pedestrian::RADIUS;
    if forward.abs() > 0.5
        && along * forward >= 0.
        // Keep clearing the wheel until the whole body is behind it.
        // Moving tangent to the pivot circle any earlier can sweep the
        // walker's inside shoulder back through the rear corner.
        && along.abs() < crate::entity::CYCLIST_LENGTH * 0.5 + Pedestrian::RADIUS
        && (clearance - 1e-6..clearance + 0.12).contains(&across.abs())
    {
        let travel = step * forward.signum() * 0.95;
        let out = step * across.signum() * 0.3;
        return Some(Vec3::new(
            p.x + travel * c - out * s,
            p.y + travel * s + out * c,
            p.z,
        ));
    }
    let goal = Vec3::new(p.x + step * cos, p.y + step * sin, p.z);
    avoidance::curb_step(p, goal, rider.position)
}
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
                .any(|i| user.overlaps_vehicle(pose, near.road_user_at(self, i), self.config))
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
            if self.ego.drives(pedestrian.id) || pedestrian.accident.is_some() {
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
                        .cloned()
                        .chain(self.path_riders())
                        .collect();
                    self.advance_sudden_cross(pedestrian, &others, dt)?;
                }
                PedestrianBehaviorState::SidewalkWalk { .. } => {
                    if let Some(target) = pedestrian.alighting_target() {
                        pedestrian.leave_door(target, dt);
                    } else if pedestrian.at_pickup_gate() {
                        self.approach_pickup(pedestrian, dt);
                    } else if pedestrian.walk.turn_s > 0.0 {
                        pedestrian.walk.turn_s = (pedestrian.walk.turn_s - dt).max(0.0);
                        let goal = sidewalk
                            .pose(pedestrian.s_along_path, pedestrian.direction)?
                            .yaw;
                        pedestrian.pose.yaw = turn_toward(pedestrian.pose.yaw, goal, dt);
                        pedestrian.speed = 0.0;
                        continue;
                    } else {
                        self.advance_on_sidewalk(pedestrian, dt, group, near)?;
                    }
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
                        let space = (sidewalk.half_width_at(pedestrian.s_along_path)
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
                    // Someone avoiding a bicycle may land on the departure
                    // side of the crossing. After yielding, a walker at
                    // the curb can start beside them. Keep their lateral
                    // position within the paint and feed it into the usual
                    // swept-body and stride tests on the next step.
                    let mut shift = 0.;
                    if !yield_curb
                        && pedestrian.pose.position != curb.position
                        && self.pedestrian_model()
                            == crate::simulation::PedestrianModel::MovaraNative
                        && crossing.offset >= Pedestrian::RADIUS + 0.03
                    {
                        let p = pedestrian.pose.position;
                        let dx = p.x - curb.position.x;
                        let dy = p.y - curb.position.y;
                        let across = dy * cos - dx * sin;
                        if (dx * cos + dy * sin).abs() < 0.08
                            && (p.z - curb.position.z).abs() < 0.05
                            && across.abs() <= Pedestrian::RADIUS
                            && (across - crossing.offset).abs() + Pedestrian::RADIUS + 0.03
                                <= crossing.half_width
                            && moved.iter().chain(pending.iter()).any(|other| {
                                matches!(
                                    other.behavior,
                                    PedestrianBehaviorState::SidewalkWalk { .. }
                                ) && pedestrian.overlaps_user(curb, other)
                            })
                        {
                            shift = across;
                            curb.position = p;
                        }
                    }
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
                        pedestrian.walk.crossing_shift = shift;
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
                    let escaping = self.crossing_threat(pedestrian);
                    pedestrian.running = escaping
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
                    // A running passenger needs a couple of metres to
                    // slow down for the turn onto the opposite footway.
                    // Do not shorten the stride while evading a vehicle.
                    let pace = self.walk_speed(pedestrian, free, dt, group);
                    let pace = if self.pedestrian_model()
                        == crate::simulation::PedestrianModel::MovaraNative
                        && !escaping
                    {
                        let remaining = end - start;
                        let mut terminal = 0.1;
                        if remaining < 5.
                            && let Some(leg) = pedestrian
                                .walk
                                .journey
                                .as_ref()
                                .and_then(|j| j.after_landing())
                            && (leg.to_s - leg.from.s).abs() > 1.
                        {
                            let out = &self.map.sidewalks[leg.from.sidewalk];
                            let tangent =
                                out.pose(leg.from.s, (leg.to_s - leg.from.s).signum())?.yaw;
                            if normalize_angle(tangent - crossing.heading(from_start, false)).abs()
                                < 0.52
                            {
                                terminal = pedestrian.preferred_pace();
                            }
                        }
                        let pace = pace.min(approach_pace(remaining, terminal, dt));
                        // Distribute a fractional last stride over the
                        // approach to a through landing. Otherwise the
                        // final tick can almost stop a through walker.
                        if terminal > 0.1 && pace > 0. && remaining < 10. * pace * dt {
                            let ticks = (remaining / (pace * dt) - 1e-8).ceil().max(1.);
                            remaining / (ticks * dt)
                        } else {
                            pace
                        }
                    } else {
                        pace
                    };
                    let (forward, side) =
                        self.crossing_velocity(pedestrian, crossing, pace, dt, near)?;
                    let shift = pedestrian.walk.crossing_shift;
                    // At a single-file entrance we wait beside the landing
                    // so the opposite stream can leave. Traverse that last
                    // step to the paint before advancing along the crossing.
                    // Otherwise the station reaches the far kerb while the
                    // pedestrian is physically still in the cycle lane.
                    let joining = if start == 0. && crossing.offset < Pedestrian::RADIUS + 0.03 {
                        let goal = avoidance::shifted(path, 0., shift)?.position;
                        let from = pedestrian.pose.position;
                        (goal.x - from.x).hypot(goal.y - from.y)
                    } else {
                        0.
                    };
                    let (travel, side) = if joining > 1e-7 {
                        (0., 0.)
                    } else {
                        ((forward * dt).min(end - start), side)
                    };
                    let pose_at =
                        |s, fraction| avoidance::shifted(path, s, shift + side * dt * fraction);
                    let samples = (travel / 0.2).ceil().max(1.0) as usize;
                    let mut progress = start;
                    let mut fraction = 0.;
                    for step in 1..=samples {
                        let next = if step == samples && end - start - travel < 1e-9 {
                            end
                        } else if step == samples {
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
                    pedestrian.speed = ((progress - start + joining * fraction) / dt)
                        .hypot(side * fraction)
                        .min(pace);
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
                        // The marked path already delivered us to this
                        // node. Preserve the actual offset on landing and
                        // continue straight onto the adjoining guide. A
                        // lateral walk back to the graph station would
                        // cross the path of the opposite departure queue.
                        if let Some(leg) = pedestrian.walk.journey.as_ref().map(|j| j.current())
                            && (leg.from.s - leg.to_s).abs() < 1e-6
                            && matches!(leg.exit, crate::simulation::WalkExit::Join)
                        {
                            self.finish_walk_leg(pedestrian, leg.exit)?;
                        }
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
                ) && !previous.in_curb_transfer()
                    && matches!(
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
                                || q.in_curb_transfer()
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
                // At a strip end the usual lookahead may fall outside
                // the surface. If the step would enter a stopped bicycle's
                // turning envelope, slide along it on the current strip.
                // The same swept-body checks below still apply.
                if passing
                    && let Some(other) = near.people[count..].iter().find(|q| {
                        q.speed < 0.2
                            && q.sidewalk_index == previous.sidewalk_index
                            && matches!(q.behavior, PedestrianBehaviorState::SidewalkRide { .. })
                            && (enters_pivot(previous.pose, pedestrian.pose, q.pose)
                                || pedestrian.overlaps_user(pedestrian.pose, q))
                    })
                    && let Some(probe) = pivot_step(
                        previous.pose,
                        other.pose,
                        sidewalk
                            .pose(previous.s_along_path, previous.direction)?
                            .yaw,
                        dt * previous.preferred_pace(),
                    )
                {
                    let surface = &self.map.network.view.road_surfaces[area];
                    if surface.ground(probe.xy()).is_some()
                        && surface.clear_step(previous.pose.position.xy(), probe.xy())
                    {
                        pedestrian.pose.position = probe;
                        pedestrian.s_along_path = sidewalk.station_at(probe.xy());
                    }
                }
            }
            if previous.sudden_cross.is_none() {
                let mut destination = pedestrian.pose;
                let from = previous.pose.position;
                let to = destination.position;
                let delta = (to.x - from.x).hypot(to.y - from.y).hypot(to.z - from.z);
                let mut budget = pedestrian
                    .speed
                    .max(previous.speed)
                    .max(pedestrian.preferred_pace())
                    * dt;
                if self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative {
                    // The last step from a guide to the actual curb can be
                    // sideways. Limit it just like an ordinary stride.
                    budget = budget.min((previous.speed + Pedestrian::GAIT_ACCEL * dt) * dt);
                    if matches!(
                        pedestrian.behavior,
                        PedestrianBehaviorState::WaitingAtCrosswalk { .. }
                    ) {
                        budget = budget.min(approach_pace(delta, 0.1, dt) * dt);
                    }
                }
                if delta > budget {
                    destination.position = blend_point(from, to, budget / delta);
                    // The physical pose may still be catching up to the path station.
                    if !previous.at_pickup_gate()
                        && let Some(route) = &mut pedestrian.walk.journey
                    {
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
                || near.people[count..].iter().any(|other| {
                    pedestrian.overlaps_user(pedestrian.pose, other)
                        || (other.speed < 0.2
                            && other.sidewalk_index == pedestrian.sidewalk_index
                            && matches!(
                                other.behavior,
                                PedestrianBehaviorState::SidewalkRide { .. }
                            )
                            && enters_pivot(previous.pose, pedestrian.pose, other.pose))
                })
                || group
                    .iter()
                    .copied()
                    .filter(|&j| j != i)
                    .any(|j| self.blocks_departure(pedestrian, &previous, other_at(j)));
            if blocked
                // A passing correction or last step off a zebra can leave
                // the planned chord. Check the actual stride as well.
                || (displacement > 0.
                    && self.map.scenery.walk_blocked(from, to, Pedestrian::RADIUS, Pedestrian::HEIGHT)
                    && !self.map.scenery.walk_blocked(from, from, Pedestrian::RADIUS, Pedestrian::HEIGHT))
                || (previous.sudden_cross.is_none()
                    && blocked_by_body(pedestrian, pedestrian.pose)
                    && !blocked_by_body(&previous, previous.pose))
            {
                // A vetoed step still leaves room to turn in place.
                // At a tight meeting the tangent may take several
                // frames to face; rewinding yaw traps both people.
                let yaw = pedestrian.pose.yaw;
                *pedestrian = previous;
                if matches!(
                    pedestrian.behavior,
                    PedestrianBehaviorState::SidewalkWalk { .. }
                ) && self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative
                {
                    pedestrian.pose.yaw = yaw;
                }
                pedestrian.speed = 0.0;
            } else {
                max_displacement = max_displacement.max(displacement);
                if pedestrian.sidewalk_index != previous.sidewalk_index {
                    groups.entry(pedestrian.sidewalk_index).or_default().push(i);
                }
            }
            if pedestrian.sidewalk_index >= self.network().view.sidewalks.len()
                && pedestrian.sidewalk_index == self.pedestrians.walkers[i].sidewalk_index
                && pedestrian.walk.turn_s <= 0.
                && (pedestrian.pose.position.x - from.x).hypot(pedestrian.pose.position.y - from.y)
                    < 0.05 * dt
            {
                pedestrian.walk.blocked_s += dt;
            } else {
                pedestrian.walk.blocked_s = 0.;
            }
        }
        Ok(pedestrians)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RoadNetwork, WorldConfig, parse_xodr, simulation::PedestrianPace};

    #[test]
    fn a_walker_waits_for_the_bicycle_but_can_leave_its_sweep() {
        let p = |x: f64, z: f64| Pose3 {
            position: Vec3 { x, y: 0., z },
            ..Default::default()
        };
        let center = p(0., 0.);
        assert!(enters_pivot(p(1.43, 0.), p(1.31, 0.), center));
        assert!(!enters_pivot(p(1.2, 0.), p(1.23, 0.), center));
        assert!(!enters_pivot(p(1.43, 0.), p(1.31, 0.), p(0., 4.)));
    }

    #[test]
    fn at_a_path_seam_a_walker_can_clear_the_front_wheel() {
        let from = Pose3 {
            position: Vec3::new(-0.84, -0.80, 0.),
            ..Default::default()
        };
        let rider = Pose3::default();
        let p = pivot_step(from, rider, 0., 0.061).unwrap();
        assert!(p.y < from.position.y && p.x > from.position.x);
        assert!(!enters_pivot(
            from,
            Pose3 {
                position: p,
                ..from
            },
            rider
        ));
    }

    #[test]
    fn after_passing_the_saddle_a_walker_can_clear_the_rear_wheel() {
        let clearance = crate::entity::CYCLIST_WIDTH / 2. + Pedestrian::RADIUS;
        for (side, along) in [-1., 1.].into_iter().flat_map(|side| {
            [-0.33, -crate::entity::CYCLIST_LENGTH * 0.5 - 0.03].map(|x| (side, x))
        }) {
            let rider = Pose3::default();
            let from = Pose3 {
                position: Vec3::new(along, side * (clearance + 1e-4), 0.),
                ..Default::default()
            };
            let p = pivot_step(from, rider, std::f64::consts::PI, 0.067).unwrap();
            assert!(p.x < from.position.x && p.y.abs() >= clearance);
            assert!(!enters_pivot(
                from,
                Pose3 {
                    position: p,
                    ..from
                },
                rider
            ));
        }
    }

    #[test]
    fn a_walker_can_depart_beside_an_occupied_curb_without_touching() {
        let source = parse_xodr(include_str!("../../../tests/data/plaza_crossing.xodr")).unwrap();
        let net = RoadNetwork::from_xodr(&source, 2.).unwrap();
        let mut world = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(2),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            21,
        )
        .unwrap();
        let crossing = world.map.pedestrian_crossings[0].as_ref().unwrap();
        let (index, s) = crossing.sidewalks[1];
        let pose = crossing.entrance(index).unwrap();
        // A bicycle made the previous pedestrian land on the wrong
        // side of the strip. The next walker is already safely beside them.
        for (j, p) in world.pedestrians.walkers.iter_mut().enumerate() {
            p.pose = pose;
            p.pose.position.x += if j == 0 { 0.195 } else { -0.514 };
            p.sidewalk_index = index;
            p.s_along_path = s;
            p.speed = 0.;
            if j == 0 {
                p.behavior = PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id: 0 };
                p.walk.enter_delay_s = 0.;
            } else {
                p.walk.instruction = PedestrianPace::Hold;
                p.behavior = PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: index,
                };
            }
        }
        let mut last = world.pedestrians()[0].pose.position;
        for _ in 0..220 {
            world.step(0.05).unwrap();
            let [p, q] = world.pedestrians() else {
                panic!("two walkers")
            };
            assert!(!p.overlaps_user(p.pose, q));
            let a = p.pose.position;
            assert!((a.x - last.x).hypot(a.y - last.y) < 0.22);
            if a.y.abs() < 3.5 {
                assert!((a.x - 40.).abs() <= 1.15);
            }
            last = a;
        }
        assert!(last.y < -3.5, "{last:?}");
    }
}
