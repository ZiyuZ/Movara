//! Directional crossing rules for adjacent lanes. Keep the geometric neighbours
//! intact: cars can see one another across a boundary they cannot cross.
use super::{DirectedLane, NetworkVehicle, OpenWorldTraffic, RoadNetwork, map_error};
use crate::error::CoreError;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
struct Restriction {
    target: usize,
    start: f64,
    end: f64,
}

/// Indexed once per world, including worlds restored from compiled scene packages.
#[derive(Debug, Clone)]
pub(super) struct LanePermissions(Vec<Vec<Restriction>>);

impl LanePermissions {
    pub(super) fn build(network: &RoadNetwork) -> Result<Self, CoreError> {
        let mut sections = BTreeMap::new();
        for mark in &network.road_markings {
            match mark.spec.lane_change.as_str() {
                "both" => continue,
                "increase" | "decrease" | "none" => (),
                value => {
                    return Err(map_error(format!(
                        "invalid laneChange {value:?} at {:?}",
                        mark.key
                    )));
                }
            }
            sections
                .entry((&mark.key.road_id, mark.key.section_index))
                .or_insert_with(Vec::new)
                .push(mark);
        }
        let mut rules = vec![Vec::new(); network.driving_lanes.len()];
        for lane in &network.driving_lanes {
            let Some(marks) = sections.get(&(&lane.key.road_id, lane.key.section_index)) else {
                continue;
            };
            for target in [lane.left_adjacent_lane, lane.right_adjacent_lane]
                .into_iter()
                .flatten()
            {
                let from = lane.key.lane_id;
                let to = network.driving_lanes[target].key.lane_id;
                let (low, high) = (from.min(to), from.max(to));
                let direction = if to > from { "increase" } else { "decrease" };
                for mark in marks {
                    // Each roadMark belongs to its lane's outer edge. A centre
                    // marking belongs to lane 0. Check every intervening edge.
                    let id = mark.key.lane_id;
                    let crossed = if id < 0 {
                        low < id && id <= high
                    } else if id > 0 {
                        low <= id && id < high
                    } else {
                        low < 0 && high > 0
                    };
                    if crossed && mark.spec.lane_change != direction {
                        rules[lane.index].push(Restriction {
                            target,
                            start: mark.spec.s_offset,
                            end: mark.spec.s_offset + mark.length,
                        });
                    }
                }
            }
        }
        Ok(Self(rules))
    }

    /// Test the whole proposed sweep, including the indicator lead time.
    /// Mark intervals are [start, end) in lane-section s, even for reverse travel.
    fn allows(&self, lane: &DirectedLane, target: usize, station: f64, travel: f64) -> bool {
        let origin = lane.distances.road_start();
        let a = lane.road_at(station) - origin;
        let b = lane.road_at((station + travel).min(lane.length)) - origin;
        let (start, end) = (a.min(b), a.max(b));
        !self.0[lane.index]
            .iter()
            .any(|rule| rule.target == target && end >= rule.start && start < rule.end)
    }
}

impl OpenWorldTraffic {
    pub(super) fn may_change_lane(
        &self,
        car: &NetworkVehicle,
        target: usize,
        horizon: f64,
    ) -> bool {
        let lane = &self.network.driving_lanes[car.lane_index];
        if self.lane_permissions.0[lane.index].is_empty() {
            return true;
        }
        // Reserve enough longitudinal space for acceleration during signalling
        // and lateral motion, including a possible start from rest.
        let accel =
            super::lane_change::driver_parameters(self.traffic_model_params(), car.driver_profile)
                .max_accel;
        let travel = car.speed * horizon + 0.5 * accel * horizon * horizon;
        self.lane_permissions
            .allows(lane, target, car.s_along_lane, travel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_xodr;

    #[test]
    fn reverse_uses_section_offsets_and_signed_ids_at_mark_boundaries() {
        let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="7" length="130" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="130"><line/></geometry></planView>
        <lanes><laneSection s="0"><center><lane id="0" type="none"/></center></laneSection>
        <laneSection s="30"><left>
        <lane id="1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        <roadMark sOffset="10" type="solid" laneChange="none"/>
        <roadMark sOffset="20" type="solid broken" laneChange="increase"/>
        <roadMark sOffset="35" type="broken solid" laneChange="decrease"/>
        </lane>
        <lane id="2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        </left></laneSection></lanes></road></OpenDRIVE>"#;
        let mut net = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.5).unwrap();
        let rules = LanePermissions::build(&net).unwrap();
        let inner = net
            .driving_lanes
            .iter()
            .find(|l| l.key.lane_id == 1)
            .unwrap();
        let outer = net
            .driving_lanes
            .iter()
            .find(|l| l.key.lane_id == 2)
            .unwrap();
        assert_eq!(inner.road_s_start, 130.);
        assert_eq!(inner.road_s_direction, -1.);
        let outward = |s, travel| rules.allows(inner, outer.index, s, travel);
        let inward = |s, travel| rules.allows(outer, inner.index, s, travel);
        assert!(!outward(65., 0.));
        assert!(inward(65., 0.));
        assert!(!inward(65., 0.1));
        assert!(outward(65.1, 14.9));
        assert!(!inward(80., 0.));
        assert!(!outward(80., 0.1));
        assert!(!outward(90., 0.));
        assert!(outward(90.1, 4.));
        assert!(inward(90.1, 4.));
        net.road_markings[0].spec.lane_change = "sideways".into();
        assert!(LanePermissions::build(&net).is_err());
    }
}
