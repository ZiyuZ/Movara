//! Revision-local bindings. Only source lane keys and source stations persist.
use super::*;
use movara_core::{
    LaneKey, SignalGroup,
    road_layout::{ApproachKey, CrossingOwner},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaneLocation {
    pub key: LaneKey,
    /// Absolute reference-line station on the authored road.
    pub station: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LaneInterval {
    pub source: LaneKey,
    pub physical: LaneKey,
    pub start: f64,
    pub end: f64,
    pub open_start: bool,
    pub open_end: bool,
    pub inner: LaneKey,
    pub outer: LaneKey,
    pub drive: Option<usize>,
    pub walk: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SignalBinding {
    pub controller: u64,
    pub group: SignalGroup,
}

#[derive(Debug, Serialize)]
pub struct ArmBinding {
    pub key: ApproachKey,
    pub station: f64,
    pub incoming: Vec<usize>,
    pub outgoing: Vec<usize>,
    pub sidewalks: Vec<usize>,
    pub crossing: Option<usize>,
    pub pedestrian_signal: Option<SignalBinding>,
    pub vehicle_signal: Option<SignalBinding>,
    pub controls: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MovementBinding {
    pub id: String,
    pub link: StreetLink,
    pub from: usize,
    pub to: usize,
    /// A prohibited movement retains its source contacts but has no drivable path.
    pub via: Option<usize>,
    pub manual: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct SceneTopology {
    pub intervals: Vec<LaneInterval>,
    pub boundaries: Vec<crate::BoundaryInterval>,
    /// Indexed by physical source lane. All distances follow its centerline.
    pub merge_windows: BTreeMap<usize, Vec<movara_core::road_network::MergeWindow>>,
    pub imported: BTreeMap<String, Vec<crate::ImportedMovement>>,
    pub arms: BTreeMap<String, Vec<ArmBinding>>,
    /// Approach groups in road space. Each leg can own an incoming and
    /// outgoing carriageway with different lane and source identifiers.
    pub legs: BTreeMap<String, Vec<Vec<usize>>>,
    pub movements: BTreeMap<String, Vec<MovementBinding>>,
}

impl LaneInterval {
    fn from_surface(
        s: &movara_core::road_network::RoadSurface,
        road: &RoadSpec,
        span: Option<&RoadSpan>,
        drive: Option<usize>,
        walk: Option<usize>,
    ) -> Self {
        let k = &s.key;
        let origin =
            |key: &LaneKey, mark| span.map_or_else(|| key.clone(), |sp| sp.origin(key, mark));
        let station = |local: f64| {
            let s = road.lane_sections[k.section_index].s + local;
            span.map_or(s, |sp| sp.station(s))
        };
        let last = s.stations.len() - 1;
        let zero = |i: usize| {
            let a = s.inner_boundary[i];
            let b = s.outer_boundary[i];
            (a.x - b.x).hypot(a.y - b.y) < 1e-7
        };
        let mut inner = k.clone();
        inner.lane_id -= k.lane_id.signum();
        Self {
            source: origin(k, false),
            physical: k.clone(),
            start: station(s.stations[0]),
            end: station(s.stations[last]),
            open_start: zero(0),
            open_end: zero(last),
            inner: origin(&inner, true),
            outer: origin(k, s.kind != "sidewalk"),
            drive,
            walk,
        }
    }
}

impl ArmBinding {
    fn new(
        key: &ApproachKey,
        at: f64,
        road: &RoadSpec,
        net: &RoadNetwork,
        crossing: Option<usize>,
    ) -> Self {
        let pedestrian_signal = crossing.and_then(|idx| {
            let c = &net.crosswalks[idx];
            Some(SignalBinding {
                controller: c.signal_junction_id?,
                group: c.signal_group,
            })
        });
        Self {
            key: key.clone(),
            station: at,
            incoming: vec![],
            outgoing: vec![],
            sidewalks: vec![],
            crossing,
            pedestrian_signal,
            vehicle_signal: None,
            controls: road
                .signals
                .iter()
                .filter(|s| s.approach.as_ref() == Some(key))
                .map(|s| s.id.clone())
                .collect(),
        }
    }
}

impl SceneTopology {
    pub(super) fn new(
        source: &RoadLayout,
        layout: &RoadLayout,
        spans: &BTreeMap<String, RoadSpan>,
        net: Option<&RoadNetwork>,
    ) -> Result<Self, CoreError> {
        let mut out = Self::default();
        let Some(net) = net else { return Ok(out) };
        out.merge_windows = net.merge_windows()?;
        for (original, j) in source.junctions.iter().zip(&layout.junctions) {
            out.imported
                .insert(j.id.clone(), crate::imported_movements(net, j, original)?);
        }
        for j in layout
            .junctions
            .iter()
            .skip(source.junctions.len())
            .filter(|j| j.direct)
        {
            out.imported
                .insert(j.id.clone(), crate::imported_movements(net, j, j)?);
        }
        let roads: BTreeMap<_, _> = layout.roads.iter().map(|r| (&r.id, r)).collect();
        let driving: BTreeMap<_, _> = net
            .driving_lanes
            .iter()
            .map(|l| (&l.key, l.index))
            .collect();
        let walks: BTreeMap<_, _> = net
            .sidewalk_keys
            .iter()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        let crossings: BTreeMap<_, _> = net
            .crosswalks
            .iter()
            .enumerate()
            .filter_map(|(i, c)| match &c.owner {
                Some(CrossingOwner::Approach(a)) => Some((a, i)),
                _ => None,
            })
            .collect();
        let mut contacts = BTreeMap::new();
        for s in &net.road_surfaces {
            let k = &s.key;
            let road = roads[&k.road_id];
            let span = spans.get(&k.road_id);
            let interval = LaneInterval::from_surface(
                s,
                road,
                span,
                driving.get(k).copied(),
                walks.get(k).copied(),
            );
            if let Some(span) = span {
                for (i, arm) in span.approaches.iter().enumerate() {
                    let Some(key) = arm else { continue };
                    let (at, open) = if i == 0 {
                        (interval.start, interval.open_start)
                    } else {
                        (interval.end, interval.open_end)
                    };
                    if open || (at - if i == 0 { span.start } else { span.end }).abs() > 1e-6 {
                        continue;
                    }
                    let group = out.arms.entry(key.junction.clone()).or_default();
                    let pos = group.iter().position(|a| a.key == *key).unwrap_or_else(|| {
                        let crossing = crossings.get(key).copied();
                        group.push(ArmBinding::new(key, at, road, net, crossing));
                        group.len() - 1
                    });
                    let arm = &mut group[pos];
                    if let Some(w) = interval.walk {
                        arm.sidewalks.push(w)
                    }
                    if let Some(d) = interval.drive {
                        let l = &net.driving_lanes[d];
                        if l.bicycle_only {
                            continue;
                        }
                        let incoming = (l.road_s_direction > 0.) == (i == 1);
                        contacts.insert((&key.junction, &k.road_id, k.lane_id, incoming), d);
                        if incoming {
                            arm.incoming.push(d);
                            if let (Some(controller), Some(group)) =
                                (l.signal_junction_id, l.signal_group)
                            {
                                arm.vehicle_signal = Some(SignalBinding { controller, group });
                            }
                        } else {
                            arm.outgoing.push(d)
                        }
                    }
                }
            }
            out.intervals.push(interval);
        }
        for (id, arms) in &out.arms {
            let mut legs = BTreeMap::new();
            for (index, arm) in arms.iter().enumerate() {
                let k = &arm.key;
                let (road, side) = source
                    .divided_roads
                    .iter()
                    .find(|c| c.reverse == k.road)
                    .map_or((&k.road, k.side), |c| (&c.forward, -k.side));
                legs.entry((road, k.visit, side))
                    .or_insert_with(Vec::new)
                    .push(index);
            }
            out.legs.insert(id.clone(), legs.into_values().collect());
        }
        for j in layout
            .junctions
            .iter()
            .filter(|j| out.arms.contains_key(&j.id))
        {
            let paths = out.movements.entry(j.id.clone()).or_default();
            for c in &j.connections {
                let r = roads[&c.connecting_road];
                let lane = &r.lane_sections[0].right[0];
                let contact = |road: &String, id: Option<i32>, incoming| {
                    let fail = || invalid(format!("Missing lane contact on {road} at {}", j.id));
                    contacts
                        .get(&(&j.id, road, id.ok_or_else(fail)?, incoming))
                        .copied()
                        .ok_or_else(fail)
                };
                let dst = &r.successor.as_ref().unwrap().element_id;
                let from = contact(&c.incoming_road, lane.predecessors.unique(), true)?;
                let to = contact(dst, lane.successors.unique(), false)?;
                let via = if lane.lane_type == "driving" {
                    Some(
                        *driving
                            .get(&LaneKey {
                                opposite: false,
                                road_id: r.id.clone(),
                                section_index: 0,
                                lane_id: lane.id,
                            })
                            .ok_or_else(|| invalid("Missing junction path"))?,
                    )
                } else {
                    None
                };
                let link = StreetLink {
                    from: spans[&c.incoming_road].road.clone(),
                    to: spans[dst].road.clone(),
                    lane: net.driving_lanes[from].key.lane_id,
                    target: net.driving_lanes[to].key.lane_id,
                    visits: c.visits,
                };
                paths.push(MovementBinding {
                    id: c.id.clone(),
                    link,
                    from,
                    to,
                    via,
                    manual: c.id.contains(":manual"),
                });
            }
        }
        out.boundaries = crate::boundary::boundaries(&out.intervals, net);
        // The opposite traversal has its own route key but shares both boundaries.
        let mut opposite = Vec::new();
        for i in &out.intervals {
            let mut key = i.physical.clone();
            key.opposite = true;
            if let Some(&index) = driving.get(&key) {
                let mut other = i.clone();
                other.source.opposite = true;
                other.drive = Some(index);
                opposite.push(other);
            }
        }
        out.intervals.extend(opposite);
        Ok(out)
    }

    /// At a seam both touching pieces are valid, except a zero-width tip.
    pub fn at<'a>(&'a self, location: &'a LaneLocation) -> impl Iterator<Item = &'a LaneInterval> {
        self.intervals.iter().filter(move |i| {
            let s = location.station;
            i.source == location.key
                && i.start < i.end
                && (s > i.start || (s == i.start && !i.open_start))
                && (s < i.end || (s == i.end && !i.open_end))
        })
    }
}

impl SceneBuild {
    /// Fewest directed segments, following the same approach gates as traffic.
    /// Includes required advance merges but no discretionary lane changes.
    pub fn motor_path(
        &self,
        from: &LaneLocation,
        to: &LaneLocation,
    ) -> Result<Option<Vec<usize>>, CoreError> {
        let net = self
            .network
            .as_ref()
            .ok_or_else(|| invalid("No traffic network"))?;
        let lanes = |loc: &LaneLocation| -> Result<Vec<(usize, f64)>, CoreError> {
            let mut matches = vec![];
            for d in self.topology.at(loc).filter_map(|i| i.drive) {
                let lane = &net.driving_lanes[d];
                if lane.bicycle_only || lane.is_junction_lane {
                    continue;
                }
                let origin = self
                    .spans
                    .get(&lane.key.road_id)
                    .map_or(0., |span| span.start);
                matches.push((d, lane.lane_station(loc.station - origin)?));
            }
            if matches.is_empty() {
                return Err(invalid(format!(
                    "No motor lane {} ({}) at {} m",
                    loc.key.road_id, loc.key.lane_id, loc.station
                )));
            }
            Ok(matches)
        };
        let goals = lanes(to)?;
        #[derive(Clone, Copy)]
        struct Visit {
            lane: usize,
            approach: Option<usize>,
            station: f64,
            parent: Option<usize>,
        }
        let mut visits = vec![];
        let mut earliest = BTreeMap::new();
        for (lane, station) in lanes(from)? {
            earliest.insert((lane, None), station);
            visits.push(Visit {
                lane,
                station,
                approach: None,
                parent: None,
            });
        }
        // Breadth first, retaining the actual station after lateral motion.
        // A real circuit can revisit the same lane further upstream. Keep
        // parent pointers per visit so that the return leg survives pruning.
        let mut index = 0;
        while index < visits.len() {
            let Visit {
                lane: d,
                approach,
                station,
                ..
            } = visits[index];
            let lane = &net.driving_lanes[d];
            if goals.iter().any(|&(goal, end)| goal == d && station <= end) {
                let mut path = vec![];
                let mut cursor = Some(index);
                while let Some(i) = cursor {
                    path.push(visits[i].lane);
                    cursor = visits[i].parent;
                }
                path.reverse();
                return Ok(Some(path));
            }
            let merge = self.topology.merge_windows.get(&d).and_then(|windows| {
                windows
                    .iter()
                    .find_map(|w| w.arrival(net, d, station).map(|s| (w.target, s)))
            });
            for (next, arrival) in net
                .motor_successors_from(lane, approach)
                .map(|next| (next, 0.))
                .chain(merge)
            {
                let gate = net.next_approach(approach, d, next);
                let best = earliest.entry((next, gate)).or_insert(f64::INFINITY);
                if arrival < *best {
                    *best = arrival;
                    visits.push(Visit {
                        lane: next,
                        approach: gate,
                        station: arrival,
                        parent: Some(index),
                    });
                }
            }
            index += 1;
        }
        Ok(None)
    }
}
