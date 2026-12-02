//! Built-in deterministic microscopic policies for vehicles and pedestrians.
//!
//! All policies read only the committed read-only snapshot of the current tick and
//! never depend on entity iteration order or mutate other entities directly.

use crate::entity::{
    Entity, EntityKind, EntityMotionModel, EntitySnapshot, Footprint, PedestrianBehaviorState,
};
use crate::map::{CardinalDirection, CrosswalkZone, StandardIntersection};
use crate::math::{Vec2, normalize_angle};
use crate::motion::{PedestrianControl, VehicleControl};
use crate::signal::{SignalColor, SignalGroup, SignalSnapshot};

/// Compute built-in rule-cruise control for a vehicle (background vehicle or ego in `CoreRuleCruise`).
///
/// Requirements:
/// - Stay centered on its assigned lane and follow the lane speed limit.
/// - Stop smoothly before the lane's stop line when its signal group is Red or Yellow.
/// - Follow leading vehicles / stopped accident obstacles in the same lane using a deterministic
///   IDM-like car-following rule.
/// - Return a [`VehicleControl`] strictly within the vehicle's `VehicleKinematicsParams` bounds.
pub fn decide_vehicle_rule_cruise(
    entity: &Entity,
    map: &StandardIntersection,
    signals: &SignalSnapshot,
    all_snapshots: &[EntitySnapshot],
) -> VehicleControl {
    let EntityMotionModel::Vehicle {
        params,
        state,
        lane_id,
    } = &entity.model
    else {
        unreachable!("vehicle policy requires a vehicle");
    };
    let lane = lane_id.map(|id| map.lane(id).expect("assigned lane exists"));
    let position = entity.pose.position.xy();
    let heading = lane.map_or(entity.pose.yaw, |lane| lane.heading);
    let (sin, cos) = heading.sin_cos();
    let forward = Vec2::new(cos, sin);
    let lateral = Vec2::new(-sin, cos);
    let speed = state.longitudinal_speed;
    let mut target_speed = lane.map_or(params.speed_max, |lane| {
        lane.speed_limit.min(params.speed_max)
    });
    let front = extent(entity.footprint, entity.pose.yaw, forward);
    let mut braking = 0.0_f64;
    if let Some(lane) = lane
        && let (Some(line), Some(group)) = (lane.stop_line, lane.signal_group)
        && color(signals, group) != SignalColor::Green
    {
        let distance = Vec2::new(line.x - position.x, line.y - position.y).dot(forward) - front;
        if distance >= -1e-6 {
            let clearance = (distance - 0.25).max(0.0);
            let safe_speed = (-params.acceleration_min * clearance).sqrt();
            target_speed = target_speed.min(safe_speed);
            if speed > 0.0 && speed >= safe_speed {
                braking = speed * speed / (2.0 * clearance.max(0.1));
            }
        }
    }
    let origin = lane.map_or(position, |lane| lane.start);
    let offset = Vec2::new(position.x - origin.x, position.y - origin.y).dot(lateral);
    let target_heading = heading - offset.atan2(3.0 + speed.abs() * 0.8);
    let half_width = lane.map_or_else(
        || extent(entity.footprint, entity.pose.yaw, lateral),
        |lane| lane.width * 0.5,
    );
    let mut leader = None;
    for other in all_snapshots {
        if other.id == entity.id || other.kind == EntityKind::Pedestrian {
            continue;
        }
        let delta = Vec2::new(
            other.pose.position.x - position.x,
            other.pose.position.y - position.y,
        );
        let distance = delta.dot(forward);
        if distance > 0.0
            && (offset + delta.dot(lateral)).abs()
                < half_width + extent(other.footprint, other.pose.yaw, lateral)
        {
            let gap = distance - front - extent(other.footprint, other.pose.yaw, forward);
            if leader.is_none_or(|(nearest, _)| gap < nearest) {
                leader = Some((gap, other.linear_velocity.xy().dot(forward)));
            }
        }
    }
    let mut acceleration = target_speed - speed;
    if braking > 0.0 {
        acceleration = acceleration.min(-braking);
    }
    if let Some((gap, leading_speed)) = leader {
        let desired_gap = 2.0 + speed.max(0.0) * (1.2 + (speed - leading_speed).max(0.0) * 0.25);
        acceleration = acceleration.min(0.8 * (gap - desired_gap) + 0.5 * (leading_speed - speed));
    }
    VehicleControl {
        acceleration: acceleration.clamp(params.acceleration_min, params.acceleration_max),
        target_steering_angle: (1.5
            * normalize_angle(target_heading - normalize_angle(entity.pose.yaw)))
        .clamp(-params.steering_angle_max, params.steering_angle_max),
    }
}

fn color(signals: &SignalSnapshot, group: SignalGroup) -> SignalColor {
    match group {
        SignalGroup::NorthSouth => signals.north_south,
        SignalGroup::EastWest => signals.east_west,
    }
}

fn extent(footprint: Footprint, yaw: f64, axis: Vec2) -> f64 {
    match footprint {
        Footprint::Rectangle { length, width } => {
            let (sin, cos) = yaw.sin_cos();
            0.5 * length * axis.dot(Vec2::new(cos, sin)).abs()
                + 0.5 * width * axis.dot(Vec2::new(-sin, cos)).abs()
        }
        Footprint::Circle { radius } => radius,
    }
}

fn crossing_axes(point: Vec2, zone: &CrosswalkZone) -> (f64, f64) {
    match zone.arm {
        CardinalDirection::North | CardinalDirection::South => (point.x, point.y),
        CardinalDirection::East | CardinalDirection::West => (point.y, point.x),
    }
}

fn crosses(from: Vec2, to: Vec2, zone: &CrosswalkZone) -> bool {
    let (start, start_along) = crossing_axes(from, zone);
    let (end, end_along) = crossing_axes(to, zone);
    let (near, low) = crossing_axes(zone.bounds.min, zone);
    let (far, high) = crossing_axes(zone.bounds.max, zone);
    if !((start <= near && end >= far) || (start >= far && end <= near)) {
        return false;
    }
    let at_center = start_along + (end_along - start_along) * (-start / (end - start));
    (low..=high).contains(&at_center)
}

fn crossing_ends(position: Vec2, zone: &CrosswalkZone, sidewalk_width: f64) -> (Vec2, Vec2) {
    let (across, _) = crossing_axes(position, zone);
    let (a, _) = crossing_axes(zone.end_a, zone);
    let extend = |end: Vec2| {
        let (side, _) = crossing_axes(end, zone);
        let offset = side.signum() * sidewalk_width * 0.5;
        match zone.arm {
            CardinalDirection::North | CardinalDirection::South => Vec2::new(end.x + offset, end.y),
            CardinalDirection::East | CardinalDirection::West => Vec2::new(end.x, end.y + offset),
        }
    };
    if across.signum() == a.signum() {
        (extend(zone.end_a), extend(zone.end_b))
    } else {
        (extend(zone.end_b), extend(zone.end_a))
    }
}

fn crossing_is_clear(zone: &CrosswalkZone, snapshots: &[EntitySnapshot], walk_speed: f64) -> bool {
    let (near, low) = crossing_axes(zone.bounds.min, zone);
    let (far, high) = crossing_axes(zone.bounds.max, zone);
    let horizon = (far - near) / walk_speed + 1.0;
    let (across_axis, along_axis) = match zone.arm {
        CardinalDirection::North | CardinalDirection::South => {
            (Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0))
        }
        CardinalDirection::East | CardinalDirection::West => {
            (Vec2::new(0.0, 1.0), Vec2::new(1.0, 0.0))
        }
    };
    !snapshots.iter().any(|other| {
        if other.kind == EntityKind::Pedestrian {
            return false;
        }
        let (across, along) = crossing_axes(other.pose.position.xy(), zone);
        let (across_speed, along_speed) = crossing_axes(other.linear_velocity.xy(), zone);
        let across_end = across + across_speed * horizon;
        let along_end = along + along_speed * horizon;
        let half_width = extent(other.footprint, other.pose.yaw, across_axis);
        let half_length = extent(other.footprint, other.pose.yaw, along_axis);
        across.min(across_end) - half_width <= far
            && across.max(across_end) + half_width >= near
            && along.min(along_end) - half_length <= high
            && along.max(along_end) + half_length >= low
    })
}

/// Compute built-in navigation, crossing, jaywalking, and crowd-avoidance control for a pedestrian.
///
/// Returns `(next_behavior_state, control, jaywalk_completed)`.
///
/// Requirements:
/// - Normal pedestrians walk along `patrol_waypoints` on sidewalks (`SidewalkWalk`).
/// - At crosswalk entrances, inspect the bound crosswalk signal group (`WaitingAtCrosswalk`):
///   wait on Red/Yellow, enter on Green if approaching vehicle TTC is safe (`Crossing`).
/// - When in `Jaywalking { target, speed }`, cross directly across the roadway toward `target`
///   at `speed`; once `target` is reached, set `jaywalk_completed = true` and return to `SidewalkWalk`.
/// - Apply deterministic crowd avoidance repulsion against nearby pedestrians using `all_snapshots`
///   sorted by `EntityId` (never depend on unstable hash order).
/// - Output [`PedestrianControl`] strictly within `PedestrianMotionParams` bounds.
pub fn decide_pedestrian_behavior(
    entity: &Entity,
    map: &StandardIntersection,
    signals: &SignalSnapshot,
    all_snapshots: &[EntitySnapshot],
) -> (PedestrianBehaviorState, PedestrianControl, bool) {
    let EntityMotionModel::Pedestrian {
        params,
        behavior,
        patrol_waypoints,
        ..
    } = &entity.model
    else {
        unreachable!("pedestrian policy requires a pedestrian");
    };
    let position = entity.pose.position.xy();
    let distance = |target: Vec2| (target.x - position.x).hypot(target.y - position.y);
    let walk_speed = params.speed_max.min(1.45);
    let mut next = *behavior;
    let mut completed = false;
    let mut repulsion = false;
    let mut desired = Vec2::ZERO;
    let mut walk = |target: Vec2, speed: f64| {
        let length = distance(target);
        if length > 0.0 {
            let speed = speed.min(length * 3.0);
            desired = Vec2::new(
                (target.x - position.x) / length * speed,
                (target.y - position.y) / length * speed,
            );
        }
    };
    let nearest_waypoint = |target| {
        let distance = |point: Vec2, target: Vec2| (point.x - target.x).hypot(point.y - target.y);
        patrol_waypoints
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance(**a, target).total_cmp(&distance(**b, target)))
            .map_or(0, |(index, _)| index)
    };
    match *behavior {
        PedestrianBehaviorState::SidewalkWalk { waypoint_index } => {
            if let Some(&target) = patrol_waypoints.get(waypoint_index) {
                if distance(target) < 0.35 {
                    next = PedestrianBehaviorState::SidewalkWalk {
                        waypoint_index: (waypoint_index + 1) % patrol_waypoints.len(),
                    };
                } else if let Some(zone) = map
                    .crosswalks
                    .iter()
                    .find(|zone| crosses(position, target, zone))
                {
                    let (entrance, _) = crossing_ends(position, zone, map.config.sidewalk_width);
                    if distance(entrance) < 0.35 {
                        next = PedestrianBehaviorState::WaitingAtCrosswalk {
                            crosswalk_id: zone.id,
                        };
                    } else {
                        walk(entrance, walk_speed);
                        repulsion = true;
                    }
                } else {
                    walk(target, walk_speed);
                    repulsion = true;
                }
            }
        }
        PedestrianBehaviorState::WaitingAtCrosswalk { crosswalk_id } => {
            let zone = map
                .crosswalk(crosswalk_id)
                .expect("assigned crosswalk exists");
            if color(signals, zone.signal_group) == SignalColor::Green
                && crossing_is_clear(zone, all_snapshots, walk_speed)
            {
                let (_, target) = crossing_ends(position, zone, map.config.sidewalk_width);
                next = PedestrianBehaviorState::Crossing {
                    crosswalk_id,
                    target,
                };
                walk(target, walk_speed);
            }
        }
        PedestrianBehaviorState::Crossing { target, .. } => {
            if distance(target) < 0.35 {
                let index = nearest_waypoint(target);
                let waypoint_index = if patrol_waypoints
                    .get(index)
                    .is_some_and(|&waypoint| distance(waypoint) < 0.35)
                {
                    (index + 1) % patrol_waypoints.len()
                } else {
                    index
                };
                next = PedestrianBehaviorState::SidewalkWalk { waypoint_index };
            } else {
                walk(target, walk_speed);
                repulsion = true;
            }
        }
        PedestrianBehaviorState::Jaywalking { target, speed } => {
            if distance(target) < 0.35 {
                next = PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: nearest_waypoint(position),
                };
                completed = true;
            } else {
                walk(target, speed);
                repulsion = true;
            }
        }
    }
    if repulsion {
        let forward = desired;
        for other in all_snapshots {
            if other.id != entity.id && other.kind == EntityKind::Pedestrian {
                let dx = position.x - other.pose.position.x;
                let dy = position.y - other.pose.position.y;
                let gap = dx.hypot(dy);
                if gap > 0.0 && gap < 1.2 && forward.dot(Vec2::new(dx, dy)) <= 0.0 {
                    let force = 4.0 * (1.2 - gap);
                    desired.x += dx / gap * force;
                    desired.y += dy / gap * force;
                }
            }
        }
    }
    let speed = desired.x.hypot(desired.y);
    if speed > params.speed_max {
        desired = Vec2::new(
            desired.x / speed * params.speed_max,
            desired.y / speed * params.speed_max,
        );
    }
    (next, PedestrianControl::TargetVelocity(desired), completed)
}
