//! Continuous lateral choice inside the bicycle or shared lane. Positive offsets are left.
mod interaction;

use super::traffic::Occupant;
use super::{CoreError, DeterministicRng, DirectedLane, Pose3, Vehicle, World, map_error};
use crate::entity::{CYCLIST_LENGTH as LENGTH, CYCLIST_WIDTH as WIDTH};
use crate::math::normalize_angle;
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CyclingPolicy {
    /// Shares of shared, electric and delivery bikes. The remainder is private pedal bikes.
    pub shared: f64,
    pub electric: f64,
    pub delivery: f64,
    pub speed_scale: f64,
    pub variation: f64,
    pub gap_scale: f64,
    pub lateral_freedom: f64,
    pub overtaking: f64,
    pub filtering: f64,
    pub companionship: f64,
    pub borrowing: f64,
    pub sidewalk: f64,
    pub sidewalk_reverse: f64,
    pub red_gap_fraction: f64,
}
impl Default for CyclingPolicy {
    fn default() -> Self {
        Self {
            shared: 0.23,
            electric: 0.42,
            delivery: 0.12,
            speed_scale: 1.,
            variation: 0.55,
            gap_scale: 1.,
            lateral_freedom: 0.9,
            overtaking: 0.72,
            filtering: 0.65,
            companionship: 0.28,
            borrowing: 0.48,
            sidewalk: 0.08,
            sidewalk_reverse: 0.,
            red_gap_fraction: 0.,
        }
    }
}
impl CyclingPolicy {
    pub(super) fn validate(&self) -> Result<(), CoreError> {
        if ![
            self.shared,
            self.electric,
            self.delivery,
            self.variation,
            self.lateral_freedom,
            self.overtaking,
            self.filtering,
            self.companionship,
            self.borrowing,
            self.sidewalk,
            self.sidewalk_reverse,
            self.red_gap_fraction,
        ]
        .iter()
        .all(|p| (0.0..=1.).contains(p))
            || self.shared + self.electric + self.delivery > 1. + 1e-9
        {
            return Err(map_error("Check cycling probabilities and vehicle mix"));
        }
        if !(0.6..=1.4).contains(&self.speed_scale) || !(0.6..=1.8).contains(&self.gap_scale) {
            return Err(map_error("Check cycling speed and gap factors"));
        }
        Ok(())
    }
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CycleKind {
    Bicycle,
    SharedBike,
    ElectricBike,
    DeliveryBike,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RidingAction {
    Riding,
    Following,
    Passing,
    Filtering,
    Detouring,
    Waiting,
    CrossingOnRed,
    RidingTogether,
}
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RiderSnapshot {
    pub kind: CycleKind,
    pub desired_speed_mps: f64,
    pub offset_m: f64,
    pub action: RidingAction,
    /// Reciprocal companion on this segment, when riding as a pair.
    pub companion_id: Option<u64>,
    /// The left edge of the bicycle occupies part of the next motor lane.
    pub borrowing: bool,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PathRide {
    pub index: usize,
    pub direction: f64,
    pub crossing: Option<super::pedestrians::SuddenCrossing>,
    pub behavior: crate::entity::PedestrianBehaviorState,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Rider {
    #[serde(skip)]
    pub path: Option<PathRide>,
    pub snapshot: RiderSnapshot,
    home: f64,
    goal: f64,
    slope: f64,
    gap: f64,
    accel: f64,
    pass: bool,
    filter: bool,
    pub red_gap: bool,
    pub reaction: f64,
    pub setback: f64,
    social: bool,
    borrow: bool,
    pace: f64,
    hold_until: f64,
}

fn limit(lane: &DirectedLane, s: f64) -> f64 {
    if lane.widths.is_empty() {
        return 0.;
    }
    let i = lane
        .stations
        .partition_point(|&a| a < s)
        .min(lane.widths.len() - 1);
    (lane.widths[i].min(lane.widths[i.saturating_sub(1)]) * 0.5 - WIDTH * 0.5 - 0.08).max(0.)
}
impl Rider {
    pub(super) fn rejoin(&mut self, lane: &DirectedLane, s: f64, center: Pose3, pose: Pose3) {
        self.path = None;
        self.align(center, pose);
        self.update_overlap(lane, s);
    }

    pub(super) fn align(&mut self, center: Pose3, pose: Pose3) {
        let (sy, cy) = center.yaw.sin_cos();
        self.snapshot.offset_m =
            (pose.position.y - center.position.y) * cy - (pose.position.x - center.position.x) * sy;
        self.slope = (pose.yaw - center.yaw).tan().clamp(-0.75, 0.75);
        self.goal = if self.path.is_some() {
            0.
        } else {
            self.snapshot.offset_m
        };
        self.snapshot.borrowing = false;
        self.snapshot.companion_id = None;
        self.snapshot.action = RidingAction::Riding;
        self.hold_until = 0.;
        self.pace = self.snapshot.desired_speed_mps;
    }

    pub(super) fn new(
        seed: u64,
        id: u64,
        p: CyclingPolicy,
        lane: Option<&DirectedLane>,
        s: f64,
    ) -> Self {
        let mut rng = DeterministicRng::from_seed_and_entity(seed, id);
        let mut u = || rng.next_range_f64(0., 1.);
        let draw = u();
        let (kind, pace, accel, bias) = if draw < p.delivery {
            (CycleKind::DeliveryBike, 7.1, 1.95, 0.23)
        } else if draw < p.delivery + p.electric {
            (CycleKind::ElectricBike, 6.1, 1.7, 0.08)
        } else if draw < p.delivery + p.electric + p.shared {
            (CycleKind::SharedBike, 3.65, 0.95, -0.1)
        } else {
            (CycleKind::Bicycle, 4.65, 1.2, 0.)
        };
        let style = (u() + u() - 1.) * p.variation;
        let speed = (pace * p.speed_scale * (1. + style * 0.46))
            .clamp(2., crate::entity::CYCLIST_MAX_SPEED);
        let home = if lane.is_none_or(|l| l.bicycle_only) {
            (2. * u() - 1.) * p.lateral_freedom
        } else {
            -0.68 + (u() - 0.5) * 0.54 * p.lateral_freedom
        };
        let offset = lane.map_or(0., |l| home * limit(l, s));
        let tendency = |q: f64| (q + 4. * q * (1. - q) * (bias + style * 0.18)).clamp(0., 1.);
        Self {
            path: None,
            snapshot: RiderSnapshot {
                kind,
                desired_speed_mps: speed,
                offset_m: offset,
                action: RidingAction::Riding,
                companion_id: None,
                borrowing: false,
            },
            home,
            goal: offset,
            slope: 0.,
            gap: p.gap_scale * (1. - bias - 0.27 * style),
            accel: accel * (1. + 0.25 * style),
            pass: u() < tendency(p.overtaking),
            filter: u() < tendency(p.filtering),
            red_gap: u() < p.red_gap_fraction,
            reaction: (0.18 + 0.56 * u()) * (1. - bias),
            setback: u() * 0.85 * p.variation,
            // Both participants opt in independently, giving a compatible
            // candidate pair the configured probability of riding together.
            social: u() < p.companionship.sqrt(),
            borrow: u() < tendency(p.borrowing),
            pace: speed,
            hold_until: 0.,
        }
    }
    pub(super) fn parameters(self) -> super::models::TrafficModelParams {
        super::models::TrafficModelParams {
            time_headway_s: 0.8 * self.gap,
            min_gap_m: 0.64 * self.gap,
            max_accel: self.accel,
            ..super::cyclists::parameters()
        }
    }

    // Steering depends on forward distance, never instantaneous lateral displacement at rest.
    pub(super) fn advance_offset(&mut self, distance: f64) {
        let d = self.goal - self.snapshot.offset_m;
        // Limit curvature as well as heading. The stopping slope leaves
        // enough distance to straighten before reaching the chosen strip.
        let curvature = (2.5 / self.pace.max(1.).powi(2)).min(0.22);
        let old = self.slope;
        let half = 0.5 * curvature * distance;
        let room = (d.abs() - 0.5 * distance * old * d.signum()).max(0.);
        let slope = d.signum() * ((half * half + 2. * curvature * room).sqrt() - half).min(0.25);
        self.slope += (slope - old).clamp(-curvature * distance, curvature * distance);
        // A new goal can be on the other side of the current pose.
        // Finish straightening instead of sliding along the old axis.
        self.snapshot.offset_m += 0.5 * (old + self.slope) * distance;
    }
    pub(super) fn advance(mut self, distance: f64, lane: &DirectedLane, s: f64) -> Self {
        self.advance_offset(distance);
        let edge = limit(lane, s);
        // A rider returning to the outer lane must not snap back to its edge.
        let left = if lane.bicycle_only {
            edge
        } else {
            edge + MAX_EXTENSION
        };
        self.snapshot.offset_m = self.snapshot.offset_m.clamp(-edge, left);
        self.update_overlap(lane, s);
        self
    }
    pub(super) fn update_overlap(&mut self, lane: &DirectedLane, s: f64) {
        self.snapshot.borrowing =
            lane.left_adjacent_lane.is_some() && self.snapshot.offset_m > limit(lane, s) + 0.08;
    }

    pub(super) fn pace(self) -> f64 {
        self.pace
    }

    // With both feet down a stopped rider can walk the bicycle sideways
    // past an obstruction or into an open gap beside a queue.
    pub(super) fn push_aside(self, dt: f64, lane: &DirectedLane, s: f64) -> f64 {
        let entering_gap = self.snapshot.action == RidingAction::Filtering
            && self.borrow
            && !lane.bicycle_only
            && self.goal > limit(lane, s);
        if self.snapshot.action == RidingAction::Detouring || entering_gap {
            (self.goal - self.snapshot.offset_m).clamp(-0.42 * dt, 0.42 * dt)
        } else {
            0.
        }
    }

    pub(super) fn apply(self, pose: &mut Pose3) {
        let (sin, cos) = pose.yaw.sin_cos();
        pose.position.x -= self.snapshot.offset_m * sin;
        pose.position.y += self.snapshot.offset_m * cos;
        pose.yaw = normalize_angle(pose.yaw + self.slope.atan());
    }
}

// The shifted rider must leave room for a car in the adjacent lane.
const MAX_EXTENSION: f64 = 0.68;

struct Obstacle {
    motor: bool,
    station: f64,
    offset: f64,
    clearance: f64,
    length: f64,
    speed: f64,
    fixed: bool,
}
impl Obstacle {
    fn overlaps(&self, y: f64) -> bool {
        (self.offset - y).abs() < self.clearance
    }
}
impl World {
    /// Evaluate free strips against the previous tick, including closing traffic from behind.
    pub(super) fn plan_rider(
        &self,
        car: &mut Vehicle,
        occupants: &super::traffic::LaneOccupants,
        companion: Option<u64>,
    ) -> Result<(), CoreError> {
        let Some(mut r) = car.rider else {
            return Ok(());
        };
        let lane = &self.network().driving_lanes[car.lane_index];
        let s = car.s_along_lane;
        r.snapshot.companion_id = companion;
        r.pace = r.snapshot.desired_speed_mps;
        let now = self.scenario.event_time;
        let y = r.snapshot.offset_m;
        let range = (car.speed * 3.2 + 7.).min(self.environment.state.fog_visibility_m);
        let edge = limit(lane, s).min(limit(lane, (s + range).min(lane.length)));
        let freedom = self.config.cycling_policy.lateral_freedom;
        let home = r.home * edge;
        // Keep the occupied strip across a seam. Returning to a preferred
        // position here would cut across a peer still on the previous segment.
        if lane.is_junction_lane || s < 4. || lane.length - s < 5. {
            r.goal = y;
            r.snapshot.action = if car.speed < 0.12 {
                RidingAction::Waiting
            } else {
                RidingAction::Riding
            };
            car.rider = Some(r);
            return Ok(());
        }
        let mut obstacles = Vec::new();
        for &(id, at, v) in &occupants[lane.index] {
            if id == car.id || at - s > range || at - s < -16. {
                continue;
            }
            let Some(other) = self.vehicle_by_id(id) else {
                continue;
            };
            let (l, w, _) = other.dimensions(self.config);
            let offset = other.rider.map_or(0., |b| b.snapshot.offset_m);
            obstacles.push(Obstacle {
                motor: !other.is_cyclist(),
                station: at - s,
                offset,
                clearance: (w + WIDTH) * 0.5 + 0.2,
                length: (l + LENGTH) * 0.5,
                speed: v,
                fixed: other.accident.is_some() || other.curb_remaining > 0.,
            });
        }
        if !self.environment.hazards.is_empty() {
            let center = self.network().sample_lane_pose(lane.index, s)?;
            let (sn, cs) = center.yaw.sin_cos();
            for h in self
                .environment
                .hazards
                .iter()
                .filter(|h| h.kind.is_blocking())
            {
                let p = h.pose.position;
                let dx = p.x - center.position.x;
                let dy = p.y - center.position.y;
                let station = dx * cs + dy * sn;
                let offset = dy * cs - dx * sn;
                if station < -3.
                    || station > range
                    || (p.z - center.position.z).abs() > 1.6
                    || offset.abs() > edge + h.width + 1.
                {
                    continue;
                }
                let (a, b) = (h.pose.yaw - center.yaw).sin_cos();
                obstacles.push(Obstacle {
                    motor: false,
                    station,
                    offset,
                    clearance: (h.width * b.abs() + h.length * a.abs() + WIDTH) * 0.5 + 0.22,
                    length: (h.length * b.abs() + h.width * a.abs() + LENGTH) * 0.5,
                    speed: 0.,
                    fixed: true,
                });
            }
        }
        let front = obstacles
            .iter()
            .filter(|o| {
                o.station > 0. && o.overlaps(y) && o.speed + 0.35 < r.snapshot.desired_speed_mps
            })
            .min_by(|a, b| a.station.total_cmp(&b.station));
        let action = if let Some(o) = front {
            if o.fixed {
                Some(RidingAction::Detouring)
            } else if o.speed < 1. {
                r.filter.then_some(RidingAction::Filtering)
            } else {
                r.pass.then_some(RidingAction::Passing)
            }
        } else {
            None
        };
        let settled = if car.speed < 0.12 {
            RidingAction::Waiting
        } else if front.is_some() {
            RidingAction::Following
        } else {
            RidingAction::Riding
        };
        let span = if lane.bicycle_only {
            edge * freedom
        } else {
            edge
        };
        let extra = front
            .filter(|o| {
                freedom > 0.
                    && !lane.bicycle_only
                    && action.is_some()
                    && (o.fixed || (r.borrow && o.motor && o.speed < 2.5))
            })
            .map_or(0., |o| self.borrowing_space(car, o, occupants));
        // Once alongside an obstruction, retain the occupied strip until
        // there is room to merge back, even if a follower has closed the gap.
        let left = (span + extra).max(y);
        let clear = |target: f64| {
            obstacles.iter().all(|o| {
                let delta = o.station + (o.speed - car.speed) * 1.6;
                let in_range =
                    o.station.min(delta) < o.length + 0.7 && o.station.max(delta) > -o.length - 0.7;
                // A stopped follower behind our rear wheel cannot close the
                // gap while we move sideways. Keep swept clearance active.
                !in_range
                    || (car.stopped_s > 0.5 && o.speed < 0.1 && o.station < -o.length - 0.2)
                    || (o.overlaps(y)
                        && ((y - o.offset).abs() < 0.65 || o.fixed || (o.motor && o.speed < 2.5))
                        && o.station.abs() > o.length)
                    || ((y - o.offset) * (target - o.offset) > 0. && !o.overlaps(target))
            })
        };
        let mut goal = r.goal.clamp(-edge, left);
        if !clear(goal) {
            goal = y;
        }
        if let Some(peer) = companion
            .filter(|_| !front.is_some_and(|o| o.fixed))
            .and_then(|id| self.vehicle_by_id(id))
            && let Some(other) = peer.rider
        {
            let lead = peer.s_along_lane - s;
            let pace = r
                .snapshot
                .desired_speed_mps
                .min(other.snapshot.desired_speed_mps);
            r.pace = (pace + 0.36 * lead).clamp(1.6, r.snapshot.desired_speed_mps);
            // Preserve the order of the two bicycles across the road.
            let left_side =
                y > other.snapshot.offset_m || (y == other.snapshot.offset_m && car.id < peer.id);
            let spacing = span.min(interaction::HALF_SPACING);
            let target = if left_side { spacing } else { -spacing };
            if clear(target) {
                goal = target;
            }
            r.snapshot.action = if car.speed < 0.12 {
                RidingAction::Waiting
            } else {
                RidingAction::RidingTogether
            };
        } else if let Some(action) = action.filter(|_| freedom > 0.) {
            let mut best = f64::NEG_INFINITY;
            // Select a continuous gap by its two edges, not a permanent sublane.
            for target in [-span, left, home, goal].into_iter().chain(
                obstacles
                    .iter()
                    .flat_map(|o| [o.offset - o.clearance - 0.06, o.offset + o.clearance + 0.06]),
            ) {
                if target < -span || target > left || !clear(target) {
                    continue;
                }
                let room = obstacles
                    .iter()
                    .filter(|o| o.station > 0. && o.overlaps(target))
                    .map(|o| o.station - o.length + (o.speed - car.speed) * 1.5)
                    .fold(range, f64::min);
                let score = room - 0.7 * (target - y).abs() - 0.35 * (target - r.goal).abs()
                    + 0.08 * target;
                if score > best {
                    best = score;
                    goal = target;
                }
            }
            if front.is_some_and(|o| !o.overlaps(goal)) {
                r.hold_until = now + 1.6;
                r.snapshot.action = action;
            } else {
                r.snapshot.action = settled;
            }
        } else if now >= r.hold_until {
            // Leave passing room on a narrow two-abreast track when a
            // faster rider closes from behind. Do not swerve at standstill.
            let make_room = lane.bicycle_only
                && span > (WIDTH + 0.2) * 0.5
                && span < WIDTH + 0.2
                && car.speed > 0.5
                && (r.pass || r.filter)
                && obstacles.iter().any(|o| {
                    (-12. ..-3.).contains(&o.station)
                        && o.speed > car.speed + 0.45
                        && o.overlaps(y)
                        && o.offset >= y - 0.2
                });
            if make_room && clear(-span) {
                goal = -span;
                r.hold_until = now + 1.8;
            } else if clear(home)
                && !obstacles.iter().any(|o| {
                    o.fixed
                        && o.station.abs() < o.length + 2.
                        && (home - o.offset) * (y - o.offset) <= 0.
                })
                && !obstacles.iter().any(|o| {
                    o.station > 0. && o.station < 10. && o.overlaps(home) && !o.overlaps(y)
                })
            {
                goal = home;
            }
            r.snapshot.action = settled;
        }
        if companion.is_none() && r.snapshot.action == RidingAction::RidingTogether {
            r.snapshot.action = settled;
        }
        r.goal = goal;
        car.rider = Some(r);
        Ok(())
    }
    pub(super) fn separate_strips(&self, car: &Vehicle, next: usize, id: u64) -> bool {
        car.rider.is_some_and(|r| {
            self.network().driving_lanes[car.lane_index].bicycle_only
                && self.network().driving_lanes[next].bicycle_only
                && self
                    .vehicle_by_id(id)
                    .and_then(|v| v.rider)
                    .is_some_and(|o| {
                        (r.snapshot.offset_m - o.snapshot.offset_m).abs() > WIDTH + 0.17
                    })
        })
    }
    pub(super) fn rider_leader(
        &self,
        car: &Vehicle,
        r: Rider,
        occupants: &[Occupant],
    ) -> Option<Occupant> {
        occupants
            .iter()
            .copied()
            .filter(|&(id, s, _)| {
                if id == car.id || s < car.s_along_lane {
                    return false;
                }
                let Some(other) = self.vehicle_by_id(id) else {
                    return true;
                };
                // At a junction the rear corner sweeps out of the straight
                // strip as the car turns. Fall in behind before that sweep.
                if other.is_cyclist() || r.snapshot.borrowing {
                    let lanes = &self.network().driving_lanes;
                    let lane = &lanes[car.lane_index];
                    if !lane.bicycle_only
                        && (lane.is_junction_lane
                            || (lane.length - s < 12.
                                && lane.successors.iter().any(|&i| lanes[i].is_junction_lane)))
                    {
                        // At a shared fork stagger side-by-side arrivals so
                        // the first rider has room to turn across the others.
                        return s > car.s_along_lane || id < car.id;
                    }
                }
                let offset = other.rider.map_or(0., |b| b.snapshot.offset_m);
                (r.snapshot.offset_m - offset).abs()
                    < (WIDTH + other.dimensions(self.config).1) * 0.5 + 0.17
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}
