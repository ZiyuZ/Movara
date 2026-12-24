use super::*;
use std::sync::Arc;
/// Immutable runtime indexes built once per road network.
#[derive(Debug)]
pub struct CompiledMap {
    surface: SurfaceIndex,
    pub(super) conflict_graph: ConflictGraph,
    pub(super) lane_signs: Arc<Vec<signs::LaneSigns>>,
    pub(super) sign_variants: indications::SignVariants,
    pub(super) candidates: Vec<(usize, usize)>,
    pub(super) network: RoadNetwork,
    pub(super) lane_permissions: lane_permissions::LanePermissions,
    pub(super) carla_tm_crossings: Vec<bool>,
    pub(super) curve_limits: Vec<Vec<f64>>,
    pub(super) cyclist_curve_limits: Vec<Vec<f64>>,
    pub(super) downstream_signals: Vec<Vec<(u64, usize)>>,
    pub(super) through_downstream_signals: Vec<Vec<(u64, usize)>>,
    pub(super) left_downstream_signals: Vec<Vec<(u64, usize)>>,
    pub(super) approach_downstream_signals: Vec<Vec<(u64, usize)>>,
    pub(super) sidewalks: Vec<WalkingPath>,
    pub(super) walk_graph: navigation::WalkGraph,
    pub(super) pedestrian_crossings: Vec<Option<PedestrianCrossing>>,
    pub(super) signal_samples: Vec<Vec<Vec3>>,
}
impl CompiledMap {
    pub fn curb_sites(&self) -> impl Iterator<Item = (usize, f64, crate::TrafficSign)> + '_ {
        self.network
            .driving_lanes
            .iter()
            .filter(|l| {
                !l.bicycle_only
                    && !l.is_junction_lane
                    && l.right_adjacent_lane.is_none()
                    && l.can_traverse_from(0.)
            })
            .flat_map(|l| {
                self.lane_signs[l.index]
                    .curb_sites(l.length)
                    .map(move |(station, rule)| (l.index, station, rule))
            })
    }
    pub fn network(&self) -> &RoadNetwork {
        &self.network
    }
    pub fn conflict_graph(&self) -> &ConflictGraph {
        &self.conflict_graph
    }
    pub fn new(network: RoadNetwork) -> Result<Self, CoreError> {
        let lane_count = network.driving_lanes.len();
        let mut preferred = vec![false; lane_count];
        for &entry in &network.entry_lanes {
            let lane = preferred
                .get_mut(entry)
                .ok_or_else(|| map_error(format!("unknown entry lane {entry}")))?;
            *lane = true;
        }
        let mut candidates = Vec::new();
        for (index, lane) in network.driving_lanes.iter().enumerate() {
            positive_parameter("lane.length", lane.length)?;
            lane.validate_geometry()?;
            lane.validate_speeds()?;
            if lane.index != index
                || lane.widths.len() != lane.polyline.len()
                || lane.polyline.len() < 2
                || lane
                    .predecessors
                    .iter()
                    .chain(&lane.successors)
                    .any(|&next| next >= lane_count)
                || lane.opposing_lane.is_some_and(|opposite| {
                    network.driving_lanes.get(opposite).is_none_or(|other| {
                        other.opposing_lane != Some(index)
                            || other.road_s_direction == lane.road_s_direction
                            || other.key.opposite == lane.key.opposite
                            || other.key.road_id != lane.key.road_id
                            || other.key.section_index != lane.key.section_index
                            || other.key.lane_id != lane.key.lane_id
                    })
                })
                || [
                    lane.left_adjacent_lane,
                    lane.right_adjacent_lane,
                    lane.merge_into,
                ]
                .into_iter()
                .flatten()
                .any(|next| next >= lane_count || next == index)
            {
                return Err(map_error(format!(
                    "lane {index} has invalid indexing, geometry, or successors"
                )));
            }
            if !lane.closed_motor
                && !lane.bicycle_only
                && lane.taper_lane.is_none()
                && !lane.path.zero_width()
            {
                let priority = if preferred[index] {
                    0
                } else if !lane.is_junction_lane && lane.length >= 12.0 {
                    1
                } else {
                    2
                };
                candidates.push((priority, index));
            }
        }
        candidates.sort_unstable();
        let mut lane_permissions = lane_permissions::LanePermissions::build(&network)?;
        lane_permissions.guidance = Arc::new(crate::network::guidance::Guidance::new(
            &network,
            &lane_permissions,
            network.exit_lanes.iter().copied(),
        ));
        let mut lane_signs = Arc::new(signs::LaneSigns::build(&network)?);
        let sign_variants = indications::SignVariants::new(&network, &mut lane_signs);
        let mut curve_limits = Vec::with_capacity(network.driving_lanes.len());
        let mut cyclist_curve_limits = Vec::with_capacity(network.driving_lanes.len());
        for lane in &network.driving_lanes {
            let (cars, bikes) = curve_speed_limits(&network, lane)?;
            curve_limits.push(cars);
            cyclist_curve_limits.push(bikes);
        }
        let mut sidewalks = walking::connect_sidewalks(&network)?;
        let conflict_graph = ConflictGraph::build(&network.driving_lanes);
        let pedestrian_crossings = network
            .view
            .crosswalks
            .iter()
            .map(|crosswalk| connect_crosswalk(crosswalk, &sidewalks))
            .collect::<Result<Vec<_>, _>>()?;
        for points in &network.view.plaza_walks {
            let mut path = WalkingPath::new(points)?;
            path.offset = 0.43;
            sidewalks.push(path);
        }
        let mut downstream_signals = vec![Vec::new(); lane_count];
        let mut through_downstream_signals = vec![Vec::new(); lane_count];
        let mut left_downstream_signals = vec![Vec::new(); lane_count];
        let mut approach_downstream_signals = vec![Vec::new(); lane_count];
        for junction in &network.signalized_junctions {
            for (direction, lanes) in junction.downstream.iter().enumerate() {
                for &lane in lanes {
                    downstream_signals
                        .get_mut(lane)
                        .ok_or_else(|| map_error("invalid downstream signal lane"))?
                        .push((junction.junction_id, direction));
                }
            }
            for (direction, lanes) in junction.through_downstream.iter().enumerate() {
                for &lane in lanes {
                    through_downstream_signals
                        .get_mut(lane)
                        .ok_or_else(|| map_error("invalid downstream signal lane"))?
                        .push((junction.junction_id, direction));
                }
            }
            for (direction, lanes) in junction.left_downstream.iter().enumerate() {
                for &lane in lanes {
                    left_downstream_signals
                        .get_mut(lane)
                        .ok_or_else(|| map_error("invalid downstream signal lane"))?
                        .push((junction.junction_id, direction));
                }
            }
            for (approach, lanes) in junction.approach_downstream.iter().enumerate() {
                for &lane in lanes {
                    approach_downstream_signals
                        .get_mut(lane)
                        .ok_or_else(|| map_error("invalid downstream signal lane"))?
                        .push((junction.junction_id, approach));
                }
            }
        }
        Ok(Self {
            surface: SurfaceIndex::new(&network),
            lane_signs,
            sign_variants,
            candidates,
            carla_tm_crossings: carla_driver::crossing_lanes(&network, &conflict_graph),
            signal_samples: visibility::signal_samples(&network)?,
            walk_graph: navigation::WalkGraph::new(&sidewalks, &pedestrian_crossings)?,
            conflict_graph,
            network,
            lane_permissions,
            curve_limits,
            cyclist_curve_limits,
            downstream_signals,
            through_downstream_signals,
            left_downstream_signals,
            approach_downstream_signals,
            sidewalks,
            pedestrian_crossings,
        })
    }
}
/// Midpoint lookup includes the longest segment's half-length, so coarse
/// imported lanes cannot leave a gap between adjacent samples.
#[derive(Debug)]
struct SurfaceIndex {
    segments: Vec<(usize, usize)>,
    points: spatial::SpatialIndex,
    radius: f64,
}
impl SurfaceIndex {
    fn new(network: &RoadNetwork) -> Self {
        let mut segments = Vec::new();
        let mut points = Vec::new();
        let mut radius: f64 = 0.;
        for lane in &network.driving_lanes {
            if lane.bicycle_only {
                continue;
            }
            for (i, p) in lane.polyline.windows(2).enumerate() {
                segments.push((lane.index, i));
                points.push(geometry::blend_point(p[0], p[1], 0.5));
                let half = (p[0].x - p[1].x).hypot(p[0].y - p[1].y) * 0.5;
                radius = radius.max(half + lane.widths[i].max(lane.widths[i + 1]) * 0.5 + 0.5);
            }
        }
        Self {
            segments,
            points: spatial::SpatialIndex::new(points.into_iter()),
            radius,
        }
    }
}

pub(super) struct Projection {
    pub lane: usize,
    pub station: f64,
    pub width: f64,
    pub distance_squared: f64,
    pub height_delta: f64,
}

impl CompiledMap {
    /// Project only onto nearby motor lanes on the same deck.
    pub(super) fn nearby_lanes(&self, point: Vec3) -> impl Iterator<Item = Projection> + '_ {
        self.surface
            .points
            .within(point, self.surface.radius)
            .filter_map(move |k| {
                let (index, i) = self.surface.segments[k];
                let lane = &self.network.driving_lanes[index];
                let a = lane.polyline[i];
                let b = lane.polyline[i + 1];
                let (f, d2) = walk::projection(point.xy(), a.xy(), b.xy());
                let dz = point.z - (a.z + (b.z - a.z) * f);
                let width = lane.widths[i] + (lane.widths[i + 1] - lane.widths[i]) * f;
                if dz.abs() > 1. || d2 > (width * 0.5 + 0.5).powi(2) {
                    return None;
                }
                Some(Projection {
                    lane: index,
                    station: lane.stations[i] + (lane.stations[i + 1] - lane.stations[i]) * f,
                    width,
                    distance_squared: d2,
                    height_delta: dz,
                })
            })
    }
    pub(super) fn surface_near(&self, point: Vec3) -> Option<(usize, f64)> {
        let score = |p: &Projection| p.distance_squared + p.height_delta.powi(2);
        self.nearby_lanes(point)
            .min_by(|a, b| {
                score(a)
                    .total_cmp(&score(b))
                    .then(a.lane.cmp(&b.lane))
                    .then(a.station.total_cmp(&b.station))
            })
            .map(|p| (p.lane, p.station))
    }
}
