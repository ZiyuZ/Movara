//! Compare one-sided lane geometry at internal profile breaks and directed links.
use super::{LaneKey, RoadNetwork};
use crate::{CoreError, CurveSample3D, math::normalize_angle};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct LaneJoin {
    pub from: LaneKey,
    pub to: LaneKey,
    pub from_road_s: f64,
    pub to_road_s: f64,
    pub gap_m: f64,
    pub heading_delta_rad: f64,
    pub pitch_delta_rad: f64,
    pub roll_delta_rad: f64,
    pub curvature_delta_per_m: f64,
}

impl LaneJoin {
    fn between(from: (&LaneKey, f64, CurveSample3D), to: (&LaneKey, f64, CurveSample3D)) -> Self {
        let (from, from_road_s, a) = from;
        let (to, to_road_s, b) = to;
        let (p, q) = (a.position, b.position);
        Self {
            from: from.clone(),
            to: to.clone(),
            from_road_s,
            to_road_s,
            gap_m: (p.x - q.x).hypot(p.y - q.y).hypot(p.z - q.z),
            heading_delta_rad: normalize_angle(b.heading - a.heading),
            pitch_delta_rad: b.pitch - a.pitch,
            roll_delta_rad: b.roll - a.roll,
            curvature_delta_per_m: b.curvature - a.curvature,
        }
    }
}

impl RoadNetwork {
    /// Signed changes follow travel, including on lanes traversing a road backwards.
    /// A curvature step alone is normal at a tangent line-to-arc join.
    pub fn lane_joins(&self) -> Result<Vec<LaneJoin>, CoreError> {
        let mut joins = Vec::new();
        for lane in &self.driving_lanes {
            let axis = &self.axes[lane.path.axis];
            let forward = lane.road_s_direction > 0.;
            let end = lane.road_at(lane.length);
            let mut points = lane.path.breakpoints(axis);
            if !forward {
                points.reverse();
            }
            for s in points {
                if (end - s) * lane.road_s_direction <= 0. {
                    continue;
                }
                let a = lane.path.evaluate_side(axis, s, forward, forward)?;
                let b = lane.path.evaluate_side(axis, s, forward, !forward)?;
                joins.push(LaneJoin::between((&lane.key, s, a), (&lane.key, s, b)));
            }
            for &index in &lane.successors {
                let to = &self.driving_lanes[index];
                let a = self.sample_lane_geometry(lane.index, lane.length)?;
                let b = self.sample_lane_geometry(index, 0.)?;
                joins.push(LaneJoin::between(
                    (&lane.key, end, a),
                    (&to.key, to.road_s_start, b),
                ));
            }
        }
        Ok(joins)
    }
}
