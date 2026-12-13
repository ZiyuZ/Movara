//! Fill free sites without replacing existing scene objects or their stable IDs.
use super::super::{
    Footprint, PlanGeometryKind, Pose3, Project, Road, RoadSpec, WIDTH, alignment,
    footprints_overlap,
};
use super::{Result, Value, json};
use movara_core::DeterministicRng;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Options {
    road: Option<i64>,
    trees: bool,
    buildings: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            road: None,
            trees: true,
            buildings: true,
        }
    }
}

#[derive(Clone, Copy)]
struct Lot {
    pose: Pose3,
    length: f64,
    width: f64,
}

impl Lot {
    fn shape(self) -> Footprint {
        Footprint::Rectangle {
            length: self.length,
            width: self.width,
        }
    }

    fn overlaps(self, other: Self) -> bool {
        footprints_overlap(self.shape(), self.pose, other.shape(), other.pose)
    }

    fn corners(self) -> [[f64; 2]; 4] {
        let p = self.pose.position;
        let (s, c) = self.pose.yaw.sin_cos();
        [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|[i, j]| {
            let (u, v) = (i * self.length, j * self.width);
            [p.x + c * u - s * v, p.y + s * u + c * v]
        })
    }

    // The input scene has already passed appearance validation. Bound even
    // concave hand-drawn polygons conservatively after a save and reload.
    fn existing(item: &Value) -> Self {
        if let Some(points) = item["footprint"].as_array() {
            let bounds = |i: usize| {
                points
                    .iter()
                    .map(|p| p[i].as_f64().unwrap())
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                        (a.min(v), b.max(v))
                    })
            };
            let (x0, x1) = bounds(0);
            let (y0, y1) = bounds(1);
            Self {
                pose: Pose3::planar((x0 + x1) * 0.5, (y0 + y1) * 0.5, 0.),
                length: x1 - x0,
                width: y1 - y0,
            }
        } else {
            let p = &item["position"];
            let width = item["crown_diameter"].as_f64().unwrap();
            Self {
                pose: Pose3::planar(p[0].as_f64().unwrap(), p[1].as_f64().unwrap(), 0.),
                length: width,
                width,
            }
        }
    }

    fn cells(self) -> impl Iterator<Item = (i32, i32)> {
        let radius = self.length.hypot(self.width) * 0.5;
        let range =
            move |x: f64| ((x - radius) / 40.).floor() as i32..=((x + radius) / 40.).floor() as i32;
        let p = self.pose.position;
        range(p.x).flat_map(move |x| range(p.y).map(move |y| (x, y)))
    }
}

#[derive(Default)]
struct Occupancy {
    cells: HashMap<(i32, i32), Vec<Lot>>,
    large: Vec<Lot>,
}

impl Occupancy {
    fn add(&mut self, lot: Lot) {
        if lot.length.max(lot.width) > 120. {
            self.large.push(lot);
        } else {
            for key in lot.cells() {
                self.cells.entry(key).or_default().push(lot);
            }
        }
    }

    fn blocked(&self, lot: Lot) -> bool {
        self.large
            .iter()
            .chain(lot.cells().filter_map(|key| self.cells.get(&key)).flatten())
            .any(|&other| lot.overlaps(other))
    }

    // Enclose each arc interval in its midpoint tangent frame. The outermost
    // radius bounds both the tangential reach and the radial deviation.
    fn reserve_road(&mut self, road: &Road, spec: &RoadSpec, curvature: f64) -> Result<()> {
        let left = WIDTH * f64::from(road.reverse) + 6.;
        let right = WIDTH * f64::from(road.forward) + 6.;
        let offset = (left - right) * 0.5;
        let cap = left.max(right);
        let count = (spec.length / 60.)
            .max(spec.length * curvature.abs() / 0.1)
            .ceil() as usize;
        let step = spec.length / count as f64;
        let (reach, deviation) = if curvature == 0. {
            (step * 0.5, 0.)
        } else {
            let outer = curvature.abs().recip() + cap;
            let angle = curvature.abs() * step * 0.5;
            (
                outer * angle.sin(),
                2. * outer * (0.5 * angle).sin().powi(2),
            )
        };
        for i in 0..count {
            let sample = spec.eval_reference_line((i as f64 + 0.5) * step)?;
            let p = sample.position;
            let (s, c) = sample.heading.sin_cos();
            let start = if i == 0 { cap } else { 0. };
            let end = if i + 1 == count { cap } else { 0. };
            let shift = (end - start) * 0.5;
            self.add(Lot {
                pose: Pose3::planar(
                    p.x - s * offset + c * shift,
                    p.y + c * offset + s * shift,
                    sample.heading,
                ),
                length: 2. * reach + start + end,
                width: left + right + 2. * deviation,
            });
        }
        Ok(())
    }
}

fn candidate(
    spec: &RoadSpec,
    curvature: f64,
    station: f64,
    side: i32,
    lanes: i32,
    tree: bool,
    rng: &mut DeterministicRng,
) -> Result<Option<Lot>> {
    let (length, width, setback) = if tree {
        let d = rng.next_range_f64(3.6, 5.);
        (d, d, 10.)
    } else {
        let depth = rng.next_range_f64(12., 18.);
        (rng.next_range_f64(16., 21.), depth, 15. + depth * 0.5)
    };
    let offset = -f64::from(side) * (WIDTH * f64::from(lanes) + setback);
    // An inward offset cannot cross the centre of curvature.
    if curvature * offset + curvature.abs() * width * 0.5 >= 1. {
        return Ok(None);
    }
    let sample = spec.eval_reference_line(station)?;
    let (s, c) = sample.heading.sin_cos();
    let x = sample.position.x - s * offset;
    let y = sample.position.y + c * offset;
    let lot = Lot {
        pose: Pose3::planar(x, y, if tree { 0. } else { sample.heading }),
        length,
        width,
    };
    Ok(Some(lot))
}

pub fn fill(project: &Value, scene: &mut Value, options: Value) -> Result<()> {
    if !options.is_object() {
        return Err("Expected frontage options".into());
    }
    let options: Options = serde_json::from_value(options)?;
    let mut draft = Project::deserialize(project)?;
    draft.roads.sort_unstable_by_key(|r| r.id);
    if let Some(id) = options.road
        && !draft.roads.iter().any(|r| r.id == id)
    {
        return Err(format!("Unknown road ID {id}").into());
    }

    let mut occupied = Occupancy::default();
    let mut ids = HashSet::new();
    for kind in ["plazas", "buildings", "trees"] {
        for item in scene[kind].as_array().unwrap() {
            ids.insert(item["id"].as_str().unwrap().to_owned());
            occupied.add(Lot::existing(item));
        }
    }

    // Reserve the entire network, including bridges and unselected roads.
    let mut targets = Vec::new();
    for road in &draft.roads {
        let (geometry, elevations) = alignment::reference(road)?;
        let curvature = match geometry.kind {
            PlanGeometryKind::Arc { curvature } => curvature,
            _ => 0.,
        };
        let spec = road.spec(geometry, elevations);
        occupied.reserve_road(road, &spec, curvature)?;
        if road.elevation == 0. && options.road.is_none_or(|id| id == road.id) {
            targets.push((road, spec, curvature));
        }
    }

    let seed = scene["seed"].as_f64().unwrap_or(0.) as i64 as u64;
    scene["streetscape"] = json!(true);
    for (road, spec, curvature) in targets {
        // Preserve the editor's ID convention: -1 is left of increasing station.
        for (side, lanes) in [(-1, road.reverse), (1, road.forward)] {
            for (kind, enabled, spacing) in [
                ("buildings", options.buildings, 24.),
                ("trees", options.trees, 14.),
            ] {
                if !enabled {
                    continue;
                }
                let tree = kind == "trees";
                let count = (spec.length / spacing).floor() as usize;
                for i in 0..count {
                    let id = format!("front-{}-{side}-{kind}-{i}", road.id);
                    if ids.contains(&id) {
                        continue;
                    }
                    // A per-site stream keeps skipped sites independent of edits.
                    // 53 road ID bits leave 11 for side, kind and up to
                    // 464 tree positions on the longest allowed arc.
                    let site = 4 * i as u64 + 2 * u64::from(side > 0) + u64::from(tree);
                    let mut rng =
                        DeterministicRng::from_seed_and_entity(seed, (road.id as u64) << 11 | site);
                    let station = spec.length * ((i as f64 + 0.5) / count as f64);
                    let Some(lot) =
                        candidate(&spec, curvature, station, side, lanes, tree, &mut rng)?
                    else {
                        continue;
                    };
                    if occupied.blocked(lot) {
                        continue;
                    }
                    occupied.add(lot);
                    let level = rng.next_u64() % 5;
                    let item = if tree {
                        let p = lot.pose.position;
                        json!({"id":id,"position":[p.x,p.y,0.],"height":6+level,"crown_diameter":lot.width})
                    } else {
                        json!({"id":id,"footprint":lot.corners(),"height":(2+level) as f64*3.3,"elevation":0.})
                    };
                    scene[kind].as_array_mut().unwrap().push(item);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> Value {
        json!({"trees":[], "plazas":[], "buildings":[]})
    }

    #[test]
    fn long_diagonal_keeps_all_sites_and_reloads() {
        let project = json!({"version":1,"roads":[
            {"id":6,"start":[-1500,-2000],"end":[1500,2000],"forward":1,"reverse":1}
        ]});
        let mut scene = empty();
        fill(&project, &mut scene, json!({})).unwrap();
        assert_eq!(scene["trees"].as_array().unwrap().len(), 714);
        assert_eq!(scene["buildings"].as_array().unwrap().len(), 416);
        let edge = &scene["buildings"][0]["footprint"];
        let delta = |i: usize| edge[1][i].as_f64().unwrap() - edge[0][i].as_f64().unwrap();
        assert!((4. * delta(0) - 3. * delta(1)).abs() < 1e-8);
        let mut saved = serde_json::from_str(&scene.to_string()).unwrap();
        super::super::appearance::validate(&saved).unwrap();
        fill(&project, &mut saved, json!({})).unwrap();
        assert_eq!(scene, saved);
    }

    #[test]
    fn curved_sites_follow_each_lane_edge() {
        let project = json!({"version":1,"roads":[
            {"id":1,"start":[-120,0],"end":[120,0],"forward":4,"reverse":1,"bend":40},
            {"id":2,"start":[-120,100],"end":[120,100],"forward":2,"reverse":2}
        ]});
        let mut scene = empty();
        fill(&project, &mut scene, json!({"road":1,"buildings":false})).unwrap();
        assert_eq!(scene["buildings"], json!([]));
        let trees = scene["trees"].as_array().unwrap();
        assert_eq!(trees.len(), 36);
        // Arc centre (0,-160), radius 200 m.
        for tree in trees {
            let p = &tree["position"];
            let radius = p[0].as_f64().unwrap().hypot(p[1].as_f64().unwrap() + 160.);
            let expected = if tree["id"].as_str().unwrap().starts_with("front-1--1-") {
                213.5
            } else {
                176.
            };
            assert!((radius - expected).abs() < 1e-8);
        }
        fill(&project, &mut scene, json!({"road":1,"trees":false})).unwrap();
        assert!(!scene["buildings"].as_array().unwrap().is_empty());
        assert!(fill(&project, &mut scene, json!({"road":8})).is_err());
        assert!(fill(&project, &mut scene, json!({"tree":true})).is_err());
    }

    #[test]
    fn stable_order_and_clearance_around_existing_objects_and_bridges() {
        let mut project = json!({"version":1,"roads":[
            {"id":3,"start":[70,-90],"end":[70,90],"forward":1,"reverse":1,"elevation":7},
            {"id":2,"start":[-80,-90],"end":[-80,90],"forward":1,"reverse":1,"bend":15},
            {"id":1,"start":[-180,0],"end":[180,0],"forward":1,"reverse":1},
            {"id":5,"start":[0,-110],"end":[0,110],"forward":1,"reverse":1}
        ]});
        let original = json!({"seed":17,"bridges":true,"asphalt":false,
            "plazas":[{"id":"square","elevation":0,"footprint":[[110,7],[170,7],[170,44],[110,44]]}],
            "trees":[{"id":"front-1-1-trees-20","position":[-145,-13,0],"height":12,"crown_diameter":12}],
            "buildings":[{"id":"inn","elevation":0,"height":7,"footprint":[[-175,9],[-125,9],[-125,38],[-175,38]]}]
        });
        let mut scene = original.clone();
        let options = json!({"road":1});
        fill(&project, &mut scene, options.clone()).unwrap();
        super::super::appearance::validate(&scene).unwrap();
        assert_eq!(scene["streetscape"], true);
        for key in ["seed", "bridges", "asphalt", "plazas"] {
            assert_eq!(scene[key], original[key]);
        }
        let mut occupied = vec![
            Lot {
                pose: Pose3::planar(0., 0., 0.),
                length: 19.,
                width: 220.,
            },
            Lot {
                pose: Pose3::planar(70., 0., 0.),
                length: 19.,
                width: 180.,
            },
            Lot {
                pose: Pose3::planar(0., 0., 0.),
                length: 360.,
                width: 19.,
            },
        ];
        for key in ["trees", "plazas", "buildings"] {
            assert_eq!(scene[key][0], original[key][0]);
            occupied.push(Lot::existing(&scene[key][0]));
        }
        for key in ["trees", "buildings"] {
            let items = scene[key].as_array().unwrap();
            assert!(items.len() > 1);
            for item in &items[1..] {
                let lot = Lot::existing(item);
                assert!(occupied.iter().all(|&other| !lot.overlaps(other)));
                // Road 2 is a 277.5 m radius arc centred at (182.5, 0).
                // Check both extremes of the distance across this axis-aligned lot.
                let dx = 182.5 - lot.pose.position.x;
                let dy = lot.pose.position.y.abs();
                let near = (dx - lot.length * 0.5).hypot((dy - lot.width * 0.5).max(0.));
                let far = (dx + lot.length * 0.5).hypot(dy + lot.width * 0.5);
                assert!(far < 277.5 - 9.5 || near > 277.5 + 9.5);
                occupied.push(lot);
            }
        }
        let mut again = scene.clone();
        fill(&project, &mut again, options).unwrap();
        assert_eq!(scene, again);
        let mut a = original.clone();
        fill(&project, &mut a, json!({})).unwrap();
        project["roads"].as_array_mut().unwrap().reverse();
        let mut b = original;
        fill(&project, &mut b, json!({})).unwrap();
        assert_eq!(a, b);
        for kind in ["trees", "buildings"] {
            assert!(
                a[kind]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|item| !item["id"].as_str().unwrap().starts_with("front-3-"))
            );
        }
    }
}
