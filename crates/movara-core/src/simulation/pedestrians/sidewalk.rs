use super::*;
impl World {
    pub(super) fn advance_on_sidewalk(
        &self,
        person: &mut Pedestrian,
        dt: f64,
        group: &[usize],
    ) -> Result<(), CoreError> {
        use crate::simulation::WalkExit;
        if person.has_arrived() {
            return Ok(());
        }
        let sidewalk = &self.map.sidewalks[person.sidewalk_index];
        let s = person.s_along_path;
        let planned = person.walk.journey.as_ref().map(|route| route.current());
        if let Some(leg) = planned {
            debug_assert_eq!(leg.from.sidewalk, person.sidewalk_index);
            if person
                .walk
                .journey
                .as_ref()
                .is_some_and(|j| j.surface.is_some())
            {
                if self.advance_on_surface(person, dt)? {
                    person.s_along_path = leg.to_s;
                    self.finish_walk_leg(person, leg.exit)?;
                }
                return Ok(());
            }
            if leg.to_s != s {
                person.direction = (leg.to_s - s).signum();
            }
        }
        let dir = person.direction;
        let free = (person.speed - Pedestrian::GAIT_ACCEL * dt).max(person.preferred_pace());
        let pace = self.walk_speed(person, free, dt, group);
        let travel = pace * dt;
        let (stop, exit) = if let Some(leg) = planned {
            (leg.to_s, leg.exit)
        } else {
            // Decide once, early enough to steer towards the actual landing.
            if person
                .walk
                .next_crossing
                .is_some_and(|(_, at, _)| (at - s) * dir <= 1e-8)
            {
                person.walk.next_crossing = None;
            }
            if person.walk.next_crossing.is_none() {
                let candidate = self
                    .map
                    .pedestrian_crossings
                    .iter()
                    .enumerate()
                    .filter_map(|(id, c)| {
                        if person
                            .walk
                            .last_crossing
                            .is_some_and(|(last, _)| last as usize == id)
                        {
                            return None;
                        }
                        let station = c
                            .as_ref()?
                            .sidewalks
                            .iter()
                            .find(|&&(index, _)| index == person.sidewalk_index)?
                            .1;
                        let distance = (station - s) * dir;
                        (distance > 1e-8 && distance <= travel + 2.5)
                            .then_some((id, station, distance))
                    })
                    .min_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((id, station, _)) = candidate {
                    let remaining = if dir > 0. {
                        sidewalk.length() - station
                    } else {
                        station
                    };
                    let take = (remaining < 1. && sidewalk.exits[usize::from(dir > 0.)].is_empty())
                        || person
                            .walk
                            .roaming
                            .as_mut()
                            .is_none_or(|rng| rng.next_f64() < 0.5);
                    person.walk.next_crossing = Some((id, station, take));
                }
            }
            match person.walk.next_crossing {
                Some((id, at, true)) => (at, WalkExit::Crosswalk(id)),
                _ => (
                    if dir > 0. { sidewalk.length() } else { 0. },
                    WalkExit::Join,
                ),
            }
        };
        // Walkers from either side share the same departure point. Queue
        // behind the nearest arrival before either can occupy its approach.
        if let WalkExit::Crosswalk(id) = exit
            && self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative
            && let Some(crossing) = &self.map.pedestrian_crossings[id]
            && (stop - s).abs() <= 2. * Pedestrian::RADIUS + crossing.offset + 0.12 + travel
            && group.iter().any(|&i| {
                let other = &self.pedestrians.walkers[i];
                if other.id == person.id
                    || other.sidewalk_index != person.sidewalk_index
                    || other.walk.instruction == crate::simulation::PedestrianPace::Hold
                {
                    return false;
                }
                match other.behavior {
                    PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                        crosswalk_id as usize == id
                    }
                    PedestrianBehaviorState::SidewalkWalk { .. } => {
                        matches!(other.walk.next_crossing, Some((next, _, true)) if next == id)
                            && ((stop - other.s_along_path).abs(), other.id)
                                < ((stop - s).abs(), person.id)
                    }
                    _ => false,
                }
            })
        {
            person.speed = 0.;
            return Ok(());
        }
        let next = if dir > 0. {
            (s + travel).min(stop)
        } else {
            (s - travel).max(stop)
        };
        person.s_along_path = next;
        person.speed = ((next - s).abs() / dt).min(pace);
        if self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative {
            let entering = if let WalkExit::Crosswalk(id) = exit {
                Some(
                    self.map.pedestrian_crossings[id]
                        .as_ref()
                        .expect("connected crossing")
                        .entrance(person.sidewalk_index)?,
                )
            } else {
                None
            };
            self.steer_sidewalk(person, sidewalk, s, stop, entering, travel)?;
        } else {
            person.pose = sidewalk.walk_pose(next, dir)?;
        }
        if let Some((last, remaining)) = person.walk.last_crossing {
            let remaining = remaining - (next - s).abs();
            person.walk.last_crossing = (remaining > 0.).then_some((last, remaining));
        }
        if person.s_along_path != stop {
            return Ok(());
        }
        self.finish_walk_leg(person, exit)
    }

    pub(super) fn finish_walk_leg(
        &self,
        person: &mut Pedestrian,
        exit: crate::simulation::WalkExit,
    ) -> Result<(), CoreError> {
        use crate::simulation::WalkExit;
        let sidewalk = &self.map.sidewalks[person.sidewalk_index];
        let dir = person.direction;
        person.walk.next_crossing = None;
        person.walk.bypass = None;
        match exit {
            WalkExit::Destination => {
                // Reaching the graph station does not guarantee that the
                // final step has reached the actual point. The step budget
                // below keeps arrival pending until the remaining gap closes.
                if person
                    .walk
                    .journey
                    .as_ref()
                    .is_none_or(|j| j.surface.is_none())
                {
                    person.pose = sidewalk.walk_pose(person.s_along_path, dir)?;
                }
                person.speed = 0.;
                if let Some(route) = &mut person.walk.journey {
                    route.arrived = true;
                }
            }
            WalkExit::Crosswalk(id) => {
                person.pose = self.map.pedestrian_crossings[id]
                    .as_ref()
                    .expect("connected crossing")
                    .entrance(person.sidewalk_index)?;
                person.speed = 0.;
                person.walk.enter_delay_s = 0.2 + 0.5 * (1.45 - person.walk.pace);
                person.behavior = PedestrianBehaviorState::WaitingAtCrosswalk {
                    crosswalk_id: id as u32,
                };
            }
            WalkExit::Join => {
                let (index, out) = if let Some(route) = &mut person.walk.journey {
                    let start = route.advance().from;
                    (start.sidewalk, if start.s == 0. { 1. } else { -1. })
                } else {
                    let exits = &sidewalk.exits[usize::from(dir > 0.)];
                    if exits.is_empty() {
                        person.direction = -dir;
                        person.speed = 0.;
                        person.walk.turn_s = 1.2;
                        return Ok(());
                    }
                    let choice = person.id.wrapping_add(person.walk.branch) % exits.len() as u64;
                    if exits.len() > 1 {
                        person.walk.branch = person.walk.branch.wrapping_add(1);
                    }
                    exits[choice as usize]
                };
                person.sidewalk_index = index;
                person.direction = out;
                person.s_along_path = if out > 0. {
                    0.
                } else {
                    self.map.sidewalks[index].length()
                };
                person.behavior = PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: index,
                };
            }
        }
        Ok(())
    }

    /// Keep shared corners clear for walkers leaving a crossing, then serve the
    /// adjacent queue in physical order. The normal swept-body check still applies.
    pub(super) fn curb_reserved(
        &self,
        walker: &Pedestrian,
        other: &Pedestrian,
        id: u32,
        curb: Pose3,
    ) -> bool {
        let diameter = 2. * Pedestrian::RADIUS;
        let other_id = match other.behavior {
            PedestrianBehaviorState::Crossing { crosswalk_id, .. } => crosswalk_id,
            PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } if crosswalk_id == id => {
                id
            }
            _ => return false,
        };
        if other_id == id && other.sidewalk_index == walker.sidewalk_index {
            let p = walker.pose.position;
            let q = other.pose.position;
            let (sin, cos) = curb.yaw.sin_cos();
            let ahead = (q.x - p.x) * cos + (q.y - p.y) * sin;
            return ahead > 0. && (q.x - curb.position.x).hypot(q.y - curb.position.y) < diameter;
        }
        let route = self.map.pedestrian_crossings[other_id as usize]
            .as_ref()
            .expect("connected crossing");
        let forward = route.sidewalks[0].0 == other.sidewalk_index;
        let path = route.path_from(other.sidewalk_index);
        if route.sidewalks[usize::from(forward)].0 != walker.sidewalk_index
            || path.length() - other.s_along_path > 3.0
        {
            return false;
        }
        let landing = path.points.last().unwrap();
        // An oncoming walker may be passing a stopped car on the
        // departure side of this crossing. Leave their actual path clear.
        if other_id == id {
            let q = other.pose.position;
            let (sin, cos) = curb.yaw.sin_cos();
            let lateral = (q.x - curb.position.x) * sin - (q.y - curb.position.y) * cos;
            return lateral.abs() < diameter && other.walk.crossing_shift.abs() > 0.08;
        }
        (curb.position.x - landing.x).hypot(curb.position.y - landing.y) < diameter
    }

    // A passer-by must leave room for a waiting walker's first step. On
    // an oblique sidewalk it can be sideways, into the approaching queue.
    pub(super) fn blocks_departure(
        &self,
        walker: &Pedestrian,
        from: &Pedestrian,
        other: &Pedestrian,
    ) -> bool {
        if walker.sidewalk_index != other.sidewalk_index
            || !matches!(from.behavior, PedestrianBehaviorState::SidewalkWalk { .. })
            || are_vertically_separated(
                walker.pose.position.z,
                walker.height(),
                other.pose.position.z,
                other.height(),
            )
        {
            return false;
        }
        let (crosswalk_id, progress) = match other.behavior {
            PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => (crosswalk_id, 0.),
            PedestrianBehaviorState::Crossing { crosswalk_id, .. }
                if other.s_along_path < 2. * Pedestrian::RADIUS =>
            {
                (crosswalk_id, other.s_along_path)
            }
            _ => return false,
        };
        let crossing = self.map.pedestrian_crossings[crosswalk_id as usize]
            .as_ref()
            .expect("connected crossing");
        // An arriving walker may initially occupy this space at a narrow
        // crossing. Keep the exit clear before serving its opposite queue.
        let side = usize::from(crossing.sidewalks[1].0 == walker.sidewalk_index);
        if (crossing.sidewalks[side].1 - from.s_along_path) * walker.direction <= 0. {
            return false;
        }
        crossing.path_from(other.sidewalk_index).enters_departure(
            other.pose.position,
            progress,
            from.pose.position,
            walker.pose.position,
        )
    }
}
