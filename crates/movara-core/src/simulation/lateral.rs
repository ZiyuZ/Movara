//! In-lane path selection from observed clearances. Longitudinal following,
//! right of way and braking remain independent constraints.
use super::{Vehicle, World, WorldConfig, are_vertically_separated, native::Frame};
use crate::{
    error::CoreError,
    math::{Pose3, normalize_angle},
};

#[derive(Debug, Clone, Copy)]
pub(super) struct Body {
    pub(super) id: u64,
    pub(super) pose: Pose3,
    pub(super) length: f64,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) speed: f64,
    // Specific to the observer and frozen at the time of the sighting.
    pub(super) tail_crosses: bool,
}

impl Body {
    pub fn observed(car: &Vehicle, config: WorldConfig) -> Self {
        let (length, width, height) = car.dimensions(config);
        Self {
            id: car.id,
            pose: car.pose,
            length,
            width,
            height,
            speed: car.speed,
            tail_crosses: false,
        }
    }

    /// A bus turns away from the adjacent lane but the outside corner of
    /// its rear bumper first moves *into* it. Project that corner on the
    /// visible turn indicated by the lamp. Do not use the driver's plan.
    pub(super) fn tail_crosses_lane(
        self,
        world: &World,
        observer: &Vehicle,
        other: &Vehicle,
    ) -> Result<bool, CoreError> {
        if self.length <= 6. || other.right_blinker == other.left_blinker {
            return Ok(false);
        }
        let network = world.network();
        let lane = &network.driving_lanes[observer.lane_index];
        if lane.is_junction_lane || lane.length - observer.s_along_lane > 40. {
            return Ok(false);
        }
        let neighbor = if other.right_blinker {
            lane.right_adjacent_lane
        } else {
            lane.left_adjacent_lane
        };
        let Some(adjacent) = neighbor else {
            return Ok(false);
        };
        let source = &network.driving_lanes[adjacent];
        let entering = other.lane_index == adjacent;
        if entering && source.length - other.s_along_lane > 20.
            || !entering && other.s_along_lane > self.length * 0.75
        {
            return Ok(false);
        }
        let seam = network.sample_lane_pose(lane.index, lane.length)?;
        let (sin, cos) = seam.yaw.sin_cos();
        let side = if other.right_blinker { 1. } else { -1. };
        let half_width = observer.dimensions(world.config).1 * 0.5;
        for &index in &source.successors {
            let turn = &network.driving_lanes[index];
            if !turn.is_junction_lane || !entering && index != other.lane_index {
                continue;
            }
            // The maximum swing on an arc is near half a body length.
            // Sample on both sides as a clothoid can shift this point.
            for at in [0.25, 0.5, 0.75] {
                let s = (self.length * at).min(turn.length);
                if !entering && s < other.s_along_lane {
                    continue;
                }
                let pose = network.sample_lane_pose(index, s)?;
                let (dy, dx) = (pose.yaw - seam.yaw).sin_cos();
                if side * dy >= -0.1 || dx < 0. {
                    continue;
                }
                let cross = (pose.position.y - seam.position.y) * cos
                    - (pose.position.x - seam.position.x) * sin;
                let outside = side * (cross - dy * self.length * 0.5) + dx * self.width * 0.5;
                if outside + half_width > -0.2 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The front car can choose a different turn. Its rear still occupies
    /// the common approach until the actual footprint clears the corridor.
    pub fn following_gap(
        self,
        car: &Vehicle,
        dimensions: (f64, f64, f64),
    ) -> Option<(f64, f64, u64)> {
        let (length, width, height) = dimensions;
        let (sin, cos) = car.pose.yaw.sin_cos();
        let dx = self.pose.position.x - car.pose.position.x;
        let dy = self.pose.position.y - car.pose.position.y;
        let along = dx * cos + dy * sin;
        let alignment = (self.pose.yaw - car.pose.yaw).cos();
        if along <= 0.
            || along > super::CROSS_LANE_RANGE_M + length
            || alignment < 0.5
            || are_vertically_separated(
                car.pose.position.z,
                height,
                self.pose.position.z,
                self.height,
            )
        {
            return None;
        }
        let (gap, side) = self.clearance(car.pose, 0., length, width);
        ((side < 0. || self.tail_crosses) && gap >= -0.05).then_some((
            gap,
            self.speed * alignment,
            self.id,
        ))
    }
    // Signed clearance along the axes of a candidate vehicle pose.
    fn clearance(self, pose: Pose3, t: f64, length: f64, width: f64) -> (f64, f64) {
        let (sin, cos) = pose.yaw.sin_cos();
        let (sy, cy) = (self.pose.yaw - pose.yaw).sin_cos();
        let x = self.pose.position.x - pose.position.x;
        let y = self.pose.position.y - pose.position.y;
        let dx = x * cos + y * sin + t * self.speed * cy;
        let dy = y * cos - x * sin + t * self.speed * sy;
        (
            dx.abs() - 0.5 * (length + self.length * cy.abs() + self.width * sy.abs()),
            dy.abs() - 0.5 * (width + self.width * cy.abs() + self.length * sy.abs()),
        )
    }
}

/// Station, not time, drives the maneuver. A waiting vehicle cannot slide
/// sideways. Both end derivatives vanish at the straight sections.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Excursion {
    lane: usize,
    start: f64,
    end: f64,
    ramp: f64,
    offset: f64,
    // Position and the first two derivatives at the replanning station.
    initial: [f64; 3],
}
impl Excursion {
    pub(super) fn effective_end(self) -> f64 {
        // A handback is already centred after the first ramp.
        if self.offset == 0. {
            self.start + self.ramp
        } else {
            self.end
        }
    }

    /// Match the lateral position and yaw at handback, then converge to the
    /// lane axis with zero residual slope and curvature.
    pub(super) fn rejoin(
        lane: usize,
        start: f64,
        remaining: f64,
        current: Pose3,
        axis: Pose3,
    ) -> Result<Option<Self>, CoreError> {
        let (sin, cos) = axis.yaw.sin_cos();
        let offset = (current.position.y - axis.position.y) * cos
            - (current.position.x - axis.position.x) * sin;
        let slope = normalize_angle(current.yaw - axis.yaw).tan();
        if offset.abs() + slope.abs() < 1e-7 {
            return Ok(None);
        }
        if remaining < 0.1 {
            return Err(super::ego_transition_error(
                "insufficient lane length for a smooth handback",
            ));
        }
        let ramp = (6. + offset.abs() * 4.).min(remaining);
        Ok(Some(Self {
            lane,
            start,
            end: start + 2. * ramp,
            ramp,
            offset: 0.,
            initial: [offset, slope, 0.],
        }))
    }

    pub fn active(&self, lane: usize, s: f64) -> bool {
        self.lane == lane && s < self.effective_end()
    }
    fn state(self, s: f64) -> [f64; 3] {
        // Quintic Hermite splice. Match the old curve at the current
        // station, and end each ramp tangent to a constant offset.
        let back = s >= self.end - self.ramp;
        let (u, [a, m, k], target) = if back {
            (s - self.end + self.ramp, [self.offset, 0., 0.], 0.)
        } else {
            (s - self.start, self.initial, self.offset)
        };
        let t = (u / self.ramp).clamp(0., 1.);
        let b = m * self.ramp;
        let c = 0.5 * k * self.ramp.powi(2);
        let d = 10. * (target - a) - 6. * b - 3. * c;
        let e = 15. * (a - target) + 8. * b + 3. * c;
        let f = 6. * (target - a) - 3. * b - c;
        [
            a + t * (b + t * (c + t * (d + t * (e + t * f)))),
            (b + t * (2. * c + t * (3. * d + t * (4. * e + t * 5. * f)))) / self.ramp,
            (2. * c + t * (6. * d + t * (12. * e + t * 20. * f))) / self.ramp.powi(2),
        ]
    }
    pub fn apply(self, pose: &mut Pose3, s: f64) {
        let [y, slope, _] = self.state(s);
        let (sin, cos) = pose.yaw.sin_cos();
        pose.position.x -= y * sin;
        pose.position.y += y * cos;
        pose.yaw = normalize_angle(pose.yaw + slope.atan());
    }
}

impl World {
    /// Right of way does not guarantee a clear path. Check observed stopped
    /// bodies along the intended turn, including the exit. This requests a
    /// brake from the controller and never edits the integrated position.
    pub(super) fn obstructed_turn(
        &self,
        car: &Vehicle,
        frame: &Frame,
    ) -> Result<(f64, Option<u64>), CoreError> {
        use crate::{contact::footprints_overlap, entity::Footprint};
        let (length, width, height) = car.dimensions(self.config);
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let horizon = (car.speed * 1.2 + car.speed.powi(2) / 6. + length).clamp(6., 30.);
        let candidate = |b: &&Body| {
            let p = b.pose.position;
            let q = car.pose.position;
            b.speed < 0.15
                && (p.x - q.x).hypot(p.y - q.y) < horizon + length + b.length
                && !are_vertically_separated(q.z, height, p.z, b.height)
        };
        let mut blockers = frame.nearby.iter().filter(candidate).peekable();
        if blockers.peek().is_none() {
            return Ok((f64::INFINITY, None));
        }
        let shape = Footprint::Rectangle { length, width };
        for step in 1..=(horizon / 0.4).ceil() as usize {
            let distance = 0.4 * step as f64;
            let station = car.s_along_lane + distance;
            let (index, s) = if station <= lane.length {
                (lane.index, station)
            } else if let [next] = lane.successors.as_slice() {
                (*next, station - lane.length)
            } else {
                break;
            };
            if s > self.map.network.driving_lanes[index].length {
                break;
            }
            let pose = self.map.network.sample_lane_pose(index, s)?;
            if let Some(body) = blockers.clone().find(|b| {
                footprints_overlap(
                    shape,
                    pose,
                    Footprint::Rectangle {
                        length: b.length,
                        width: b.width,
                    },
                    b.pose,
                )
            }) {
                return Ok(((distance - 1.).max(0.), Some(body.id)));
            }
        }
        Ok((f64::INFINITY, None))
    }

    /// Use the same offset and heading as motion integration. A ray from
    /// today's lateral position can miss an obstruction on the return ramp
    /// or cause unnecessary braking on the opposite side.
    pub(super) fn excursion_stop(
        &self,
        car: &Vehicle,
        path: Excursion,
        frame: &Frame,
    ) -> Result<(f64, Option<u64>), CoreError> {
        let (length, width, height) = car.dimensions(self.config);
        let start = car.s_along_lane;
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let mut stop = (f64::INFINITY, None);
        let mut hazards = frame
            .hazards
            .iter()
            .filter(|h| h.kind.is_blocking())
            .peekable();
        if hazards.peek().is_none() {
            return Ok(stop);
        }
        // Include the straight continuation for distant hazards.
        let far = self.map.network.sample_lane_pose(lane.index, path.end)?;
        for h in hazards.clone() {
            if let Some(d) = h.stop_distance(far, length, width, height)
                && d + path.end - start < stop.0
            {
                stop = (d + path.end - start, Some(h.id));
            }
        }
        let samples = ((path.end - start) / 0.3).ceil().max(1.);
        for i in 0..=samples as usize {
            let d = (path.end - start) * i as f64 / samples;
            let mut pose = self.map.network.sample_lane_pose(lane.index, start + d)?;
            path.apply(&mut pose, start + d);
            for h in hazards.clone() {
                if h.stop_distance(pose, length, width, height) == Some(0.) {
                    return Ok(((d - 0.3).max(0.), Some(h.id)));
                }
            }
        }
        Ok(stop)
    }

    pub(super) fn plan_excursion(
        &self,
        car: &Vehicle,
        frame: &Frame,
    ) -> Result<Option<Excursion>, CoreError> {
        let lane = &self.map.network.driving_lanes[car.lane_index];
        let start = car.s_along_lane;
        if car.lane_change.is_some()
            || car.planned_change(&self.map.network).is_some()
            || lane.is_junction_lane
            || lane.taper_lane.is_some()
            || lane.opposing_lane.is_some()
        {
            return Ok(None);
        }
        let (length, width, height) = car.dimensions(self.config);
        let v = car.speed.max(3.);
        let horizon = (v * 2.6).clamp(12., 38.);
        if lane.length - start < 12. {
            return Ok(None);
        }
        let reference = self.map.network.sample_lane_pose(lane.index, start)?;
        let (sin, cos) = reference.yaw.sin_cos();
        let bodies = frame
            .nearby
            .iter()
            .copied()
            .chain(
                frame
                    .hazards
                    .iter()
                    .filter(|h| h.kind.is_blocking())
                    .map(|h| Body {
                        id: h.id,
                        pose: h.pose,
                        length: h.length,
                        width: h.width,
                        height: h.height,
                        speed: 0.,
                        tail_crosses: false,
                    }),
            )
            .chain(frame.pedestrians.iter().map(|p| Body {
                id: p.id,
                pose: p.pose,
                length: 0.7,
                width: 0.7,
                height: p.height(),
                speed: p.speed,
                tail_crosses: false,
            }));
        let mut near = Vec::new();
        let mut nearest = horizon;
        for b in bodies {
            let d = b.pose.position;
            let x = d.x - reference.position.x;
            let y = d.y - reference.position.y;
            let along = x * cos + y * sin;
            let side = (y * cos - x * sin).abs();
            if along < -length
                || along > horizon * 2.
                || side > 6.
                || are_vertically_separated(d.z, b.height, car.pose.position.z, height)
            {
                continue;
            }
            near.push(b);
            // A centered leader requires following or a full lane change.
            if along >= (v * 1.25).max(5.)
                && along < nearest
                && side > width * 0.45
                && b.clearance(reference, 0., length, width).1 < 0.65
            {
                nearest = along;
            }
        }
        if nearest >= horizon {
            return Ok(None);
        }
        let ramp = (v * 1.45).max(5.).min(nearest);
        let end = start + nearest + length + ramp;
        if end > lane.length - 0.5 * length {
            return Ok(None);
        }
        // Return to centre before boarding or passing a waypoint. Serving
        // it can expose a required lane change whose launch is inside the
        // detour. Both manoeuvres require exclusive lateral control.
        if car.merge_target().is_some_and(|(at, station)| {
            at == lane.index && end > station - super::routing::CURB_TOLERANCE_M
        }) {
            return Ok(None);
        }
        if lane.widths.len() != lane.stations.len() || lane.widths.is_empty() {
            return Ok(None);
        }
        let first = lane
            .stations
            .partition_point(|&s| s < start)
            .saturating_sub(1);
        let last = lane
            .stations
            .partition_point(|&s| s <= end)
            .min(lane.widths.len() - 1);
        let room = lane.widths[first..=last]
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min)
            * 0.5
            - width * 0.5
            - 0.18;
        if room < 0.12 {
            return Ok(None);
        }
        let steps = ((end - start) / 0.75).ceil() as usize;
        let mut best = None;
        let mut min_cost = f64::INFINITY;
        let mut base_gap = f64::INFINITY;
        let initial = car.lateral.map_or([0.; 3], |old| old.state(start));
        // Compare with actually finishing the current maneuver. The first
        // candidate may also be the unmodified lane when no maneuver exists.
        let candidates = [0., 0.33, -0.33, 0.66, -0.66, 1., -1.];
        let alternatives = candidates.into_iter().map(|fraction| {
            Some(Excursion {
                lane: lane.index,
                start,
                end,
                ramp,
                offset: room.min(0.85) * fraction,
                initial,
            })
        });
        let swept = crate::Footprint::Rectangle {
            length: length + 0.14,
            width: width + 0.14,
        };
        for (i, candidate) in std::iter::once(car.lateral).chain(alternatives).enumerate() {
            let mut gap = f64::INFINITY;
            let mut previous = car.pose;
            for i in 1..=steps {
                let s = start + (end - start) * i as f64 / steps as f64;
                let mut pose = self.map.network.sample_lane_pose(lane.index, s)?;
                if let Some(path) = candidate {
                    let [y, slope, curvature] = path.state(s);
                    if y.abs() + 0.5 * length * slope.abs() > room + 0.08
                        || curvature.abs() * v * v > 3.0
                    {
                        gap = f64::NEG_INFINITY;
                        break;
                    }
                    path.apply(&mut pose, s);
                    // On the outside of a bend the body lags the
                    // path tangent. Reject a side step that fits the
                    // lane on paper but swings a corner into the rail.
                    let mut body = pose;
                    body.yaw = super::steering::rolling_yaw(previous, pose, car.wheelbase(length));
                    if self.map.static_overlap(body, swept, height).is_some() {
                        gap = f64::NEG_INFINITY;
                        break;
                    }
                    previous = body;
                }
                for body in &near {
                    let (x, y) = body.clearance(pose, (s - start) / v, length, width);
                    gap = gap.min(x.max(y));
                }
            }
            if i == 0 {
                base_gap = gap;
                if gap >= 0.6 {
                    break;
                }
                continue;
            }
            let path = candidate.unwrap();
            let cost = (0.65 - gap).max(0.).powi(2) * 4. + path.offset.powi(2);
            if gap > 0.15
                && gap > base_gap + 0.08
                && cost < min_cost
                && cost < 4. * (0.65 - base_gap).powi(2)
            {
                min_cost = cost;
                best = Some(path);
            }
        }
        Ok(best)
    }
}

#[cfg(test)]
mod turn_tests {
    use super::*;
    use crate::{RoadNetwork, VehicleBody, VehicleModel, parse_xodr};

    // Two parallel queues departing on the same green. The adjacent bus
    // leaves on the arc, and the delivery van wants to pass it.
    fn outside_lane(width: f64, right: bool) -> (World, Vehicle, Vehicle) {
        let (inside, outside, y, k) = if right {
            (-2, -1, -width, -1. / (11.4 + width / 2.))
        } else {
            (-1, -2, 0., 1. / (11.4 - width / 2.))
        };
        let xml = format!(
            r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
          <road id="main" length="80" junction="-1">
          <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
          <lanes><laneSection s="0"><right>
          <lane id="-1" type="driving"><width sOffset="0" a="{width}" b="0" c="0" d="0"/></lane>
          <lane id="-2" type="driving"><width sOffset="0" a="{width}" b="0" c="0" d="0"/></lane>
          </right></laneSection></lanes></road>
          <road id="turn" length="16" junction="-1">
          <planView><geometry s="0" x="80" y="{y}" hdg="0" length="16"><arc curvature="{k}"/></geometry></planView>
          <lanes><laneSection s="0"><right>
          <lane id="-1" type="driving"><width sOffset="0" a="{width}" b="0" c="0" d="0"/></lane>
          </right></laneSection></lanes></road></OpenDRIVE>"#
        );
        let mut net = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 2.).unwrap();
        let lane = |i| {
            net.driving_lanes
                .iter()
                .position(|l| l.key.road_id == "main" && l.key.lane_id == i)
                .unwrap()
        };
        let (a, b) = (lane(inside), lane(outside));
        let j = net
            .driving_lanes
            .iter()
            .position(|l| l.key.road_id == "turn")
            .unwrap();
        net.driving_lanes[a].successors.push(j);
        net.driving_lanes[j].is_junction_lane = true;
        net.driving_lanes[j].predecessors.push(a);
        let w = World::new(
            net,
            WorldConfig {
                target_vehicle_count: 2,
                target_pedestrian_count: Some(0),
                target_cyclist_count: Some(0),
                ..Default::default()
            },
            17,
        )
        .unwrap();
        let mut bus = w.vehicles()[0].clone();
        let mut van = w.vehicles()[1].clone();
        bus.vehicle_model = Some(VehicleModel::HigerA10);
        bus.vehicle_body = Some(VehicleBody::CityBus);
        bus.right_blinker = right;
        bus.left_blinker = !right;
        bus.planned_successor = None;
        van.vehicle_model = None;
        van.vehicle_body = Some(VehicleBody::DeliveryVan);
        for (car, lane, s) in [(&mut bus, a, 74.), (&mut van, b, 64.)] {
            car.lane_index = lane;
            car.s_along_lane = s;
            car.pose = w.network().sample_lane_pose(lane, s).unwrap();
        }
        (w, van, bus)
    }

    #[test]
    fn only_a_visible_turn_with_insufficient_outside_clearance_needs_a_gap() {
        for right in [true, false] {
            for width in [3.3, 4.2] {
                let (w, van, mut bus) = outside_lane(width, right);
                let mut body = Body::observed(&bus, w.config);
                body.tail_crosses = body.tail_crosses_lane(&w, &van, &bus).unwrap();
                assert_eq!(
                    body.following_gap(&van, van.dimensions(w.config)).is_some(),
                    width < 4.
                );
                let j = w.network().driving_lanes[bus.lane_index].successors[0];
                bus.lane_index = j;
                bus.s_along_lane = 1.;
                assert_eq!(body.tail_crosses_lane(&w, &van, &bus).unwrap(), width < 4.);
                bus.s_along_lane = 9.;
                assert!(!body.tail_crosses_lane(&w, &van, &bus).unwrap());
                bus.s_along_lane = 1.;
                body.length = 4.8;
                assert!(!body.tail_crosses_lane(&w, &van, &bus).unwrap());
                bus.left_blinker = false;
                bus.right_blinker = false;
                assert!(
                    !Body::observed(&bus, w.config)
                        .tail_crosses_lane(&w, &van, &bus)
                        .unwrap()
                );
            }
        }
    }
}
