//! Local walking laws projected onto a directed path. Route choice and
//! non-penetration checks are shared so experiments can vary the law alone.
use crate::entity::PedestrianBehaviorState;
use crate::error::CoreError;
use crate::math::{Pose3, Vec3, normalize_angle};
use crate::road_layout::map_error;
use crate::simulation::{Pedestrian, RoadNetwork, WalkingPath, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PedestrianModel {
    CollisionFreeSpeed,
    SocialForce,
    #[default]
    MovaraNative,
}

/// A live instruction changes desired pace, independently of route and signals.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PedestrianPace {
    #[default]
    Auto,
    Walk,
    Run,
    Hold,
}

impl PedestrianPace {
    pub fn from_speed(mps: f64) -> Result<Self, CoreError> {
        if !(0.0..=12.).contains(&mps) {
            return Err(map_error("Choose a pedestrian speed between 0 and 12 m/s"));
        }
        Ok(if mps == 0. {
            Self::Hold
        } else if mps < 2. {
            Self::Walk
        } else {
            Self::Run
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::simulation) struct WalkMotion {
    pub velocity: Vec3,
    pub acceleration: Vec3,
    pub yaw_rate: f64,
}

impl Pedestrian {
    /// A sidestep or a last stride onto a landing does not necessarily
    /// follow the torso heading. Use the accepted footfall, not the
    /// requested distance along the navigation graph.
    pub(in crate::simulation) fn record_walk_motion(&mut self, from: &Self, dt: f64) {
        debug_assert_eq!(self.id, from.id);
        if self.accident.is_some() {
            self.walk.motion = None;
            return;
        }
        let difference =
            |a: Vec3, b: Vec3| Vec3::new((a.x - b.x) / dt, (a.y - b.y) / dt, (a.z - b.z) / dt);
        let v = difference(self.pose.position, from.pose.position);
        let previous = from.walk.motion.map_or_else(
            || crate::simulation::walking_velocity(from.pose, from.speed),
            |m| m.velocity,
        );
        self.walk.motion = Some(WalkMotion {
            velocity: v,
            acceleration: difference(v, previous),
            yaw_rate: normalize_angle(self.pose.yaw - from.pose.yaw) / dt,
        });
        self.speed = v.x.hypot(v.y).hypot(v.z);
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::simulation) struct Walker {
    pub backpack: Option<crate::entity::Backpack>,
    pub motion: Option<WalkMotion>,
    pub instruction: PedestrianPace,
    pub target_mps: Option<f64>,
    pub crossing_shift: f64,
    pub crossing_side_mps: f64,
    pub bypass: Option<super::walk_area::Bypass>,
    pub next_crossing: Option<(usize, f64, bool)>,
    pub journey: Option<super::navigation::Journey>,
    pub pace: f64,
    // Rotate through declared exits on repeated visits without touching traffic RNG.
    pub branch: u64,
    pub roaming: Option<crate::DeterministicRng>,
    // Distance still to walk before considering the crossing just left.
    pub last_crossing: Option<(u32, f64)>,
    pub turn_s: f64,
    pub blocked_s: f64,
    pub sidestep: Option<crate::Vec2>,
    pub enter_delay_s: f64,
}
impl Default for Walker {
    fn default() -> Self {
        Self {
            backpack: None,
            motion: None,
            journey: None,
            instruction: PedestrianPace::Auto,
            target_mps: None,
            crossing_shift: 0.,
            crossing_side_mps: 0.,
            next_crossing: None,
            bypass: None,
            last_crossing: None,
            pace: 1.35,
            branch: 0,
            roaming: None,
            turn_s: 0.0,
            blocked_s: 0.,
            sidestep: None,
            enter_delay_s: 0.0,
        }
    }
}

impl std::str::FromStr for PedestrianModel {
    type Err = CoreError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "MovaraNative" => Ok(Self::MovaraNative),
            "SocialForce" => Ok(Self::SocialForce),
            "CollisionFreeSpeed" => Ok(Self::CollisionFreeSpeed),
            _ => Err(crate::road_layout::parameter_error(
                "pedestrian_model",
                format!("unknown walking law {name:?}"),
            )),
        }
    }
}

impl PedestrianModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MovaraNative => "MovaraNative",
            Self::CollisionFreeSpeed => "CollisionFreeSpeed",
            Self::SocialForce => "SocialForce",
        }
    }

    pub(in crate::simulation) fn speed(
        self,
        v: f64,
        free: f64,
        gap: f64,
        leader: f64,
        dt: f64,
    ) -> f64 {
        // Distances are edge to edge. Contact is enforced by a separate sweep.
        let next = match self {
            Self::CollisionFreeSpeed => free.min(gap / 0.9),
            Self::SocialForce => {
                let repulsion = 2.1 * (-gap / 0.35).exp();
                let target = (free - 0.5 * repulsion).max(0.0);
                v + (target - v) * (1.0 - (-dt / 0.5).exp())
            }
            Self::MovaraNative => {
                let closing = (v - leader).max(0.0);
                let headway = 0.38 + v * 0.38 + 0.4 * closing;
                let target = free.min((leader + (gap - headway) / 0.8).max(0.0));
                let accel = if free > 1.45 { 3.5 } else { 1.7 };
                v + (target - v).clamp(-2.6 * dt, accel * dt)
            }
        };
        next.max(0.0).min(gap / dt)
    }
}

impl WalkingPath {
    pub(in crate::simulation) fn sidewalk(points: &[Vec3], width: f64) -> Result<Self, CoreError> {
        let mut path = Self::new(points)?;
        path.half_width = width * 0.5;
        path.offset = (path.half_width - 0.4).clamp(0.0, 0.43);
        Ok(path)
    }

    pub(super) fn half_width_at(&self, s: f64) -> f64 {
        if self.widths.is_empty() {
            return self.half_width;
        }
        let i = self
            .stations
            .partition_point(|&at| at <= s)
            .clamp(1, self.stations.len() - 1);
        let t =
            ((s - self.stations[i - 1]) / (self.stations[i] - self.stations[i - 1])).clamp(0., 1.);
        0.5 * (self.widths[i - 1] + t * (self.widths[i] - self.widths[i - 1]))
    }

    pub(super) fn offset_at(&self, s: f64) -> f64 {
        (self.half_width_at(s) - 0.4).clamp(0., 0.43)
    }

    pub(in crate::simulation) fn walk_pose(
        &self,
        s: f64,
        direction: f64,
    ) -> Result<Pose3, CoreError> {
        let mut pose = self.pose(s, direction)?;
        let (sin, cos) = pose.yaw.sin_cos();
        let offset = self.offset_at(s);
        pose.position.x += sin * offset;
        pose.position.y -= cos * offset;
        Ok(pose)
    }
}

impl RoadNetwork {
    pub fn validate_sidewalks(&self) -> Result<(), CoreError> {
        if self.sidewalk_keys.len() != self.view.sidewalks.len()
            || self.view.sidewalk_widths.len() != self.view.sidewalks.len()
            || self
                .view
                .sidewalk_widths
                .iter()
                .any(|w| !w.is_finite() || *w < 0.)
        {
            return Err(map_error(
                "expected one key and nonnegative width per sidewalk",
            ));
        }
        let point = |end: crate::simulation::SidewalkEnd| {
            self.view
                .sidewalks
                .get(end.path)
                .and_then(|points| {
                    if end.at_end {
                        points.last()
                    } else {
                        points.first()
                    }
                })
                .ok_or_else(|| map_error("unknown sidewalk endpoint"))
        };
        for &[a, b] in &self.sidewalk_links {
            let (p, q) = (point(a)?, point(b)?);
            if a == b || (p.z - q.z).abs() > 0.22 || (p.x - q.x).hypot(p.y - q.y) > 0.6 {
                return Err(map_error(format!(
                    "disconnected sidewalk endpoints {:?} and {:?}",
                    self.sidewalk_keys[a.path], self.sidewalk_keys[b.path]
                )));
            }
        }
        Ok(())
    }
}

/// Use declared topology first. Infer only between unclaimed endpoints.
pub(in crate::simulation) fn connect_sidewalks(
    network: &RoadNetwork,
) -> Result<Vec<WalkingPath>, CoreError> {
    let mut paths = Vec::new();
    let mut ends = BTreeMap::<(i64, i64), Vec<(usize, f64, Pose3)>>::new();
    for (i, points) in network.view.sidewalks.iter().enumerate() {
        let mut path = WalkingPath::sidewalk(points, network.view.sidewalk_widths[i])?;
        if let Some(widths) = network.sidewalk_profiles.get(&i)
            && widths.len() == path.points.len()
            && widths.iter().all(|w| w.is_finite() && *w >= 0.)
        {
            path.widths = widths.clone();
        }
        path.surface = network
            .view
            .road_surfaces
            .iter()
            .position(|s| s.kind == "sidewalk" && s.key == network.sidewalk_keys[i]);
        for (s, dir) in [(0.0, 1.0), (path.length(), -1.0)] {
            let pose = path.pose(s, dir)?;
            let p = pose.position;
            ends.entry((p.x.floor() as i64, p.y.floor() as i64))
                .or_default()
                .push((i, dir, pose));
        }
        paths.push(path);
    }
    let mut declared = vec![[false; 2]; paths.len()];
    for &[a, b] in &network.sidewalk_links {
        for (from, to) in [(a, b), (b, a)] {
            let side = usize::from(from.at_end);
            declared[from.path][side] = true;
            paths[from.path].exits[side].push((to.path, if to.at_end { -1. } else { 1. }));
        }
    }
    for (i, path) in paths.iter_mut().enumerate() {
        for (side, (s, dir)) in [(0.0, -1.0), (path.length(), 1.0)].into_iter().enumerate() {
            if declared[i][side] {
                continue;
            }
            let pose = path.pose(s, dir)?;
            let p = pose.position;
            let mut best = f64::INFINITY;
            for x in -1..=1 {
                for y in -1..=1 {
                    let cell = (
                        (p.x.floor() as i64).saturating_add(x),
                        (p.y.floor() as i64).saturating_add(y),
                    );
                    for &(j, out, q) in ends.get(&cell).into_iter().flatten() {
                        if i == j
                            || declared[j][usize::from(out < 0.)]
                            || (p.z - q.position.z).abs() > 0.22
                        {
                            continue;
                        }
                        let angle = normalize_angle(q.yaw - pose.yaw).abs();
                        let distance = (p.x - q.position.x).hypot(p.y - q.position.y);
                        let cost = distance + 0.4 * angle;
                        if angle <= 1.65 && distance <= 0.6 && cost < best {
                            path.exits[side] = vec![(j, out)];
                            best = cost;
                        }
                    }
                }
            }
        }
    }
    Ok(paths)
}

impl World {
    pub fn set_pedestrian_pace(&mut self, id: u64, pace: PedestrianPace) -> Result<(), CoreError> {
        self.set_walk_target(id, pace, None)
    }
    fn set_walk_target(
        &mut self,
        id: u64,
        pace: PedestrianPace,
        speed: Option<f64>,
    ) -> Result<(), CoreError> {
        let p = self
            .pedestrians
            .walkers
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| map_error("Unknown pedestrian"))?;
        if p.accident_contact_id().is_some()
            || matches!(p.behavior, PedestrianBehaviorState::SuddenCross { .. })
        {
            return Err(map_error("Pedestrian pace is controlled by an event"));
        }
        p.walk.instruction = pace;
        p.walk.target_mps = speed;
        if pace == PedestrianPace::Hold {
            p.speed = 0.;
            p.walk.motion = None;
        }
        Ok(())
    }
    /// Desired free speed. The walking model still handles acceleration and obstacles.
    pub fn set_pedestrian_speed(&mut self, id: u64, target_mps: f64) -> Result<(), CoreError> {
        let pace = PedestrianPace::from_speed(target_mps)?;
        self.set_walk_target(id, pace, Some(target_mps))
    }
    pub fn pedestrian_model(&self) -> PedestrianModel {
        self.config.pedestrian_model
    }

    pub fn set_pedestrian_model(&mut self, model: PedestrianModel) {
        if model != self.config.pedestrian_model {
            for p in &mut self.pedestrians.walkers {
                p.walk.motion = None;
                p.walk.sidestep = None;
                p.walk.blocked_s = 0.;
            }
        }
        self.config.pedestrian_model = model;
    }

    pub(in crate::simulation) fn walk_speed(
        &self,
        p: &Pedestrian,
        free: f64,
        dt: f64,
        group: &[usize],
    ) -> f64 {
        let mut gap = f64::INFINITY;
        let mut leader = 0.0;
        for &i in group {
            let other = &self.pedestrians.walkers[i];
            if other.id == p.id {
                continue;
            }
            let distance = match (p.behavior, other.behavior) {
                (
                    PedestrianBehaviorState::SidewalkWalk { .. },
                    PedestrianBehaviorState::SidewalkWalk { .. }
                    | PedestrianBehaviorState::WaitingAtCrosswalk { .. },
                ) if p.sidewalk_index == other.sidewalk_index && p.direction == other.direction => {
                    (other.s_along_path - p.s_along_path) * p.direction
                }
                (
                    PedestrianBehaviorState::Crossing {
                        crosswalk_id: a, ..
                    },
                    PedestrianBehaviorState::Crossing {
                        crosswalk_id: b, ..
                    },
                ) if a == b
                    && p.sidewalk_index == other.sidewalk_index
                    && (p.walk.crossing_shift - other.walk.crossing_shift).abs()
                        < 2. * Pedestrian::RADIUS =>
                {
                    other.s_along_path - p.s_along_path
                }
                _ => continue,
            };
            let space = (distance - 2.0 * Pedestrian::RADIUS - 0.04).max(0.0);
            if distance > 0.0 && space < gap {
                gap = space;
                leader = other.speed;
            }
        }
        self.pedestrian_model()
            .speed(p.speed, free, gap, leader, dt)
    }
}
