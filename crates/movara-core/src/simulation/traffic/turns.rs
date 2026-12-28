//! A bus nose can swing into the next lane even when the centre lines
//! and the nominal passenger-car conflict zones are completely disjoint.
use super::*;
use crate::simulation::steering::rolling_yaw;

struct Sweep {
    poses: Vec<Pose3>,
    body: Footprint,
    height: f64,
}

impl Sweep {
    fn overlaps(&self, other: &Self) -> bool {
        self.poses.iter().rev().any(|a| {
            other.poses.iter().rev().any(|b| {
                !are_vertically_separated(a.position.z, self.height, b.position.z, other.height)
                    && footprints_overlap(self.body, *a, other.body, *b)
            })
        })
    }
}

impl World {
    fn turning_body(&self, car: &Vehicle, turn: &DirectedLane, from: f64) -> Option<Sweep> {
        let (length, width, height) = car.dimensions(self.config);
        let net = &self.map.network;
        let mut previous = if car.lane_index == turn.index {
            car.pose
        } else {
            net.sample_lane_pose(turn.index, from).ok()?
        };
        let wheelbase = car.wheelbase(length);
        let run = (turn.length - from).max(0.);
        let count = (run / 0.6).ceil().clamp(1., 128.) as usize;
        let mut poses = Vec::with_capacity(count + 1);
        poses.push(previous);
        for step in 1..=count {
            let s = (from + run * step as f64 / count as f64).min(turn.length);
            let mut pose = net.sample_lane_pose(turn.index, s).ok()?;
            pose.yaw = rolling_yaw(previous, pose, wheelbase);
            poses.push(pose);
            previous = pose;
        }
        Some(Sweep {
            poses,
            body: Footprint::Rectangle {
                length: length + 0.24,
                width: width + 0.18,
            },
            height,
        })
    }

    /// Respect the existing order of entry. Only test adjacent exits when
    /// there is a competing grant or occupant, and at least one long body.
    /// A vehicle already there reserves just the rest of its sweep.
    pub(super) fn adjacent_turn_blocker(
        &self,
        car: &Vehicle,
        turn: &DirectedLane,
        occupied: &LaneOccupants,
        grants: &BTreeMap<usize, u64>,
    ) -> Option<u64> {
        let [exit] = turn.successors.as_slice() else {
            return None;
        };
        if self.traffic_model() != TrafficModelPreset::MovaraNative {
            return None;
        }
        let lanes = &self.map.network.driving_lanes;
        let exit = &lanes[*exit];
        let mut sweep = None;
        for adjacent in [exit.left_adjacent_lane, exit.right_adjacent_lane]
            .into_iter()
            .flatten()
        {
            for &other in &lanes[adjacent].predecessors {
                let path = &lanes[other];
                if !path.is_junction_lane || path.junction_id != turn.junction_id {
                    continue;
                }
                let pending = grants.get(&other).map(|&id| (id, 0.));
                for (id, s) in occupied[other]
                    .iter()
                    .map(|&(id, s, _)| (id, s))
                    .chain(pending)
                {
                    let Some(actor) = self.vehicle_by_id(id) else {
                        continue;
                    };
                    if id == car.id
                        || actor.is_cyclist()
                        || car
                            .dimensions(self.config)
                            .0
                            .max(actor.dimensions(self.config).0)
                            <= 6.
                    {
                        continue;
                    }
                    // Adjacent streams entering from the same side already
                    // arbitrate relative progress on their parallel paths.
                    let incoming = |idx| {
                        self.map
                            .network
                            .sample_lane_pose(idx, 0.)
                            .ok()
                            .map(|p| p.yaw)
                    };
                    if (incoming(turn.index)? - incoming(other)?).cos() >= 0. {
                        continue;
                    }
                    let mine = sweep
                        .get_or_insert_with(|| self.turning_body(car, turn, 0.))
                        .as_ref()?;
                    if self
                        .turning_body(actor, path, s)
                        .is_some_and(|body| mine.overlaps(&body))
                    {
                        return Some(id);
                    }
                }
            }
        }
        None
    }
}
