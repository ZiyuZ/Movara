use super::*;
use std::sync::Arc;
/// Immutable runtime indexes built once per road network.
#[derive(Debug)]
pub struct CompiledMap {
    surface: SurfaceIndex,
    pub(super) scenery: crate::scenery::StaticIndex,
    pub(super) cycle_obstacles: Vec<Vec<crate::scenery::Intrusion>>,
    pub(super) conflict_graph: ConflictGraph,
    pub(super) lane_signs: Arc<Vec<signs::LaneSigns>>,
    pub(super) sign_variants: indications::SignVariants,
    pub(super) motor_entries: Vec<usize>,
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
    /// Space occupied by the curbside landing at each end of a shared path.
    pub(super) landing_insets: Vec<[f64; 2]>,
    pub(super) walk_graph: navigation::WalkGraph,
    pub(super) pedestrian_crossings: Vec<Option<PedestrianCrossing>>,
    pub(super) signal_samples: Vec<Vec<Vec3>>,
}
impl CompiledMap {
    /// The two walking paths including their kerb approaches, in travel
    /// order. The index is into NetworkView::crosswalks. Paint alone does
    /// not guarantee a connection between walkable areas.
    pub fn crossing_paths(&self, index: usize) -> Option<[&[Vec3]; 2]> {
        let crossing = self.pedestrian_crossings.get(index)?.as_ref()?;
        Some(
            crossing
                .sidewalks
                .map(|(side, _)| crossing.path_from(side).points.as_slice()),
        )
    }

    /// Query a proposed spawn or a replay pose against fixed objects.
    /// Returns the deepest overlap (kind, map-local index, metres).
    pub fn static_overlap(
        &self,
        pose: Pose3,
        footprint: crate::Footprint,
        height: f64,
    ) -> Option<(crate::StaticKind, usize, f64)> {
        self.scenery.overlap(pose, footprint, height)
    }

    pub(super) fn blocked_spawn(&self, car: &Vehicle, config: WorldConfig) -> bool {
        let (length, width, height) = car.dimensions(config);
        self.static_overlap(
            car.pose,
            crate::Footprint::Rectangle { length, width },
            height,
        )
        .is_some()
    }

    /// Density replenishment inserts a road user at rest. Reserve the
    /// same walking strip as the crossing decision, including its landings.
    /// A point-in-time overlap check can otherwise put a stopped bike
    /// immediately in front of a walker who has already stepped off the kerb.
    pub(super) fn blocks_crosswalk(&self, vehicle: &Vehicle, config: WorldConfig) -> bool {
        let body = lateral::Body::observed(vehicle, config);
        self.pedestrian_crossings
            .iter()
            .flatten()
            .any(|crossing| crossing.occupied_by(body))
    }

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
            preferred[entry] = true;
        }
        let mut candidates = Vec::new();
        for (index, lane) in network.driving_lanes.iter().enumerate() {
            debug_assert_eq!(lane.index, index);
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
        let kerbs = sidewalks.len();
        for points in &network.view.plaza_walks {
            // Plaza guides have no physical kerbs. Allow a metre either side for rejoining.
            sidewalks.push(WalkingPath::sidewalk(points, 2.)?);
        }
        let scenery = crate::scenery::StaticIndex::build(&network)?;
        let pedestrian_crossings = network
            .view
            .crosswalks
            .iter()
            .map(|crosswalk| connect_crosswalk(crosswalk, &mut sidewalks, kerbs, &scenery))
            .collect::<Result<Vec<_>, _>>()?;
        let mut landing_insets = vec![[0_f64; 2]; sidewalks.len()];
        for crossing in pedestrian_crossings.iter().flatten() {
            for (index, station) in crossing.sidewalks {
                let ends = [station, sidewalks[index].length() - station];
                for (inset, at) in landing_insets[index].iter_mut().zip(ends) {
                    // A zebra crossing at the end of the strip may be
                    // offset from the seam. Leave mid-block paths intact.
                    if at <= crossing.half_width + 1.5 {
                        *inset = inset.max(at + crossing.half_width);
                    }
                }
            }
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
        let cycle_obstacles = network
            .driving_lanes
            .iter()
            .map(|lane| scenery.intrusions(lane, crate::entity::CYCLIST_HEIGHT))
            .collect();
        Ok(Self {
            surface: SurfaceIndex::new(&network),
            scenery,
            cycle_obstacles,
            lane_signs,
            sign_variants,
            motor_entries: network
                .entry_lanes
                .iter()
                .copied()
                .filter(|&i| network.is_motor_entry(i))
                .collect(),
            candidates,
            carla_tm_crossings: carla_driver::crossing_lanes(&network, &conflict_graph),
            signal_samples: visibility::signal_samples(&network)?,
            walk_graph: navigation::WalkGraph::new(
                &sidewalks,
                &pedestrian_crossings,
                network.view.sidewalks.len(),
            )?,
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
            landing_insets,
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
