//! Keep the order of vehicles leaving one lane until their paths separate.
use super::*;

/// A crossing envelope at the origin of two turns from a single lane
/// represents a moving leader. Separate approaches, bicycle crossings and
/// subsequent intersections of the same two paths still require priority.
pub(super) fn common_entry(lane: &DirectedLane, other: &DirectedLane, zone: &ConflictZone) -> bool {
    zone.my_s_enter == 0.
        && zone.other_s_enter == 0.
        && lane.is_junction_lane
        && other.is_junction_lane
        && lane.junction_id.is_some()
        && lane.junction_id == other.junction_id
        && !lane.bicycle_only
        && !other.bicycle_only
        && lane.predecessors.len() == 1
        && lane.predecessors == other.predecessors
}

impl World {
    // When two lane paths start as one, a stopped leader can block
    // both paths. Keep its rear bumper in the following model until
    // the strips have physically separated. This also applies while
    // the following driver is still approaching the common seam.
    pub(super) fn diverging_leader(
        &self,
        car: &Vehicle,
        lane: &DirectedLane,
        station: f64,
        occupants: &LaneOccupants,
    ) -> Option<Occupant> {
        if lane.taper_lane.is_none() && !lane.is_junction_lane {
            return None;
        }
        let width = car.dimensions(self.config).1;
        let mut first: Option<Occupant> = None;
        for zone in self.map.conflict_graph.lane_conflicts(lane.index) {
            if zone.my_s_enter > 0. {
                break;
            }
            let other = &self.map.network.driving_lanes[zone.other_lane];
            let fork = common_entry(lane, other, zone);
            if !fork && !taper::shared_start(lane, other, zone) {
                continue;
            }
            for &(id, at, speed) in &occupants[zone.other_lane] {
                if id == car.id {
                    continue;
                }
                let (length, theirs, _) = self
                    .vehicle_by_id(id)
                    .map_or((self.config.vehicle_length, width, 0.), |v| {
                        v.dimensions(self.config)
                    });
                if at > zone.other_s_exit + taper::extension(other, length, width, theirs) {
                    continue;
                }
                // A turn and the through movement have independent OpenDRIVE
                // reference lines. Count metres from their common origin. For
                // parallel taper lanes keep using their shared road station.
                let s = if fork {
                    at
                } else {
                    other.parallel_station(lane, at)
                };
                if s > station && first.is_none_or(|(_, a, _)| s < a) {
                    first = Some((id, s, speed))
                }
            }
        }
        first
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorldConfig;

    // Eastbound traffic can go straight or turn right from a single lane.
    // A third, unrelated Northbound path crosses the through movement.
    fn fork() -> (World, Vehicle) {
        let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
        for (i, x, y, hdg, length, path) in [
            (0, 0., 0., 0., 80., "<line/>"),
            (1, 80., 0., 0., 35., "<line/>"),
            (2, 80., 0., 0., 22., r#"<arc curvature="-0.06"/>"#),
            (3, 92., -14., std::f64::consts::FRAC_PI_2, 35., "<line/>"),
        ] {
            xml.push_str(&format!(r#"<road id="{i}" length="{length}" junction="-1">
            <planView><geometry s="0" x="{x}" y="{y}" hdg="{hdg}" length="{length}">{path}</geometry></planView>
            <lanes><laneSection s="0"><right><lane id="-1" type="driving">
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
            </lane></right></laneSection></lanes></road>"#));
        }
        xml.push_str("</OpenDRIVE>");
        let mut net = RoadNetwork::from_xodr(&crate::parse_xodr(&xml).unwrap(), 1.).unwrap();
        net.driving_lanes[0].successors = vec![1, 2];
        for lane in &mut net.driving_lanes[1..] {
            lane.is_junction_lane = true;
            lane.junction_id = Some(10);
            if lane.index != 3 {
                lane.predecessors.push(0);
            }
        }
        let w = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 1,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                traffic_model: TrafficModelPreset::MovaraNative,
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let mut v = w.vehicles()[0].clone();
        v.lane_index = 0;
        v.s_along_lane = 70.;
        v.speed = 5.;
        v.planned_successor = Some(1);
        v.junction_grant = None;
        (w, v)
    }

    #[test]
    fn a_turning_leader_stays_a_leader_across_the_seam() {
        let (w, mut v) = fork();
        let turn = &w.network().driving_lanes[1];
        // A stopped car still obstructs the shared part of the right turn.
        let mut traffic = [vec![], vec![], vec![(55, 3., 0.)], vec![]];
        for station in [-10., 1.] {
            assert_eq!(
                w.diverging_leader(&v, turn, station, &traffic),
                Some((55, 3., 0.))
            );
        }
        assert!(
            w.lane_conflict_distance(&v, 1, 0., &traffic, false)
                .0
                .is_infinite()
        );
        let holds = w.junction_admission(
            std::slice::from_mut(&mut v),
            &traffic,
            &w.signals.controller,
            0.05,
        );
        assert!(holds.is_empty());
        assert_eq!(v.junction_grant, Some(1));
        traffic[2][0].1 = 21.;
        assert!(w.diverging_leader(&v, turn, 1., &traffic).is_none());
    }

    #[test]
    fn a_follower_sees_an_occupied_crossing_without_reserving_it() {
        let (w, mut v) = fork();
        let mut traffic = [vec![(44, 79., 3.)], vec![], vec![], vec![(55, 10., 4.)]];
        let read = |v: &mut Vehicle, oc: &LaneOccupants| {
            w.junction_admission(std::slice::from_mut(v), oc, &w.signals.controller, 0.05)
        };
        let holds = read(&mut v, &traffic);
        assert_eq!(holds[&v.id].blocker, Some(55));
        assert_eq!(holds[&v.id].reason, StopReason::JunctionQueue);
        traffic[3].clear();
        assert!(read(&mut v, &traffic).is_empty());
        assert!(v.junction_grant.is_none() && v.request_since.is_none());
        traffic[0].clear();
        assert!(read(&mut v, &traffic).is_empty());
        assert_eq!(v.junction_grant, Some(1));
    }
}
