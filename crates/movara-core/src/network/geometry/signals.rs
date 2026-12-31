//! Resolve vehicle and pedestrian signal bindings together during compilation.
use super::*;
use crate::road_layout::CrossingOwner;

impl RoadNetwork {
    pub(crate) fn bind_signals(
        &mut self,
        roads: &BTreeMap<&str, &RoadSpec>,
        junctions: &BTreeMap<&str, &crate::road_layout::JunctionSpec>,
        crossing_links: &BTreeMap<usize, &str>,
    ) -> Result<(), CoreError> {
        let source_ids: Vec<_> = junctions.keys().copied().collect();
        let mut used = BTreeSet::new();
        let mut ids = BTreeMap::new();
        let mut next_id = 0;
        for &id in &source_ids {
            if let Ok(number) = id.parse::<u64>()
                && used.insert(number)
            {
                ids.insert(id, number);
            }
        }
        let mut allocate = || {
            while !used.insert(next_id) {
                next_id += 1;
            }
            next_id
        };
        for id in source_ids {
            ids.entry(id).or_insert_with(&mut allocate);
        }
        let junction_for = |key: &LaneKey| {
            roads[key.road_id.as_str()]
                .junction_id
                .as_deref()
                .and_then(|id| ids.get(id))
                .copied()
        };
        for surface in &mut self.view.road_surfaces {
            surface.junction_id = junction_for(&surface.key);
        }
        let mut centers = BTreeMap::<u64, (Vec3, usize)>::new();
        for lane in &mut self.driving_lanes {
            if let Some(id) = junction_for(&lane.key) {
                lane.junction_id = Some(id);
                let center = lane.polyline[lane.polyline.len() / 2];
                let (sum, count) = centers.entry(id).or_insert((Vec3::ZERO, 0));
                *sum = Vec3::new(sum.x + center.x, sum.y + center.y, sum.z + center.z);
                *count += 1;
            }
        }
        self.view.junction_centers = centers
            .into_iter()
            .map(|(id, (sum, count))| {
                let n = count as f64;
                (id, Vec3::new(sum.x / n, sum.y / n, sum.z / n))
            })
            .collect();
        for (&key, junction) in junctions {
            if let Some((center, radius)) = junction.central_island {
                let id = ids[key];
                self.view.junction_centers.insert(id, center);
                self.view.junction_islands.insert(id, radius);
            }
        }
        let mut signalized: BTreeSet<_> = roads
            .values()
            .filter(|road| road.signals.iter().any(is_vehicle_traffic_light))
            .filter_map(|road| road.junction_id.as_deref())
            .collect();

        let lanes = &mut self.driving_lanes;
        let mut exits = Vec::with_capacity(lanes.len());
        for lane in lanes.iter() {
            let road = roads[lane.key.road_id.as_str()];
            let forward = lane.road_s_direction > 0.;
            let terminal_section = if forward {
                road.lane_sections.len() - 1
            } else {
                0
            };
            let at_road_exit = lane.key.section_index == terminal_section && !lane.is_junction_lane;
            let link = if forward {
                &road.successor
            } else {
                &road.predecessor
            };
            let junction = at_road_exit
                .then(|| {
                    lane.successors
                        .iter()
                        .filter_map(|&next| {
                            roads[lanes[next].key.road_id.as_str()]
                                .junction_id
                                .as_deref()
                        })
                        .next()
                        .or_else(|| {
                            link.as_ref()
                                .filter(|link| link.element_type == LinkElementType::Junction)
                                .map(|link| link.element_id.as_str())
                        })
                })
                .flatten();
            let has_signal = at_road_exit
                && road.signals.iter().any(|signal| {
                    is_vehicle_traffic_light(signal)
                        && (signal.orientation == "none"
                            || if forward {
                                signal.orientation == "+"
                            } else {
                                signal.orientation == "-"
                            })
                        && match &signal.approach {
                            Some(key) => {
                                junction == Some(key.junction.as_str()) && (key.side < 0) == forward
                            }
                            None if forward => signal.s >= road.length / 2.0,
                            None => signal.s <= road.length / 2.0,
                        }
                });
            if has_signal && let Some(id) = junction {
                signalized.insert(id);
            }
            exits.push((junction, has_signal));
        }

        // Signals without a junction link are grouped by nearby approach ends on the same level.
        let mut standalone: Vec<(u64, Vec3)> = Vec::new();
        let mut groups = BTreeMap::new();
        for (lane, (junction, has_signal)) in lanes.iter_mut().zip(exits) {
            let [.., previous, end] = lane.polyline.as_slice() else {
                unreachable!("a sampled lane has at least two points");
            };
            let id = if let Some(id) = junction.filter(|id| signalized.contains(id)) {
                ids[id]
            } else if has_signal {
                if let Some(&(id, _)) = standalone.iter().find(|(_, center)| {
                    (center.x - end.x).hypot(center.y - end.y) <= 20.0
                        && (center.z - end.z).abs() <= 2.0
                }) {
                    id
                } else {
                    let id = allocate();
                    standalone.push((id, *end));
                    id
                }
            } else {
                continue;
            };
            let signal_heading = junction.map_or(0., |j| junctions[j].signal_heading);
            let (s, c) = signal_heading.sin_cos();
            let (x, y) = (end.x - previous.x, end.y - previous.y);
            let (dx, dy) = (x * c + y * s, y * c - x * s);
            let direction = signal_group_for_direction(dx, dy);
            lane.signal_group = Some(direction);
            lane.signal_junction_id = Some(id);
            lane.approach_direction = Some(approach_for_direction(dx, dy));
            let entry = groups.entry(id).or_insert_with(|| SignalizedJunction {
                junction_id: id,
                signal_heading,
                center: Vec3::default(),
                ns_entrances: Vec::new(),
                ew_entrances: Vec::new(),
                ns_left_entrances: Vec::new(),
                ew_left_entrances: Vec::new(),
                downstream: Default::default(),
                through_downstream: Default::default(),
                left_downstream: Default::default(),
                approach_downstream: Default::default(),
            });
            let entrances = match direction {
                SignalGroup::NorthSouth => &mut entry.ns_entrances,
                SignalGroup::EastWest => &mut entry.ew_entrances,
            };
            entrances.push(lane.index);
            entry.center.x += end.x;
            entry.center.y += end.y;
            entry.center.z += end.z;
        }
        for light in &mut self.view.signals {
            if light.signal_group.is_some()
                && let Some(lane) = light.lane_indices.first().map(|&i| &lanes[i])
                && let Some(id) = lane.signal_junction_id
                && (groups[&id].signal_heading != 0.
                    || light
                        .lane_indices
                        .iter()
                        .all(|&i| lanes[i].signal_group == lane.signal_group))
            {
                light.signal_group = lane.signal_group;
            }
        }
        let mut turn_flags = vec![Exclusive::Shared; lanes.len()];
        for (index, flags) in turn_flags.iter_mut().enumerate() {
            if lanes[index].signal_junction_id.is_some() {
                *flags = exclusive_direction(lanes, index);
            }
        }
        for (lane, &direction) in lanes.iter_mut().zip(&turn_flags) {
            lane.left_turn_only = direction == Exclusive::Left;
            lane.right_turn_only = direction == Exclusive::Right;
        }
        for marker in &mut self.view.signals {
            for lamp in &mut marker.approach_lanes {
                let lane = &lanes[lamp.lane_index];
                lamp.left_turn_only = lane.left_turn_only;
                lamp.right_turn_only = lane.right_turn_only;
                lamp.through_only = turn_flags[lamp.lane_index] == Exclusive::Through;
                marker.junction_id = marker.junction_id.or(lane.signal_junction_id);
                marker.approach = marker.approach.or(lane.approach_direction);
            }
        }
        self.signalized_junctions = groups
            .into_values()
            .map(|mut junction| {
                let count = junction.ns_entrances.len() + junction.ew_entrances.len();
                junction.center.x /= count as f64;
                junction.center.y /= count as f64;
                junction.center.z /= count as f64;
                junction.ns_left_entrances = junction
                    .ns_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| lanes[lane].left_turn_only)
                    .collect();
                junction.ew_left_entrances = junction
                    .ew_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| lanes[lane].left_turn_only)
                    .collect();
                let ns_through: Vec<_> = junction
                    .ns_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| !lanes[lane].left_turn_only)
                    .collect();
                let ew_through: Vec<_> = junction
                    .ew_entrances
                    .iter()
                    .copied()
                    .filter(|&lane| !lanes[lane].left_turn_only)
                    .collect();
                junction.downstream = [
                    collect_downstream(lanes, &junction.ns_entrances),
                    collect_downstream(lanes, &junction.ew_entrances),
                ];
                junction.through_downstream = [
                    collect_downstream(lanes, &ns_through),
                    collect_downstream(lanes, &ew_through),
                ];
                junction.left_downstream = [
                    collect_downstream(lanes, &junction.ns_left_entrances),
                    collect_downstream(lanes, &junction.ew_left_entrances),
                ];
                let all_entrances: Vec<_> = junction
                    .ns_entrances
                    .iter()
                    .chain(&junction.ew_entrances)
                    .copied()
                    .collect();
                for (slot, target) in [
                    ApproachDirection::North,
                    ApproachDirection::South,
                    ApproachDirection::East,
                    ApproachDirection::West,
                ]
                .into_iter()
                .enumerate()
                {
                    let approach_lanes: Vec<_> = all_entrances
                        .iter()
                        .copied()
                        .filter(|&lane| lanes[lane].approach_direction == Some(target))
                        .collect();
                    junction.approach_downstream[slot] = collect_downstream(lanes, &approach_lanes);
                }
                junction
            })
            .collect();

        self.bind_crosswalks(&ids, crossing_links)
    }

    fn bind_crosswalks(
        &mut self,
        ids: &BTreeMap<&str, u64>,
        crossing_links: &BTreeMap<usize, &str>,
    ) -> Result<(), CoreError> {
        let groups: BTreeMap<_, _> = self
            .signalized_junctions
            .iter()
            .map(|j| (j.junction_id, j))
            .collect();
        for (index, crosswalk) in self.view.crosswalks.iter_mut().enumerate() {
            let same_level = |j: &SignalizedJunction| (j.center.z - crosswalk.center.z).abs() <= 2.;
            let junction = match (&crosswalk.owner, crossing_links.get(&index)) {
                (Some(CrossingOwner::Midblock | CrossingOwner::Refuge), _) => None,
                (Some(CrossingOwner::Approach(key)), _) => {
                    let id = ids.get(key.junction.as_str()).ok_or_else(|| {
                        map_error(format!("Unknown crossing junction {}", key.junction))
                    })?;
                    groups.get(id).copied()
                }
                // A link to an unsignalized intersection is also meaningful.
                // Do not borrow another nearby controller in that case.
                (None, Some(link)) => ids
                    .get(link)
                    .and_then(|id| groups.get(id).copied())
                    .filter(|j| same_level(j)),
                // Legacy fallback for crossings with neither an owner nor a road-end link.
                (None, None) => self
                    .signalized_junctions
                    .iter()
                    .filter_map(|junction| {
                        let distance = (junction.center.x - crosswalk.center.x)
                            .hypot(junction.center.y - crosswalk.center.y);
                        (distance <= 35.0 && same_level(junction)).then_some((junction, distance))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(j, _)| j),
            };
            if let Some(j) = junction {
                let (sin, cos) = (crosswalk.heading - j.signal_heading).sin_cos();
                crosswalk.signal_junction_id = Some(j.junction_id);
                crosswalk.signal_group = signal_group_for_direction(cos, sin);
            }
        }
        Ok(())
    }
}

fn approach_for_direction(dx: f64, dy: f64) -> ApproachDirection {
    if signal_group_for_direction(dx, dy) == SignalGroup::EastWest {
        if dx < 0.0 {
            ApproachDirection::East
        } else {
            ApproachDirection::West
        }
    } else if dy < 0.0 {
        ApproachDirection::North
    } else {
        ApproachDirection::South
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Exclusive {
    Shared,
    Left,
    Through,
    Right,
}

fn exclusive_direction(lanes: &[DirectedLane], lane_index: usize) -> Exclusive {
    let entrance = &lanes[lane_index];
    if entrance.polyline.len() < 2 || entrance.successors.is_empty() {
        return Exclusive::Shared;
    }
    let Some(entry_pose) =
        sample_segment_pose(&entrance.polyline, entrance.polyline.len() - 2, 1.0)
    else {
        return Exclusive::Shared;
    };
    let mut stack = entrance.successors.clone();
    let mut visited = BTreeSet::new();
    let mut exit_headings = Vec::new();
    while let Some(next) = stack.pop() {
        if !visited.insert(next) {
            continue;
        }
        let candidate = &lanes[next];
        if candidate.is_junction_lane {
            if candidate.successors.is_empty() {
                if candidate.polyline.len() >= 2
                    && let Some(pose) =
                        sample_segment_pose(&candidate.polyline, candidate.polyline.len() - 2, 1.0)
                {
                    exit_headings.push(pose.yaw);
                }
            } else {
                stack.extend(candidate.successors.iter().copied());
            }
        } else if candidate.polyline.len() >= 2
            && let Some(pose) = sample_segment_pose(&candidate.polyline, 0, 0.0)
        {
            exit_headings.push(pose.yaw);
        }
    }
    let mut directions = exit_headings.into_iter().map(|yaw| {
        let delta = normalize_angle(yaw - entry_pose.yaw);
        if delta > TURN_MIN_ANGLE_RAD {
            Exclusive::Left
        } else if delta < -TURN_MIN_ANGLE_RAD {
            Exclusive::Right
        } else {
            Exclusive::Through
        }
    });
    let first = directions.next().unwrap_or(Exclusive::Shared);
    if directions.all(|d| d == first) {
        first
    } else {
        Exclusive::Shared
    }
}

fn collect_downstream(lanes: &[DirectedLane], entrances: &[usize]) -> Vec<usize> {
    let mut visited = BTreeSet::new();
    let mut exits = BTreeSet::new();
    let mut pending: Vec<_> = entrances
        .iter()
        .flat_map(|&lane| lanes[lane].successors.iter().copied())
        .collect();
    while let Some(index) = pending.pop() {
        if visited.insert(index) {
            if lanes[index].is_junction_lane {
                pending.extend(lanes[index].successors.iter().copied());
            } else {
                exits.insert(index);
            }
        }
    }
    exits.into_iter().collect()
}

/// A separate installation never changes which lanes the signal governs.
pub(crate) fn physical_pose(
    signal: &SignalSpec,
    road: &RoadSpec,
    roads: &BTreeMap<&str, &RoadSpec>,
) -> Result<(Vec3, f64, f64), CoreError> {
    use crate::road_layout::SignalPosition;
    let facing = if signal.orientation == "-" { PI } else { 0. };
    let (target, s, t, z, h) = match &signal.details.physical {
        Some(SignalPosition::Inertial { x, y, z, hdg, .. }) => {
            let base = road_marker(road, signal.s, signal.t, 0., 0.)?.0;
            return Ok((Vec3::new(*x, *y, *z), normalize_angle(*hdg), *z - base.z));
        }
        Some(SignalPosition::Road {
            road: target,
            s,
            t,
            z_offset,
            h_offset,
            ..
        }) => (
            *roads
                .get(target.as_str())
                .ok_or_else(|| map_error(format!("Missing signal support road {target}")))?,
            *s,
            *t,
            *z_offset,
            *h_offset,
        ),
        None => (road, signal.s, signal.t, signal.z_offset, signal.h_offset),
    };
    let (position, heading) = road_marker(target, s, t, z, h + facing)?;
    Ok((position, heading, z))
}
