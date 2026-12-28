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
    lane_bikes: Vec<usize>,
    pub boxes: std::sync::Arc<[super::visibility::SightBox]>,
    pub walkers: SpatialIndex,
    pub ids: std::sync::Arc<[u64]>,
    live_words: Vec<u64>,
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
        let people: Vec<_> = world
            .pedestrians
            .walkers
            .iter()
            .cloned()
            .chain(world.path_riders())
            .map(std::sync::Arc::new)
            .collect();
        let walkers = SpatialIndex::new(people.iter().map(|p| {
            walk_speed = walk_speed.max(p.speed);
            p.pose.position
        }));
        // One actor-to-diagnostic mapping for every observer, including
        // objects outside the current sensor range.
        let mut ids: Vec<_> = world
            .road_users()
            .map(|v| v.id)
            .chain(people.iter().map(|p| p.id))
            .chain(world.environment.hazards.iter().map(|h| h.id))
            .collect();
        ids.sort_unstable();
        // IDs normally grow in a compact range. Share a membership test
        // between drivers and cap its memory by the live population.
        // Sparse IDs from imported scenarios still use the sorted list.
        let words = ids.last().map_or(0, |&id| {
            (id / 64 + 1).min(ids.len().div_ceil(4) as u64) as usize
        });
        let mut live_words = vec![0; words];
        for &id in &ids {
            if id / 64 >= words as u64 {
                break;
            }
            live_words[(id / 64) as usize] |= 1 << (id % 64);
        }
        Self {
            live_words,
            ids: ids.into(),
            boxes: boxes.into(),
            vehicles,
            people,
            lane_bikes: world
                .traffic
                .cyclists
                .iter()
                .enumerate()
                .filter_map(|(i, b)| (!b.on_path()).then_some(i))
                .collect(),
            walkers,
            radius,
            vehicle_speed,
            walk_speed,
        }
    }

    pub fn contains_id(&self, id: u64) -> bool {
        if id / 64 < self.live_words.len() as u64 {
            self.live_words[(id / 64) as usize] & (1 << (id % 64)) != 0
        } else {
            self.ids.binary_search(&id).is_ok()
        }
    }

    pub fn road_user_at<'a>(&self, world: &'a World, i: usize) -> &'a super::Vehicle {
        let traffic = &world.traffic;
        traffic
            .vehicles
            .get(i)
            .unwrap_or_else(|| &traffic.cyclists[self.lane_bikes[i - traffic.vehicles.len()]])
    }
}
