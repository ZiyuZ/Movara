use super::*;
impl Pedestrian {
    fn departure(&self) -> Option<(usize, usize, f64)> {
        if let Some(journey) = &self.walk.journey {
            return journey.departure();
        }
        let (id, at, true) = self.walk.next_crossing? else {
            return None;
        };
        Some((id, self.sidewalk_index, at))
    }
}

impl World {
    // A stopped bumper may overhang the end of a short boarding strip.
    // An unassigned walker can turn before it instead of trying to walk
    // to the tip while the driver waits for that same person to clear.
    fn free_turnaround(
        &self,
        person: &Pedestrian,
        near: &Neighborhood,
        end: f64,
    ) -> Result<f64, CoreError> {
        let strip = &self.map.sidewalks[person.sidewalk_index];
        let dir = person.direction;
        // A protected landing can narrow into an unwalkable wall cap
        // beside an underpass. Reverse where there is still room for
        // someone coming the other way, not on the maintenance strip.
        let mut end = end;
        if !strip.widths.is_empty() && strip.half_width_at(end) < Pedestrian::RADIUS {
            let room = 4. * Pedestrian::RADIUS + 0.16;
            let s = person.s_along_path;
            let wide = |w: &f64| *w >= room;
            let index = if dir > 0. {
                strip.widths.iter().rposition(wide)
            } else {
                strip.widths.iter().position(wide)
            };
            if let Some(i) = index {
                end = s + dir * ((strip.stations[i] - s) * dir).max(0.);
            }
        }
        // The tip of a blind footway is often occupied by the traffic
        // signal or a railing return. A detour to an occupied destination
        // has no solution. Turn in the last free space instead, allowing
        // the walker to step across to the other walking band.
        if (end - person.s_along_path).abs() <= 8. {
            loop {
                let a = strip.walk_pose(end, dir)?.position;
                let b = strip.walk_pose(end, -dir)?.position;
                if !self.walk_obstructed(a, b) {
                    break;
                }
                let room = (end - person.s_along_path) * dir;
                if room <= Pedestrian::RADIUS {
                    return Ok(person.s_along_path);
                }
                end -= dir * Pedestrian::RADIUS;
            }
        }
        let left = (end - person.s_along_path).abs();
        if left > 2.8 || strip.length() <= 2.8 {
            return Ok(end);
        }
        for i in near.vehicles.within(
            person.pose.position,
            near.radius + left + Pedestrian::RADIUS,
        ) {
            let car = near.road_user_at(self, i);
            if car.speed > 0.4 {
                continue;
            }
            for j in (0..=8).rev() {
                let back = f64::from(j) * Pedestrian::RADIUS;
                if back <= left
                    && person.overlaps_vehicle(
                        strip.walk_pose(end - dir * back, dir)?,
                        car,
                        self.config,
                    )
                {
                    return Ok(end - dir * (back + 2. * Pedestrian::RADIUS).min(left));
                }
            }
        }
        Ok(end)
    }

    pub(super) fn advance_on_sidewalk(
        &self,
        person: &mut Pedestrian,
        dt: f64,
        group: &[usize],
        near: &Neighborhood,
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
                        if distance <= 1e-8 || distance > travel + 2.5 {
                            return None;
                        }
                        // A protected loading strip is only one person wide.
                        // Random through pedestrians must not turn down it,
                        // reverse at the end and meet an alighting queue
                        // head-on. Planned trips can still use both directions.
                        let view = &self.network().view;
                        if person.sidewalk_index < view.sidewalks.len()
                            && view.crosswalks[id].owner
                                == Some(crate::road_layout::CrossingOwner::Refuge)
                        {
                            return None;
                        }
                        Some((id, station, distance))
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
        // Come to rest before pivoting at a dead end or joining the
        // crossing queue. A continuous join is a through movement.
        let native = self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative;
        let dead_end = planned.is_none() && sidewalk.exits[usize::from(dir > 0.)].is_empty();
        let stop = if native
            && dead_end
            && exit == WalkExit::Join
            && person.sidewalk_index < self.network().view.sidewalks.len()
        {
            self.free_turnaround(person, near, stop)?
        } else {
            stop
        };
        let travel = if native && (exit != WalkExit::Join || dead_end) {
            travel.min(dt * (2. * 1.85 * (stop - s).abs()).sqrt())
        } else {
            travel
        };
        // Compare all approaches to one landing, including a perpendicular
        // plaza path. Waiting until the plaza walker has joined this strip
        // leaves no room for either person to reach the departure point.
        if let Some((id, curb, at)) = person.departure()
            && self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative
            && let Some(crossing) = &self.map.pedestrian_crossings[id]
            && (at - s).abs() <= 2. * Pedestrian::RADIUS + crossing.offset + 0.25 + travel
            && near.walkers.within(person.pose.position, 4.).any(|i| {
                let other = &near.people[i];
                if other.id == person.id
                    || other.walk.instruction == crate::simulation::PedestrianPace::Hold
                {
                    return false;
                }
                match other.behavior {
                    PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
                        crosswalk_id as usize == id && other.sidewalk_index == curb
                    }
                    PedestrianBehaviorState::SidewalkWalk { .. } => {
                        other.departure().is_some_and(|(next, side, goal)| {
                            next == id
                                && side == curb
                                && ((goal - other.s_along_path).abs(), other.id)
                                    < ((at - s).abs(), person.id)
                        })
                    }
                    _ => false,
                }
            })
        {
            person.speed = 0.;
            return Ok(());
        }
        if let Some(leg) = planned
            && person
                .walk
                .journey
                .as_ref()
                .is_some_and(|j| j.surface.is_some())
        {
            if self.advance_on_surface(person, dt, near)? {
                person.s_along_path = leg.to_s;
                self.finish_walk_leg(person, leg.exit)?;
            }
            return Ok(());
        }
        if person.sidewalk_index >= self.network().view.sidewalks.len()
            && self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative
        {
            if self.advance_plaza(person, stop, dt, near)? {
                self.finish_walk_leg(person, exit)?;
            }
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
            self.steer_sidewalk(person, near, s, stop, entering, travel)?;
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
        person.walk.sidestep = None;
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
                let (index, out, station) = if let Some(route) = &mut person.walk.journey {
                    // A plaza path can meet a crossing part-way along the
                    // kerb. Preserve that exact landing for the next leg.
                    let leg = route.advance();
                    let start = leg.from;
                    let forward = leg.to_s > start.s || start.s == 0.;
                    (start.sidewalk, if forward { 1. } else { -1. }, start.s)
                } else {
                    let exits = &sidewalk.exits[usize::from(dir > 0.)];
                    if exits.is_empty() {
                        person.direction = -dir;
                        person.speed = 0.;
                        person.walk.turn_s = 1.2;
                        // Let background walkers linger only on wide promenades
                        // away from crossing landings. Scheduled trips advance above.
                        let pause = self.walking_policy().plaza_pause_s;
                        if pause > 0.
                            && person.planned.is_none()
                            && person.sidewalk_index >= self.network().view.sidewalks.len()
                            && sidewalk.half_width >= 2. * Pedestrian::RADIUS
                            && !self.map.pedestrian_crossings.iter().flatten().any(|c| {
                                c.sidewalks.iter().any(|&(i, s)| {
                                    i == person.sidewalk_index
                                        && (s - person.s_along_path).abs() < 3.
                                })
                            })
                        {
                            let mut rng = crate::DeterministicRng::from_seed_and_entity(
                                self.scenario.event_time.to_bits(),
                                person.id,
                            );
                            person.walk.turn_s += pause * rng.next_f64().powi(2);
                        }
                        return Ok(());
                    }
                    let choice = person.id.wrapping_add(person.walk.branch) % exits.len() as u64;
                    if exits.len() > 1 {
                        person.walk.branch = person.walk.branch.wrapping_add(1);
                    }
                    let (index, out) = exits[choice as usize];
                    (
                        index,
                        out,
                        if out > 0. {
                            0.
                        } else {
                            self.map.sidewalks[index].length()
                        },
                    )
                };
                person.sidewalk_index = index;
                person.direction = out;
                person.s_along_path = station;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RoadNetwork, WorldConfig, parse_xodr};

    #[test]
    fn crossing_uses_the_clear_middle_or_omits_a_blocked_link() {
        let xml = include_str!("../../../tests/data/plaza_crossing.xodr");
        let mut net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 1.).unwrap();
        net.static_objects.push(crate::StaticObject {
            kind: crate::StaticKind::Pole,
            start: [40.57, 3.5, 0.],
            end: None,
            width: 0.2,
            height: 3.,
        });
        let map = crate::simulation::CompiledMap::new(net.clone()).unwrap();
        let paths = map.crossing_paths(0).unwrap();
        assert!(
            paths
                .iter()
                .flat_map(|p| p.iter())
                .all(|p| (p.x - 40.).abs() < 1e-6)
        );
        net.static_objects[0].start[0] = 40.;
        net.static_objects[0].width = 1.5;
        let map = crate::simulation::CompiledMap::new(net).unwrap();
        assert!(map.crossing_paths(0).is_none());
        assert_eq!(map.network().view.crosswalks.len(), 1);
    }

    #[test]
    fn a_post_at_the_end_of_a_walk_does_not_trap_a_roaming_walker() {
        let xml = include_str!("../../../tests/data/plaza_crossing.xodr");
        let mut net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 1.).unwrap();
        let p = net.view.sidewalks[0][0];
        net.static_objects.push(crate::StaticObject {
            kind: crate::StaticKind::Pole,
            start: [p.x, p.y, p.z],
            end: None,
            width: 0.4,
            height: 3.,
        });
        let mut world = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            81,
        )
        .unwrap();
        let person = &mut world.pedestrians.walkers[0];
        person.sidewalk_index = 0;
        person.s_along_path = 5.;
        person.direction = -1.;
        person.pose = world.map.sidewalks[0].walk_pose(5., -1.).unwrap();
        person.behavior = PedestrianBehaviorState::SidewalkWalk { waypoint_index: 0 };
        person.walk.roaming = None;
        person.walk.target_mps = Some(1.3);
        for _ in 0..220 {
            world.step(0.05).unwrap();
            let q = world.pedestrians()[0].pose.position;
            assert!((q.x - p.x).hypot(q.y - p.y) >= Pedestrian::RADIUS + 0.2);
        }
        assert!(world.pedestrians()[0].s_along_path > 5.);
    }

    #[test]
    fn a_roaming_walker_stays_on_the_public_side_of_a_loading_island() {
        let xml = include_str!("../../../tests/data/plaza_crossing.xodr");
        let mut net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 1.).unwrap();
        let zebra = &mut net.view.crosswalks[0];
        zebra.owner = Some(crate::road_layout::CrossingOwner::Refuge);
        zebra.length = 3.5;
        zebra.center.y = 1.75;
        net.view.plaza_walks = vec![vec![Vec3::new(40., 0., 0.), Vec3::new(58., 0., 0.)]];
        let mut world = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 0,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            81,
        )
        .unwrap();
        let crossing = world.map.pedestrian_crossings[0].as_ref().unwrap();
        let (side, s) = crossing
            .sidewalks
            .iter()
            .copied()
            .min_by_key(|p| p.0)
            .unwrap();
        let person = &mut world.pedestrians.walkers[0];
        person.sidewalk_index = side;
        person.s_along_path = s - 2.;
        person.direction = 1.;
        person.pose = world.map.sidewalks[side].walk_pose(s - 2., 1.).unwrap();
        person.behavior = PedestrianBehaviorState::SidewalkWalk {
            waypoint_index: side,
        };
        person.walk.roaming = None;
        person.walk.target_mps = Some(1.3);
        for _ in 0..100 {
            world.step(0.05).unwrap();
            let p = &world.pedestrians()[0];
            assert_eq!(p.sidewalk_index, side);
            assert!(matches!(
                p.behavior,
                PedestrianBehaviorState::SidewalkWalk { .. }
            ));
        }
        assert!(world.pedestrians()[0].s_along_path > s + 2.);
    }

    #[test]
    fn walkers_pass_at_the_landing_but_turn_before_the_portal_wall() {
        // The inside footway beside the underpass has a wide
        // protected landing. It reduces to a maintenance ledge at the mouth.
        let xml = include_str!("../../../tests/data/plaza_crossing.xodr")
            .replace(r#"s="40" t="0""#, r#"s="3.1" t="0""#)
            .replace(
                r#"id="-2" type="sidewalk">
            <width sOffset="0" a="2" b="0" c="0" d="0"/>"#,
                r#"id="-2" type="sidewalk">
            <width sOffset="0" a="1.7" b="0" c="0" d="0"/>
            <width sOffset="11" a="1.7" b="-0.051" c="0" d="0"/>
            <width sOffset="31" a="0.68" b="0" c="0" d="0"/>"#,
            );
        let net = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 1.).unwrap();
        for dt in [0.025, 0.05, 0.1] {
            let mut world = World::new(
                net.clone(),
                WorldConfig {
                    target_vehicle_count: 0,
                    target_pedestrian_count: Some(3),
                    target_cyclist_count: Some(0),
                    ..Default::default()
                },
                81,
            )
            .unwrap();
            let cross = world.map.pedestrian_crossings[0].as_ref().unwrap();
            let (i, station) = cross
                .sidewalks
                .iter()
                .copied()
                .find(|(i, _)| world.map.sidewalks[*i].half_width < 0.35)
                .unwrap();
            let path = &world.map.sidewalks[i];
            assert!((station - 3.1).abs() < 0.03);
            assert!(path.offset_at(station) >= 0.42);
            assert_eq!(path.offset_at(55.), 0.);
            for (person, (s, dir)) in
                world
                    .pedestrians
                    .walkers
                    .iter_mut()
                    .zip([(1., 1.), (2.3, 1.), (5., -1.)])
            {
                person.sidewalk_index = i;
                person.s_along_path = s;
                person.direction = dir;
                person.pose = path.walk_pose(s, dir).unwrap();
                person.behavior = PedestrianBehaviorState::SidewalkWalk { waypoint_index: i };
                person.walk.target_mps = Some(1.3);
                person.walk.next_crossing = Some((0, station, dir < 0.));
            }
            let mut furthest = 0_f64;
            let mut returned = false;
            let mut crossed = false;
            for _ in 0..(22. / dt) as usize {
                world.step(dt).unwrap();
                let walkers = world.pedestrians();
                for (j, a) in walkers.iter().enumerate() {
                    for b in &walkers[j + 1..] {
                        assert!(!a.overlaps_user(a.pose, b));
                    }
                }
                let p = &walkers[1];
                furthest = furthest.max(p.s_along_path);
                returned |= p.direction < 0. && p.s_along_path > 7.;
                crossed |= walkers[2].sidewalk_index != i;
                if returned && crossed {
                    break;
                }
            }
            assert!(
                crossed && returned && (11.0..14.0).contains(&furthest),
                "dt={dt}, crossed={crossed}, returned={returned}, furthest={furthest}"
            );
        }
    }

    #[test]
    fn a_stopped_bumper_leaves_a_walker_room_to_reverse_at_a_dead_end() {
        let source = parse_xodr(include_str!("../../../tests/data/plaza_crossing.xodr")).unwrap();
        let net = RoadNetwork::from_xodr(&source, 2.).unwrap();
        let mut world = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 1,
                target_pedestrian_count: Some(1),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            81,
        )
        .unwrap();
        let path = &world.map.sidewalks[0];
        let end = path.length();
        let walker = &mut world.pedestrians.walkers[0];
        walker.sidewalk_index = 0;
        walker.s_along_path = end - 3.;
        walker.direction = 1.;
        walker.pose = path.walk_pose(walker.s_along_path, 1.).unwrap();
        walker.behavior = PedestrianBehaviorState::SidewalkWalk { waypoint_index: 0 };

        let v = &mut world.traffic.vehicles[0];
        v.pose = path.walk_pose(end, 1.).unwrap();
        let offset = 0.5 * v.dimensions(world.config).0 - 0.45;
        v.pose.position.x += v.pose.yaw.cos() * offset;
        v.pose.position.y += v.pose.yaw.sin() * offset;
        v.speed = 0.;
        let mut furthest = 0_f64;
        for _ in 0..160 {
            let near = Neighborhood::new(&world);
            world.pedestrians.walkers = world
                .move_walkers(&world.signals.controller, 0.05, &near)
                .unwrap();
            let p = &world.pedestrians()[0];
            assert!(!p.overlaps_vehicle(p.pose, &world.vehicles()[0], world.config));
            furthest = furthest.max(p.s_along_path);
        }
        let p = &world.pedestrians()[0];
        assert!(furthest > end - 2. && furthest < end - 0.75);
        assert!(p.direction < 0. && p.s_along_path < end - 4.);
    }
}
