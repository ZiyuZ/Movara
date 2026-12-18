//! Space beyond a junction belongs to the chosen movement. A shared
//! connector may also serve other, completely independent exit queues.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Exit {
    Clear,
    Blocked(u64),
    Closed,
}

impl Exit {
    pub(super) fn blocker(self) -> Option<u64> {
        if let Self::Blocked(id) = self {
            Some(id)
        } else {
            None
        }
    }
}

impl OpenWorldTraffic {
    pub(super) fn junction_exit(
        &self,
        car: &NetworkVehicle,
        entrance: usize,
        occupants: &LaneOccupants,
    ) -> Exit {
        self.junction_exit_from(car, car.lane_index, entrance, occupants)
    }

    pub(super) fn junction_exit_from(
        &self,
        car: &NetworkVehicle,
        approach_lane: usize,
        entrance: usize,
        occupants: &LaneOccupants,
    ) -> Exit {
        let net = &self.network;
        let lanes = &net.driving_lanes;
        if !lanes[entrance].is_junction_lane {
            return Exit::Clear;
        }
        // Stations are measured at body centres. To clear the connector
        // the whole arriving car and its standstill gap must fit before
        // the rear bumper of the queue, even across short section seams.
        let gap = self.traffic_model_params.min_gap_m;
        let needed = car.dimensions(self.config).0 + gap;
        let blocked = |index: usize, offset: f64, required: f64| {
            occupants[index]
                .iter()
                .filter(|&&(id, _, v)| id != car.id && v < 1.5)
                .map(|&(id, s, _)| {
                    let length = self
                        .vehicle_by_id(id)
                        .map_or(self.config.vehicle_length, |v| v.dimensions(self.config).0);
                    (id, offset + s - 0.5 * length)
                })
                .filter(|&(_, rear)| rear < required)
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                .map(|(id, _)| Exit::Blocked(id))
        };
        if let Some(path) = car.motor_trip().map(|t| t.remaining())
            && let Some(i) = path
                .windows(2)
                .position(|pair| pair == [approach_lane, entrance])
        {
            let mut downstream = path[i + 1..]
                .iter()
                .copied()
                .skip_while(|&i| lanes[i].is_junction_lane)
                .peekable();
            let Some(&exit) = downstream.peek() else {
                return Exit::Clear;
            };
            let required = needed + self.committed_space(exit, occupants);
            let mut offset = 0.;
            let mut previous = None;
            for index in downstream {
                if lanes[index].is_junction_lane
                    || previous.is_some_and(|i: usize| !lanes[i].successors.contains(&index))
                {
                    break;
                }
                if let Some(reason) = blocked(index, offset, required) {
                    return reason;
                }
                offset += lanes[index].length;
                if offset >= required + 0.5 * self.config.vehicle_length {
                    break;
                }
                previous = Some(index);
            }
            return Exit::Clear;
        }

        // Without a full itinerary, consider only continuations allowed
        // from this approach. A closed cycle has no usable exit.
        let approach = net.next_approach(car.approach, approach_lane, entrance);
        let mut pending = vec![(entrance, approach)];
        let mut seen = BTreeSet::new();
        let mut reason = Exit::Closed;
        while let Some((i, from)) = pending.pop() {
            if !seen.insert((i, from)) {
                continue;
            }
            let lane = &lanes[i];
            if lane.is_junction_lane {
                if lane.successors.is_empty() {
                    return Exit::Clear;
                }
                pending.extend(
                    net.usable_successors(lane, car.is_cyclist(), from)
                        .map(|to| (to, net.next_approach(from, i, to))),
                );
            } else if let Some(stop) = blocked(i, 0., needed + self.committed_space(i, occupants)) {
                reason = stop;
            } else {
                return Exit::Clear;
            }
        }
        reason
    }

    // A gap ahead of the queue can already belong to drivers crossing
    // the junction. Count each arriving vehicle once on the final
    // connector. Shared connectors need positive evidence of the exit.
    fn committed_space(&self, exit: usize, occupants: &LaneOccupants) -> f64 {
        let lanes = &self.network.driving_lanes;
        let mut reserved = 0.;
        for &i in &lanes[exit].predecessors {
            if !lanes[i].is_junction_lane {
                continue;
            }
            for &(id, _, _) in &occupants[i] {
                let Some(other) = self.vehicle_by_id(id) else {
                    continue;
                };
                if other.lane_index != i {
                    continue;
                }
                if lanes[i].successors.as_slice() == [exit] || other.planned_successor == Some(exit)
                {
                    reserved +=
                        other.dimensions(self.config).0 + self.traffic_model_params.min_gap_m;
                }
            }
        }
        reserved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_xodr, road_network::RoutePolicy};

    #[test]
    fn shared_connector_checks_the_planned_exit_across_section_seams() {
        let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
        for (i, (x, len)) in [(0, 30), (30, 15), (45, 3), (48, 20), (45, 25)]
            .iter()
            .enumerate()
        {
            xml.push_str(&format!(r#"<road id="{i}" length="{len}" junction="-1">
            <planView><geometry s="0" x="{x}" y="0" hdg="0" length="{len}"><line/></geometry></planView>
            <lanes><laneSection s="0"><right><lane id="-1" type="driving">
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes></road>"#));
        }
        xml.push_str("</OpenDRIVE>");
        let mut net = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 1.).unwrap();
        net.driving_lanes[1].is_junction_lane = true;
        for (a, b) in [(0, 1), (1, 2), (1, 4), (2, 3)] {
            net.driving_lanes[a].successors.push(b);
            net.driving_lanes[b].predecessors.push(a);
        }
        net.entry_lanes = vec![0];
        net.exit_lanes = vec![3, 4];
        let mut world = OpenWorldTraffic::new(
            net,
            TrafficFlowConfig {
                traffic_model: TrafficModelPreset::MovaraNative,
                target_vehicle_count: 0,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let id = world.try_enter_vehicle(0).unwrap().unwrap();
        world
            .assign_trip(id, &[0, 1, 2, 3], RoutePolicy::Fixed)
            .unwrap();
        let mut cars = world.vehicles.clone();
        let mut occupied = vec![vec![]; 5];
        cars[0].s_along_lane = 25.;
        cars[0].speed = 0.;
        assert!(
            world
                .junction_admission(&mut cars, &occupied, &world.signals)
                .is_empty()
        );
        assert_eq!(cars[0].junction_grant, Some(1));
        occupied[3].push((55, 1., 0.));
        let holds = world.junction_admission(&mut cars, &occupied, &world.signals);
        assert_eq!(holds[&id].blocker, Some(55));
        assert_eq!(holds[&id].reason, StopReason::BlockedExit);
        assert_eq!(cars[0].junction_grant, None);
        occupied[3][0].1 = 15.;
        assert_eq!(world.junction_exit(&cars[0], 1, &occupied), Exit::Clear);
        // The remaining space holds one car, but not two. The car on
        // the shared connector might take the independent exit instead.
        occupied[3][0] = (55, 9., 0.7);
        let mut crossing = cars[0].clone();
        crossing.id = 42;
        crossing.lane_index = 1;
        crossing.s_along_lane = 4.;
        crossing.planned_successor = Some(4);
        world.vehicles.push(crossing);
        occupied[1].push((42, 4., 3.));
        assert_eq!(world.junction_exit(&cars[0], 1, &occupied), Exit::Clear);
        world.vehicles[1].planned_successor = Some(2);
        assert_eq!(
            world.junction_exit(&cars[0], 1, &occupied),
            Exit::Blocked(55)
        );
        occupied[3][0].1 = 1.;
        world
            .assign_trip(id, &[0, 1, 4], RoutePolicy::Adaptive)
            .unwrap();
        assert_eq!(
            world.junction_exit(&world.vehicles[0], 1, &occupied),
            Exit::Clear
        );
        occupied[4].push((56, 1., 0.));
        assert_eq!(
            world.junction_exit(&world.vehicles[0], 1, &occupied),
            Exit::Blocked(56)
        );
    }
}
