//! Destination routing over sidewalk seams and connected marked crossings.
use crate::error::CoreError;
use crate::road_layout::parameter_error;
use crate::simulation::{
    Pedestrian, PedestrianBehaviorState, PedestrianCrossing, WalkingPath, World,
};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BinaryHeap, sync::Arc};

/// Position in one compiled network. Station is 3D distance in polyline order.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidewalkPosition {
    pub sidewalk: usize,
    pub s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum WalkExit {
    Join,
    Crosswalk(usize),
    Destination,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct WalkLeg {
    pub from: SidewalkPosition,
    pub to_s: f64,
    pub exit: WalkExit,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WalkRoute {
    pub distance_m: f64,
    pub legs: Vec<WalkLeg>,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::simulation) struct Journey {
    legs: Arc<[WalkLeg]>,
    index: usize,
    pub arrived: bool,
    pub obstacle: Option<u64>,
    pub blocked: bool,
    pub surface: Option<super::walk_area::SurfaceRoute>,
    pub surfaces: Arc<[Option<super::walk_area::SurfaceRoute>]>,
}

impl Journey {
    pub fn current(&self) -> WalkLeg {
        self.legs[self.index]
    }
    pub fn advance(&mut self) -> WalkLeg {
        self.index += 1;
        self.surface = self.surfaces.get(self.index).cloned().flatten();
        self.current()
    }
}

#[derive(Debug, Clone, Copy)]
struct Link {
    entry: SidewalkPosition,
    landing: SidewalkPosition,
    exit: WalkExit,
    length: f64,
}

#[derive(Debug, Clone)]
pub(in crate::simulation) struct WalkGraph {
    links: Vec<Link>,
    outgoing: Vec<Vec<usize>>,
}

impl WalkGraph {
    pub fn new(
        paths: &[WalkingPath],
        crossings: &[Option<PedestrianCrossing>],
    ) -> Result<Self, CoreError> {
        let mut graph = Self {
            links: Vec::new(),
            outgoing: vec![Vec::new(); paths.len()],
        };
        let mut add = |link: Link| {
            graph.outgoing[link.entry.sidewalk].push(graph.links.len());
            graph.links.push(link);
        };
        let end = |sidewalk: usize, at_end: bool| SidewalkPosition {
            sidewalk,
            s: if at_end { paths[sidewalk].length() } else { 0. },
        };
        for (i, path) in paths.iter().enumerate() {
            for (side, exits) in path.exits.iter().enumerate() {
                let entry = end(i, side == 1);
                let a = path.pose(entry.s, 1.)?.position;
                for &(j, dir) in exits {
                    let landing = end(j, dir < 0.);
                    let b = paths[j].pose(landing.s, 1.)?.position;
                    add(Link {
                        entry,
                        landing,
                        exit: WalkExit::Join,
                        length: (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z),
                    });
                }
            }
        }
        for (id, crossing) in crossings.iter().enumerate() {
            let Some(crossing) = crossing else { continue };
            let [a, b] = crossing
                .sidewalks
                .map(|(sidewalk, s)| SidewalkPosition { sidewalk, s });
            for (entry, landing) in [(a, b), (b, a)] {
                add(Link {
                    entry,
                    landing,
                    exit: WalkExit::Crosswalk(id),
                    length: crossing.path_from(entry.sidewalk).length(),
                });
            }
        }
        Ok(graph)
    }

    // Each Dijkstra state is a landing, not an entire sidewalk. This preserves
    // multiple choices on one path and allows both directions from any station.
    // Carry the chosen geometry with each predecessor. Replaying geometry
    // after search can choose a different landing or do the same detour twice.
    pub(in crate::simulation) fn search<T: Default>(
        &self,
        from: SidewalkPosition,
        to: SidewalkPosition,
        mut evaluate: impl FnMut(
            Option<(SidewalkPosition, WalkExit)>,
            WalkLeg,
        ) -> Result<(f64, T), CoreError>,
    ) -> Result<Option<(WalkRoute, Vec<T>)>, CoreError> {
        let start = self.links.len();
        let mut distance = vec![f64::INFINITY; start + 1];
        let mut parts = Vec::new();
        parts.resize_with(start + 1, T::default);
        let mut previous = vec![start; start];
        distance[start] = 0.;
        let mut queue = BinaryHeap::from([Reverse((0_u64, start))]);
        let mut best = f64::INFINITY;
        let mut last = start;
        while let Some(Reverse((bits, i))) = queue.pop() {
            let cost = f64::from_bits(bits);
            if cost >= best {
                break;
            }
            if cost > distance[i] {
                continue;
            }
            let here = if i == start {
                from
            } else {
                self.links[i].landing
            };
            let arrival = self.links.get(i).map(|link| (link.entry, link.exit));
            if here.sidewalk == to.sidewalk {
                let (length, part) = evaluate(
                    arrival,
                    WalkLeg {
                        from: here,
                        to_s: to.s,
                        exit: WalkExit::Destination,
                    },
                )?;
                let total = cost + length;
                if total < best {
                    best = total;
                    last = i;
                    parts[start] = part;
                }
            }
            for &j in &self.outgoing[here.sidewalk] {
                let link = self.links[j];
                let lower = cost + link.length;
                if lower >= best || lower >= distance[j] {
                    continue;
                }
                let (length, part) = evaluate(
                    arrival,
                    WalkLeg {
                        from: here,
                        to_s: link.entry.s,
                        exit: link.exit,
                    },
                )?;
                let next = cost + length + link.length;
                if next < best && next < distance[j] {
                    distance[j] = next;
                    previous[j] = i;
                    parts[j] = part;
                    // Nonnegative finite f64 values have the same order as their bits.
                    queue.push(Reverse((next.to_bits(), j)));
                }
            }
        }
        if !best.is_finite() {
            return Ok(None);
        }
        let mut legs = Vec::new();
        let mut geometry = vec![std::mem::take(&mut parts[start])];
        let mut end = to.s;
        let mut exit = WalkExit::Destination;
        while last != start {
            let link = self.links[last];
            legs.push(WalkLeg {
                from: link.landing,
                to_s: end,
                exit,
            });
            end = link.entry.s;
            exit = link.exit;
            geometry.push(std::mem::take(&mut parts[last]));
            last = previous[last];
        }
        legs.push(WalkLeg {
            from,
            to_s: end,
            exit,
        });
        legs.reverse();
        geometry.reverse();
        Ok(Some((
            WalkRoute {
                distance_m: best,
                legs,
            },
            geometry,
        )))
    }
}

impl Pedestrian {
    pub fn destination(&self) -> Option<SidewalkPosition> {
        let leg = self.walk.journey.as_ref()?.legs.last()?;
        Some(SidewalkPosition {
            sidewalk: leg.from.sidewalk,
            s: leg.to_s,
        })
    }

    pub fn has_arrived(&self) -> bool {
        self.walk.journey.as_ref().is_some_and(|j| j.arrived)
    }
}

impl World {
    pub fn sidewalk_length(&self, index: usize) -> Option<f64> {
        self.map.sidewalks.get(index).map(WalkingPath::length)
    }

    pub fn pedestrian_route(
        &self,
        from: SidewalkPosition,
        to: SidewalkPosition,
    ) -> Result<WalkRoute, CoreError> {
        for p in [from, to] {
            if !self
                .sidewalk_length(p.sidewalk)
                .is_some_and(|length| (0.0..=length).contains(&p.s))
            {
                return Err(parameter_error(
                    "sidewalk_position",
                    format!("Invalid sidewalk position {p:?}"),
                ));
            }
        }
        self.map
            .walk_graph
            .search(from, to, |_, leg| Ok(((leg.from.s - leg.to_s).abs(), ())))?
            .map(|(route, _)| route)
            .ok_or_else(|| parameter_error("destination", "No connected pedestrian route"))
    }

    /// Assign a destination while on the sidewalk. None restores free walking.
    pub fn set_pedestrian_destination(
        &mut self,
        id: u64,
        to: Option<SidewalkPosition>,
    ) -> Result<(), CoreError> {
        let (index, from) = self.walk_start(id)?;
        let route = to.map(|to| self.pedestrian_route(from, to)).transpose()?;
        self.assign_walk(index, route, Vec::new());
        Ok(())
    }

    pub(in crate::simulation) fn walk_start(
        &self,
        id: u64,
    ) -> Result<(usize, SidewalkPosition), CoreError> {
        let index = self
            .pedestrians
            .walkers
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| parameter_error("pedestrian", format!("Unknown pedestrian {id}")))?;
        let p = &self.pedestrians.walkers[index];
        if self.ego.drives(id)
            || p.accident.is_some()
            || !matches!(
                p.behavior,
                PedestrianBehaviorState::SidewalkWalk { .. }
                    | PedestrianBehaviorState::WaitingAtCrosswalk { .. }
            )
        {
            return Err(parameter_error(
                "pedestrian",
                "Destination changes require a pedestrian on a sidewalk",
            ));
        }
        let from = SidewalkPosition {
            sidewalk: p.sidewalk_index,
            s: p.s_along_path,
        };
        Ok((index, from))
    }

    pub(in crate::simulation) fn assign_walk(
        &mut self,
        index: usize,
        route: Option<WalkRoute>,
        surfaces: Vec<Option<super::walk_area::SurfaceRoute>>,
    ) {
        let obstacle = self.environment.hazards.last().map(|h| h.id);
        Self::install_walk(
            &mut self.pedestrians.walkers[index],
            route,
            surfaces,
            obstacle,
        )
    }

    pub(in crate::simulation) fn install_walk(
        p: &mut Pedestrian,
        route: Option<WalkRoute>,
        surfaces: Vec<Option<super::walk_area::SurfaceRoute>>,
        obstacle: Option<u64>,
    ) {
        p.behavior = PedestrianBehaviorState::SidewalkWalk {
            waypoint_index: p.sidewalk_index,
        };
        p.walk.turn_s = 0.;
        p.walk.next_crossing = None;
        p.walk.bypass = None;
        p.walk.journey = route.map(|r| Journey {
            legs: r.legs.into(),
            index: 0,
            arrived: false,
            obstacle,
            blocked: false,
            surface: surfaces.first().cloned().flatten(),
            surfaces: surfaces.into(),
        });
    }
}
