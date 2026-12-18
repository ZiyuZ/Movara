//! Directional crossing rules for adjacent lanes. Keep the geometric neighbours
//! intact: cars can see one another across a boundary they cannot cross.
use super::lane_change::{MERGE_BUFFER_M, MIN_CHANGE_ROOM_M, TARGET_ROOM_M};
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
pub(super) struct LanePermissions {
    restrictions: Vec<Vec<Restriction>>,
    changes: Vec<Vec<MergeWindow>>,
    exit: Vec<bool>,
    pub(super) guidance: std::sync::Arc<super::routing::Guidance>,
    merges: BTreeMap<usize, Vec<MergeWindow>>,
}

/// Source centerline metres in driving order. The first and last starts
/// include the model's minimum longitudinal reservation for a lane change.
#[derive(Debug, Clone, serde::Serialize)]
pub struct MergeWindow {
    pub target: usize,
    pub first_start: f64,
    pub last_start: f64,
    pub end: f64,
}

impl MergeWindow {
    pub const MIN_TRAVEL_M: f64 = MIN_CHANGE_ROOM_M;

    /// Earliest target station reachable under the static reservation.
    /// Project the completed movement, not the point where it started.
    pub fn arrival(&self, net: &RoadNetwork, source: usize, station: f64) -> Option<f64> {
        let start = station.max(self.first_start);
        (start <= self.last_start).then(|| {
            net.driving_lanes[source].parallel_station(
                &net.driving_lanes[self.target],
                (start + MIN_CHANGE_ROOM_M).min(self.end),
            )
        })
    }

    pub(super) fn wait_at(&self) -> f64 {
        (self.last_start - MERGE_BUFFER_M).max(self.first_start + MERGE_BUFFER_M)
    }
}

impl RoadNetwork {
    /// Legal change intervals per source lane, in driving order.
    pub fn lane_change_windows(&self) -> Result<Vec<Vec<MergeWindow>>, CoreError> {
        Ok(LanePermissions::build(self)?.changes)
    }

    pub fn merge_windows(&self) -> Result<BTreeMap<usize, Vec<MergeWindow>>, CoreError> {
        Ok(LanePermissions::build(self)?.merges)
    }
}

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
        let mut merges = BTreeMap::new();
        for lane in &network.driving_lanes {
            let Some(next) = lane.merge_into else {
                continue;
            };
            let target = &network.driving_lanes[next];
            let windows = Self::windows(lane, target, &rules[lane.index]);
            if windows.is_empty() {
                return Err(map_error(format!(
                    "No permitted advance merge from {:?} to {:?}. Leave a continuous opening with at least {MIN_CHANGE_ROOM_M} m of source lane and {TARGET_ROOM_M} m of target lane at launch",
                    lane.key, target.key
                )));
            }
            merges.insert(lane.index, windows);
        }
        let mut changes = vec![vec![]; network.driving_lanes.len()];
        for lane in &network.driving_lanes {
            if lane.is_junction_lane || lane.bicycle_only {
                continue;
            }
            for next in [lane.left_adjacent_lane, lane.right_adjacent_lane]
                .into_iter()
                .flatten()
            {
                let target = &network.driving_lanes[next];
                if target.is_junction_lane
                    || target.road_s_direction != lane.road_s_direction
                    || target.key.road_id != lane.key.road_id
                    || target.key.section_index != lane.key.section_index
                    || lane.merge_into.is_some_and(|m| m != next)
                {
                    continue;
                }
                changes[lane.index].extend(Self::windows(lane, target, &rules[lane.index]));
            }
        }
        let mut exit = vec![false; network.driving_lanes.len()];
        for &id in &network.exit_lanes {
            *exit
                .get_mut(id)
                .ok_or_else(|| map_error("Invalid motor exit lane"))? = true;
        }
        Ok(Self {
            exit,
            guidance: Default::default(),
            changes,
            restrictions: rules,
            merges,
        })
    }

    fn windows(
        lane: &DirectedLane,
        target: &DirectedLane,
        rules: &[Restriction],
    ) -> Vec<MergeWindow> {
        if lane.taper_lane.is_some()
            || target.taper_lane.is_some()
            || target.merge_into.is_some()
            || target.bicycle_only
            || !target.can_traverse_from(target.length)
            || target.length < TARGET_ROOM_M
        {
            return vec![];
        }
        // A closed upstream portion does not prevent entering the open
        // suffix. The runtime tests can_traverse_from at the launch station.
        let mut first = 0.;
        if !target.can_traverse_from(0.) {
            let Some(&(open, _)) = target
                .speed_changes
                .iter()
                .rev()
                .take_while(|(_, speed)| *speed > 0.)
                .last()
            else {
                return vec![];
            };
            first = target.parallel_station(lane, open);
            if target.road_s_direction < 0. {
                first = first.next_up();
            }
        }
        let latest = target.parallel_station(lane, target.length - TARGET_ROOM_M);
        let origin = lane.distances.road_start();
        let forward = lane.road_s_direction > 0.;
        let at = |offset| lane.distances.lane_s(origin + offset, forward);
        // Subtract the union of blocked [start, end) intervals. The closed
        // endpoint changes sides for reverse travel. Stay one representable
        // distance clear of it, including at overlapping marking boundaries.
        let mut blocked: Vec<_> = rules
            .iter()
            .filter(|r| r.target == target.index)
            .map(|r| {
                if forward {
                    (at(r.start).next_down(), at(r.end))
                } else {
                    (at(r.end), at(r.start).next_up())
                }
            })
            .collect();
        blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut windows = vec![];
        for (end, after) in blocked.into_iter().chain([(lane.length, lane.length)]) {
            let last = (end - MIN_CHANGE_ROOM_M).min(latest);
            if first <= last {
                windows.push(MergeWindow {
                    target: target.index,
                    first_start: first,
                    last_start: last,
                    end,
                });
            }
            first = first.max(after);
        }
        windows
    }

    pub(super) fn is_exit(&self, lane: usize) -> bool {
        self.exit[lane]
    }

    pub(super) fn openings(
        &self,
        from: usize,
        to: usize,
    ) -> impl DoubleEndedIterator<Item = &MergeWindow> {
        self.changes[from].iter().filter(move |w| w.target == to)
    }

    /// Reserve the next change before setting a deadline for this one.
    /// A driver may take an earlier gap, but must not exhaust a later opening.
    pub(super) fn deadline(&self, net: &RoadNetwork, path: &[usize]) -> Option<MergeWindow> {
        let (&source, rest) = path.split_first()?;
        let &target = rest.first()?;
        let mut window = self.openings(source, target).next_back()?.clone();
        if let Some(next) = self.deadline(net, rest) {
            let limit = net.driving_lanes[target]
                .parallel_station(&net.driving_lanes[source], next.last_start);
            window = self
                .openings(source, target)
                .rev()
                .find(|w| w.first_start + MIN_CHANGE_ROOM_M <= limit + 1e-7)?
                .clone();
            window.end = window.end.min(limit);
            window.last_start = window.last_start.min(limit - MIN_CHANGE_ROOM_M);
        }
        Some(window)
    }

    /// Stagger queues for opposing shifts at adjacent exits. Waiting
    /// abreast at both final launch points leaves no way to exchange lanes.
    /// This changes the braking aim only, never the permitted interval.
    pub(super) fn planned_wait(
        &self,
        net: &RoadNetwork,
        path: &[usize],
        window: &MergeWindow,
        spacing: f64,
    ) -> f64 {
        let wait = window.wait_at().min(window.last_start);
        let source = path[0];
        let lane = &net.driving_lanes[source];
        if !self.is_exit(source) || !self.is_exit(window.target) {
            return wait;
        }
        let Some(reverse) = self.openings(window.target, source).next_back() else {
            return wait;
        };
        let other = net.driving_lanes[window.target]
            .parallel_station(lane, reverse.wait_at().min(reverse.last_start));
        let last = self.openings(source, window.target).next_back().unwrap();
        if (other - last.wait_at().min(last.last_start)).abs() >= spacing {
            return wait;
        }
        // Each additional shift needs room for both staggered queues.
        // The physical deadline still bounds the aim on short openings.
        let slot = spacing + MERGE_BUFFER_M;
        let extra = path[1..]
            .windows(2)
            .take_while(|p| self.openings(p[0], p[1]).next().is_some())
            .count();
        let left = usize::from(lane.left_adjacent_lane == Some(window.target));
        (other - (2 * extra + left) as f64 * slot)
            .max(window.first_start + MERGE_BUFFER_M)
            .min(wait)
    }

    /// Look across short connectors before entering a section with a
    /// mandatory change. A missed gap must still leave braking distance.
    pub(super) fn distance_to_change(
        &self,
        net: &RoadNetwork,
        path: &[usize],
        station: f64,
        spacing: f64,
    ) -> Option<f64> {
        let mut distance = -station;
        for (i, &lane) in path.iter().enumerate() {
            if let Some(w) = self.deadline(net, &path[i..]) {
                return Some((distance + self.planned_wait(net, &path[i..], &w, spacing)).max(0.));
            }
            distance += net.driving_lanes[lane].length;
            if distance > 120. {
                break;
            }
        }
        None
    }

    pub(super) fn final_window(&self, lane: usize) -> Option<&MergeWindow> {
        self.merges.get(&lane)?.last()
    }

    pub(super) fn change_end(&self, lane: usize, station: f64) -> Option<f64> {
        self.merges
            .get(&lane)?
            .iter()
            .find(|w| w.first_start <= station && station <= w.end)
            .map(|w| w.end)
    }

    pub(super) fn can_spawn(&self, lane: usize, station: f64) -> bool {
        self.final_window(lane)
            .is_none_or(|w| station <= w.wait_at().min(w.last_start))
    }

    /// Test the whole proposed sweep, including the indicator lead time.
    /// Mark intervals are [start, end) in lane-section s, even for reverse travel.
    fn allows(&self, lane: &DirectedLane, target: usize, station: f64, travel: f64) -> bool {
        let origin = lane.distances.road_start();
        let a = lane.road_at(station) - origin;
        let b = lane.road_at((station + travel).min(lane.length)) - origin;
        let (start, end) = (a.min(b), a.max(b));
        !self.restrictions[lane.index]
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
        if let Some(windows) = self.lane_permissions.merges.get(&lane.index) {
            let Some(window) = windows.iter().find(|w| {
                w.target == target
                    && car.s_along_lane >= w.first_start
                    && car.s_along_lane <= w.last_start
            }) else {
                return false;
            };
            // In the last opening, longitudinal planning already enforces
            // a stop before the next forbidden stripe. Earlier openings
            // and native actuators still require the full predicted sweep.
            if window.end == windows.last().unwrap().end
                && self.traffic_model() != crate::TrafficModelPreset::MovaraNative
            {
                return true;
            }
        }
        if self.lane_permissions.restrictions[lane.index].is_empty() {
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
