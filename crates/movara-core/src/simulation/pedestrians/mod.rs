//! Sidewalk and crosswalk topology, pedestrian navigation, and crossing clearance.
mod avoidance;
mod crossing;
pub(super) mod navigation;
pub(super) mod pickup;
mod plaza;
mod sidewalk;
mod step;
mod sudden;
pub(super) mod walk_area;
pub(super) mod walking;
mod yielding;

use super::spatial::Neighborhood;
pub(super) use crossing::connect_crosswalk;

use std::f64::consts::PI;

use crate::contact::footprints_overlap;
use crate::entity::{Footprint, PedestrianBehaviorState};
use crate::error::CoreError;
use crate::math::{DeterministicRng, Pose3, Vec3, normalize_angle};
use crate::road_layout::map_error;
use crate::signal::{SignalColor, SignalGroup};

use super::geometry::{blend_point, sample_segment_pose};
use super::{
    CROSS_LANE_RANGE_M, CompiledMap, Pedestrian, Vehicle, World, are_vertically_separated,
};
use crate::signal::JunctionSignalController;

pub(super) const CROSS_LANE_MARGIN_M: f64 = 1.8;

// A rider with a foot down can turn either way. Leave the half diagonal of
// the bicycle free until the handlebars and rear wheel have swept past.
fn rider_pivot_radius() -> f64 {
    crate::entity::CYCLIST_LENGTH.hypot(crate::entity::CYCLIST_WIDTH) / 2.
        + Pedestrian::RADIUS
        + 0.045
}

impl Pedestrian {
    pub(super) fn overlaps_vehicle(
        &self,
        pose: Pose3,
        vehicle: &Vehicle,
        config: super::WorldConfig,
    ) -> bool {
        let (length, width, height) = vehicle.dimensions(config);
        !are_vertically_separated(
            pose.position.z,
            self.height(),
            vehicle.pose.position.z,
            height,
        ) && footprints_overlap(
            self.footprint(),
            pose,
            Footprint::Rectangle { length, width },
            vehicle.pose,
        )
    }

    pub fn pace_instruction(&self) -> super::PedestrianPace {
        self.walk.instruction
    }
    pub fn preferred_pace(&self) -> f64 {
        self.walk.target_mps.unwrap_or(match self.walk.instruction {
            super::PedestrianPace::Hold => 0.,
            super::PedestrianPace::Walk => 1.35,
            super::PedestrianPace::Run => Self::RUN_SPEED,
            super::PedestrianPace::Auto => self.walk.pace,
        })
    }
    pub fn accident_contact_id(&self) -> Option<crate::entity::ContactId> {
        self.accident
    }
    pub const RADIUS: f64 = crate::network::walk::RADIUS;
    pub const HEIGHT: f64 = 1.7;
    const RUN_SPEED: f64 = 3.05;
    const GAIT_ACCEL: f64 = 3.5;

    pub(super) fn is_sidewalk_cyclist(&self) -> bool {
        self.cyclist
    }

    pub(super) fn footprint(&self) -> Footprint {
        if self.cyclist {
            Footprint::Rectangle {
                length: crate::entity::CYCLIST_LENGTH,
                width: crate::entity::CYCLIST_WIDTH,
            }
        } else {
            Footprint::Circle {
                radius: Self::RADIUS,
            }
        }
    }

    pub(super) fn height(&self) -> f64 {
        if self.cyclist {
            crate::entity::CYCLIST_HEIGHT
        } else {
            Self::HEIGHT
        }
    }

    pub(super) fn overlaps_user(&self, pose: Pose3, other: &Self) -> bool {
        !are_vertically_separated(
            pose.position.z,
            self.height(),
            other.pose.position.z,
            other.height(),
        ) && footprints_overlap(self.footprint(), pose, other.footprint(), other.pose)
    }
}

fn sudden_cross_priority(ego: Pose3, position: Vec3) -> (bool, f64) {
    let (sin, cos) = ego.yaw.sin_cos();
    let dx = position.x - ego.position.x;
    let dy = position.y - ego.position.y;
    let forward = dx * cos + dy * sin;
    (
        !(12.0..=48.0).contains(&forward) || (dy * cos - dx * sin).abs() > 12.0,
        dx.hypot(dy),
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SuddenCrossing {
    start: Vec3,
    pub(super) end: Vec3,
    sidewalk: usize,
    station: f64,
    length: f64,
    progress: f64,
}

impl SuddenCrossing {
    pub(super) fn heading(self) -> f64 {
        (self.end.y - self.start.y).atan2(self.end.x - self.start.x)
    }
}

use super::WalkingPath;
#[derive(Debug, Clone)]
pub(super) struct PedestrianCrossing {
    pub(super) sidewalks: [(usize, f64); 2],
    path: WalkingPath,
    /// Independent stationing matters on a curve. Walking on the outside takes longer.
    directed: [WalkingPath; 2],
    offset: f64,
    pub(super) half_width: f64,
    headings: [f64; 2],
    group: SignalGroup,
    junction_id: Option<u64>,
}

impl PedestrianCrossing {
    // Use one footprint for a pedestrian's admission decision and a
    // driver's estimate of whether a waiting walker can enter.
    pub(super) fn occupied_by(&self, body: super::lateral::Body) -> bool {
        let first = self.path.points[0];
        let reach = self.path.length()
            + 2. * Pedestrian::RADIUS
            + self.offset
            + 0.5 * (body.length + body.width);
        if (first.x - body.pose.position.x).abs() > reach
            || (first.y - body.pose.position.y).abs() > reach
        {
            return false;
        }
        self.path.points.windows(2).any(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            !are_vertically_separated(
                a.z.min(b.z),
                Pedestrian::HEIGHT + (a.z - b.z).abs(),
                body.pose.position.z,
                body.height,
            ) && footprints_overlap(
                Footprint::Rectangle {
                    length: dx.hypot(dy) + 2. * Pedestrian::RADIUS,
                    width: 2. * (Pedestrian::RADIUS + self.offset),
                },
                Pose3 {
                    position: blend_point(a, b, 0.5),
                    yaw: dy.atan2(dx),
                    ..Pose3::default()
                },
                Footprint::Rectangle {
                    length: body.length,
                    width: body.width,
                },
                body.pose,
            )
        })
    }

    pub(super) fn path_from(&self, sidewalk: usize) -> &WalkingPath {
        &self.directed[usize::from(self.sidewalks[1].0 == sidewalk)]
    }

    fn entrance(&self, sidewalk: usize) -> Result<Pose3, CoreError> {
        let mut pose = self.path_from(sidewalk).pose(0., 1.)?;
        pose.yaw = self.heading(sidewalk == self.sidewalks[0].0, true);
        Ok(pose)
    }

    fn heading(&self, from_start: bool, entry: bool) -> f64 {
        normalize_angle(
            self.headings[usize::from(from_start != entry)] + if from_start { 0. } else { PI },
        )
    }

    pub(super) fn color(&self, signals: &JunctionSignalController) -> SignalColor {
        self.junction_id.map_or_else(
            || {
                signals
                    .group_override(self.group)
                    .unwrap_or(SignalColor::Green)
            },
            |id| signals.walk_color(id, self.group),
        )
    }

    fn green_expiring(&self, signals: &JunctionSignalController, distance: f64, pace: f64) -> bool {
        signals.group_override(self.group).is_none()
            && self
                .junction_id
                .and_then(|id| signals.remaining_s(id))
                .is_some_and(|remaining| remaining < (distance / pace + 0.5).max(3.0))
    }
}

fn turn_toward(from: f64, to: f64, dt: f64) -> f64 {
    normalize_angle(from + normalize_angle(to - from).clamp(-3.2 * dt, 3.2 * dt))
}

fn swept_walk_overlap(from: Pose3, to: Pose3, other: Pose3) -> bool {
    let a = from.position;
    let b = to.position;
    let c = other.position;
    let diameter = 2. * Pedestrian::RADIUS;
    if c.x < a.x.min(b.x) - diameter
        || c.x > a.x.max(b.x) + diameter
        || c.y < a.y.min(b.y) - diameter
        || c.y > a.y.max(b.y) + diameter
    {
        return false;
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let t =
        (((c.x - a.x) * dx + (c.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0.0, 1.0);
    let q = blend_point(a, b, t);
    (q.x - c.x).hypot(q.y - c.y) < 2.0 * Pedestrian::RADIUS
        && !are_vertically_separated(q.z, Pedestrian::HEIGHT, c.z, Pedestrian::HEIGHT)
}

impl World {
    /// Planned walking line, including the approaches and directional offset of each crossing.
    /// Local avoidance and waiting can change the pedestrian's actual position.
    pub fn pedestrian_route_preview(
        &self,
        from: super::SidewalkPosition,
        to: super::SidewalkPosition,
    ) -> Result<(super::WalkRoute, Vec<Vec3>), CoreError> {
        let route = self.pedestrian_route(from, to)?;
        let line = self.walking_line(&route.legs)?;
        Ok((route, line))
    }

    pub(super) fn walking_line(&self, legs: &[super::WalkLeg]) -> Result<Vec<Vec3>, CoreError> {
        let mut line = Vec::new();
        for (index, leg) in legs.iter().enumerate() {
            let sidewalk = &self.map.sidewalks[leg.from.sidewalk];
            let (a, b) = (leg.from.s, leg.to_s);
            let dir = if b < a { -1. } else { 1. };
            let first = line.len();
            let arrival =
                index > 0 && matches!(legs[index - 1].exit, super::WalkExit::Crosswalk(_));
            let departing = matches!(leg.exit, super::WalkExit::Crosswalk(_));
            line.push(sidewalk.walk_pose(a.min(b), dir)?.position);
            for &s in &sidewalk.stations {
                if a.min(b) < s && s < a.max(b) {
                    line.push(sidewalk.walk_pose(s, dir)?.position);
                }
            }
            line.push(sidewalk.walk_pose(a.max(b), dir)?.position);
            if b < a {
                line[first..].reverse();
            }
            // Keep one continuous approach to the directed landing. The graph
            // station is for routing only and can lie beyond the actual turn.
            if arrival || departing {
                let start = sidewalk.walk_pose(a, dir)?.position;
                let end = sidewalk.walk_pose(b, dir)?.position;
                let mut approach = line.split_off(first);
                approach.retain(|q| {
                    (!arrival || (q.x - start.x).hypot(q.y - start.y) > 1.2)
                        && (!departing || (q.x - end.x).hypot(q.y - end.y) > 1.2)
                });
                if !arrival && approach.is_empty() {
                    approach.push(start)
                }
                if !departing && approach.is_empty() {
                    approach.push(end)
                }
                line.extend(approach);
            }
            if let super::WalkExit::Crosswalk(id) = leg.exit {
                let crossing = self.map.pedestrian_crossings[id]
                    .as_ref()
                    .expect("walk graph contains only connected crossings");
                line.extend_from_slice(&crossing.path_from(leg.from.sidewalk).points);
            }
        }
        line.dedup();
        Ok(line)
    }
}

pub(super) enum WalkerPlacement<'a> {
    Roaming,
    Sidewalk,
    Plaza { scheduled: &'a [bool] },
}

pub(super) fn spawn_pedestrians(
    sidewalks: &[WalkingPath],
    map: &CompiledMap,
    seed: u64,
    next_id: &mut u64,
    requested: Option<usize>,
    placement: WalkerPlacement<'_>,
    mut people: Vec<Pedestrian>,
) -> Result<Vec<Pedestrian>, CoreError> {
    let crossings = match placement {
        WalkerPlacement::Plaza { .. } => &[][..],
        _ => &map.pedestrian_crossings,
    };
    if u32::try_from(crossings.len()).is_err() {
        return Err(map_error("too many crosswalks"));
    }
    let mut rng = DeterministicRng::from_seed_and_entity(seed, u64::MAX);
    let mut candidates = Vec::new();
    let ambient = matches!(placement, WalkerPlacement::Roaming);
    for (index, sidewalk) in sidewalks.iter().enumerate() {
        // Short protected landings on divider walls may carry a zebra
        // across the road, but the intervening maintenance strip can
        // be narrower than one pedestrian. Do not seed walkers there.
        if sidewalk.half_width < Pedestrian::RADIUS {
            continue;
        }
        // A single-file island has no passing space. Even an idle
        // queue strip must stay clear for incoming bus passengers.
        if let WalkerPlacement::Plaza { scheduled } = placement
            && (scheduled[index] || sidewalk.half_width < 2. * Pedestrian::RADIUS)
        {
            continue;
        }
        if sidewalk.length() >= 6.0 {
            let entrance = crossings
                .iter()
                .flatten()
                .flat_map(|crossing| crossing.sidewalks)
                .find(|&(sidewalk_index, _)| sidewalk_index == index)
                .map(|(_, station)| station);
            // Distribute ambient pedestrians along the whole network. Scripted
            // populations retain the preferred crossing entrances for scenarios.
            let entrance = entrance.filter(|_| !ambient || rng.next_f64() < 0.25);
            candidates.push((
                !ambient && entrance.is_none(),
                rng.next_u64(),
                index,
                entrance,
            ));
        }
    }
    candidates.sort_unstable_by_key(|&(unconnected, rank, index, _)| (unconnected, rank, index));
    // Keep the original preference for crossings, then populate long paths
    // in rounds. Disjoint slots permit more than one person on a sidewalk.
    let length: f64 = candidates
        .iter()
        .map(|&(_, _, i, _)| sidewalks[i].length())
        .sum();
    let target = requested
        .unwrap_or_else(|| ((length / 120.0).ceil() as usize).max(candidates.len().min(10)));
    let reserved = people.len();
    let mut round = 0usize;
    while people.len() - reserved < target {
        let mut has_room = false;
        for &(_, _, index, entrance) in &candidates {
            if people.len() - reserved >= target {
                break;
            }
            let path = &sidewalks[index];
            let length = path.length();
            if (round as f64) * 1.6 + 1.0 >= length {
                continue;
            }
            has_room = true;
            let prefer_forward = rng.next_f64() < 0.5;
            let (station, direction) = if let Some(stop) = entrance.filter(|_| round == 0) {
                let dir = if length - stop < 1.0 || (stop >= 1.0 && prefer_forward) {
                    1.0
                } else {
                    -1.0
                };
                let space = if dir > 0.0 { stop } else { length - stop };
                (stop - dir * rng.next_range_f64(1.0, 4.0).min(space), dir)
            } else {
                let station = if round == 0 {
                    rng.next_range_f64(0.5, length - 0.5)
                } else {
                    round as f64 * 1.6
                };
                (
                    station,
                    if prefer_forward || path.offset < Pedestrian::RADIUS {
                        1.0
                    } else {
                        -1.0
                    },
                )
            };
            let pose = path.walk_pose(station, direction)?;
            let mut person = Pedestrian {
                planned: None,
                accident: None,
                id: *next_id,
                pose,
                speed: 0.0,
                running: false,
                behavior: PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: index,
                },
                sidewalk_index: index,
                s_along_path: station,
                direction,
                sudden_cross: None,
                cyclist: false,
                walk: Default::default(),
            };
            if map
                .static_overlap(pose, person.footprint(), person.height())
                .is_some()
                || people.iter().any(|other| person.overlaps_user(pose, other))
            {
                continue;
            }
            let mut profile = DeterministicRng::from_seed_and_entity(seed ^ 0x7761_6c6b, person.id);
            person.walk.pace = profile.next_range_f64(1.20, 1.45);
            if ambient {
                person.walk.roaming = Some(profile);
            }
            person.speed = person.walk.pace;
            people.push(person);
            *next_id += 1;
        }
        if !has_room {
            break;
        }
        round += 1;
    }
    if requested.is_some() && people.len() - reserved < target {
        return Err(map_error(format!(
            "only {} safe pedestrian slots for {target} requested walkers",
            people.len() - reserved
        )));
    }
    Ok(people)
}
