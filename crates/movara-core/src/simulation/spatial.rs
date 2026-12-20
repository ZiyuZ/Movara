//! Step-start broad phase. Store only occupied strips, sorted by x within
//! each strip. Query cost is independent of the extent of an imported map.
use super::{Vec3, World};

const STRIP: f64 = 16.;
fn strip(y: f64) -> i64 {
    (y / STRIP).floor() as i64
}

#[derive(Debug)]
pub(super) struct SpatialIndex {
    points: Vec<(Vec3, usize)>,
    rows: Vec<(i64, usize, usize)>,
}

impl SpatialIndex {
    pub(super) fn new(points: impl Iterator<Item = Vec3>) -> Self {
        let mut points: Vec<_> = points.enumerate().map(|(i, p)| (p, i)).collect();
        points.sort_unstable_by(|(a, _), (b, _)| {
            strip(a.y)
                .cmp(&strip(b.y))
                .then_with(|| a.x.total_cmp(&b.x))
        });
        let mut rows = Vec::new();
        let mut start = 0;
        for row in points.chunk_by(|a, b| strip(a.0.y) == strip(b.0.y)) {
            rows.push((strip(row[0].0.y), start, start + row.len()));
            start += row.len();
        }
        Self { points, rows }
    }

    pub fn within(&self, center: Vec3, radius: f64) -> impl Iterator<Item = usize> + '_ {
        let radius = radius + 1e-8;
        let low = strip(center.y - radius);
        let high = strip(center.y + radius);
        let first = self.rows.partition_point(|r| r.0 < low);
        self.rows[first..]
            .iter()
            .take_while(move |r| r.0 <= high)
            .flat_map(move |&(_, a, b)| {
                let row = &self.points[a..b];
                let start = row.partition_point(|(p, _)| p.x < center.x - radius);
                row[start..]
                    .iter()
                    .take_while(move |(p, _)| p.x <= center.x + radius)
                    .filter(move |(p, _)| (p.y - center.y).abs() <= radius)
                    .map(|&(_, i)| i)
            })
    }

    // Preserve actor order for tie-breaking and floating-point cost accumulation.
    pub fn ordered(&self, center: Vec3, radius: f64) -> Vec<usize> {
        let mut ids: Vec<_> = self.within(center, radius).collect();
        ids.sort_unstable();
        ids
    }
}

pub(super) struct Neighborhood {
    pub vehicles: SpatialIndex,
    pub boxes: std::sync::Arc<[super::visibility::SightBox]>,
    pub walkers: SpatialIndex,
    pub ids: std::sync::Arc<[u64]>,
    pub people: Vec<std::sync::Arc<super::Pedestrian>>,
    pub radius: f64,
    pub vehicle_speed: f64,
    pub walk_speed: f64,
}

impl Neighborhood {
    pub fn new(world: &World) -> Self {
        let mut radius = 0_f64;
        let mut vehicle_speed = 0_f64;
        let mut boxes =
            Vec::with_capacity(world.traffic.vehicles.len() + world.traffic.cyclists.len());
        let vehicles = SpatialIndex::new(world.road_users().map(|v| {
            boxes.push(super::visibility::SightBox::vehicle(world, v));
            let (l, w, _) = v.dimensions(world.config);
            radius = radius.max((l + w) * 0.5).max(l);
            vehicle_speed = vehicle_speed.max(v.speed);
            v.pose.position
        }));
        let mut walk_speed = 0_f64;
        let walkers = SpatialIndex::new(
            world
                .pedestrians
                .walkers
                .iter()
                .chain(&world.pedestrians.sidewalk_cyclists)
                .map(|p| {
                    walk_speed = walk_speed.max(p.speed);
                    p.pose.position
                }),
        );
        // One actor-to-diagnostic mapping for every observer, including
        // objects outside the current sensor range.
        let mut ids: Vec<_> = world
            .road_users()
            .map(|v| v.id)
            .chain(
                world
                    .pedestrians
                    .walkers
                    .iter()
                    .chain(&world.pedestrians.sidewalk_cyclists)
                    .map(|p| p.id),
            )
            .chain(world.environment.hazards.iter().map(|h| h.id))
            .collect();
        ids.sort_unstable();
        Self {
            ids: ids.into(),
            boxes: boxes.into(),
            vehicles,
            people: world
                .pedestrians
                .walkers
                .iter()
                .chain(&world.pedestrians.sidewalk_cyclists)
                .cloned()
                .map(std::sync::Arc::new)
                .collect(),
            walkers,
            radius,
            vehicle_speed,
            walk_speed,
        }
    }
}

impl World {
    pub(super) fn road_user_at(&self, i: usize) -> &super::Vehicle {
        if i < self.traffic.vehicles.len() {
            &self.traffic.vehicles[i]
        } else {
            &self.traffic.cyclists[i - self.traffic.vehicles.len()]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inclusive_search_across_negative_and_positive_strip_boundaries() {
        let points = [
            (3., 16.),
            (3., -16.),
            (-3., 0.),
            (0., 16.001),
            (0., -16.001),
            (16., 0.),
            (100000., 1e6),
            (-16.001, 0.),
        ];
        let index = SpatialIndex::new(points.iter().map(|&(x, y)| Vec3::new(x, y, 0.)));
        for (x, y, r) in [
            (0., 0., 16.),
            (3., -16., 0.),
            (0., -16., 3.),
            (0., 16., 4.),
            (100., -100., 2.),
            (100000., 1e6, 1.),
        ] {
            let expected: Vec<_> = points
                .iter()
                .enumerate()
                .filter(|&(_, &(a, b))| (x - a).abs() <= r && (y - b).abs() <= r)
                .map(|(i, _)| i)
                .collect();
            assert_eq!(index.ordered(Vec3::new(x, y, 0.), r), expected);
        }
    }
}
