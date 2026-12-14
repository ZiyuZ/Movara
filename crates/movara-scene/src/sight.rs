//! Standalone scenery probes. Nothing here registers objects in traffic worlds.
use movara_core::{Vec2, Vec3, sight::SightLine};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Scenery<'a> {
    #[serde(default, borrow)]
    buildings: Vec<Building<'a>>,
    #[serde(default, borrow)]
    trees: Vec<Tree<'a>>,
}

#[derive(Deserialize)]
struct Building<'a> {
    id: &'a str,
    footprint: Vec<Vec2>,
    elevation: f64,
    height: f64,
}

#[derive(Deserialize)]
struct Tree<'a> {
    id: &'a str,
    position: Vec3,
    height: f64,
    crown_diameter: f64,
}

/// Trace a closed segment in map metres against buildings and tree trunks.
/// The closest hit wins, with equal depth resolved by the scene object's ID.
/// Foliage, plaza surfaces, imported models and moving actors are excluded.
pub fn sight_line(scene: &Value, from: [f64; 3], to: [f64; 3]) -> Result<Value, String> {
    if from
        .iter()
        .chain(&to)
        .any(|v| !v.is_finite() || v.abs() > 1e8)
    {
        return Err("Expected finite sight coordinates within ±1e8 m".into());
    }
    crate::road_project::validate_scene(scene).map_err(|e| e.to_string())?;
    let scenery = Scenery::deserialize(scene).map_err(|e| e.to_string())?;
    let line = SightLine {
        from: Vec3::new(from[0], from[1], from[2]),
        to: Vec3::new(to[0], to[1], to[2]),
    };
    let distance = (to[0] - from[0])
        .hypot(to[1] - from[1])
        .hypot(to[2] - from[2]);
    let buildings = scenery.buildings.iter().filter_map(|b| {
        let t = line.prism_entry(&b.footprint, b.elevation, b.height)?;
        Some((t, b.id, "building"))
    });
    let trunks = scenery.trees.iter().filter_map(|tree| {
        // Model the trunk as a tapered circular section, excluding the canopy.
        let t = line.frustum_entry(
            tree.position,
            tree.height * 0.79,
            tree.crown_diameter * 0.033,
            tree.crown_diameter * 0.008,
        )?;
        Some((t, tree.id, "trunk"))
    });
    let hit = buildings
        .chain(trunks)
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(b.1)));
    let occluder = hit.map(|(t, id, kind)| {
        let p = line.point(t);
        json!({"id":id,"kind":kind,"distance_m":distance*t,"point":[p.x,p.y,p.z]})
    });
    Ok(
        json!({"from":from,"to":to,"distance_m":distance,"visible":hit.is_none(),"occluder":occluder}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_blocker_changes_with_direction_and_height() {
        let scene = json!({
            "buildings":[{"id":"hall","elevation":1,"height":12,"footprint":[[7,-1],[7,1],[9,1],[9,-1],[7,-1]]}],
            "trees":[{"id":"oak","position":[3,0,1],"height":10,"crown_diameter":5}],
            "plazas":[{"id":"park","elevation":1,"footprint":[[0,0],[0,2],[1,0]]}]
        });
        let trace = |a, b, z| sight_line(&scene, [a, 0., z], [b, 0., z]).unwrap();
        let tree = &trace(0., 10., 1.)["occluder"];
        assert_eq!(tree["id"], "oak");
        assert_eq!(tree["kind"], "trunk");
        assert!((tree["distance_m"].as_f64().unwrap() - 2.835).abs() < 1e-10);
        assert_eq!(
            trace(10., 0., 1.)["occluder"],
            json!({"id":"hall","kind":"building","point":[9.,0.,1.],"distance_m":1.})
        );
        assert_eq!(trace(0., 10., 9.)["occluder"]["id"], "hall");
        let clear = trace(0., 6., 9.);
        assert_eq!(clear["visible"], true);
        assert_eq!(clear["occluder"], Value::Null);
        assert_eq!(trace(0., 10., 0.)["visible"], true);
    }

    #[test]
    fn tie_break_and_scene_validation() {
        let tree = |id: &str| json!({"id":id,"position":[2,0,0],"height":10,"crown_diameter":4});
        let trace = |scene: Value| sight_line(&scene, [0., 0., 1.], [4., 0., 1.]);
        let a = trace(json!({"trees":[tree("z"),tree("a")]})).unwrap();
        assert_eq!(a["occluder"]["id"], "a");
        assert_eq!(a, trace(json!({"trees":[tree("a"),tree("z")]})).unwrap());
        assert!(trace(json!({"trees":[tree("a"),tree("a")]})).is_err());
        assert!(
            trace(json!({"buildings":[{"id":"bad","height":1,"elevation":0,"footprint":[]}]}))
                .is_err()
        );
        assert!(sight_line(&json!({}), [f64::NAN; 3], [0.; 3]).is_err());
        assert_eq!(trace(json!({})).unwrap()["visible"], true);
    }
}
