use super::{Result, Value};
use std::collections::HashSet;

fn number(value: &Value) -> bool {
    value.as_f64().is_some_and(|n| n.abs() <= 1e8)
}

fn positive(value: &Value) -> bool {
    number(value) && value.as_f64().unwrap() > 0.0
}

type Point = [f64; 2];

fn turn(a: Point, b: Point, c: Point) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn polygon(value: &Value) -> bool {
    let Ok(mut points) = serde_json::from_value::<Vec<Point>>(value.clone()) else {
        return false;
    };
    if points.first() == points.last() {
        points.pop();
    }
    let n = points.len();
    if n < 3 || points.iter().flatten().any(|x| x.abs() > 1e8) {
        return false;
    }
    for i in 0..n {
        let [a, b, c] = [points[i], points[(i + 1) % n], points[(i + 2) % n]];
        // Reject zero-length edges and adjacent edges that double back.
        if a == b || (turn(a, b, c) == 0.0 && (0..2).any(|k| (a[k] - b[k]) * (c[k] - b[k]) > 0.0)) {
            return false;
        }
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (c, d) = (points[j], points[(j + 1) % n]);
            if (0..2).all(|k| a[k].min(b[k]) <= c[k].max(d[k]) && c[k].min(d[k]) <= a[k].max(b[k]))
                && turn(a, b, c) * turn(a, b, d) <= 0.0
                && turn(c, d, a) * turn(c, d, b) <= 0.0
            {
                return false;
            }
        }
    }
    true
}

pub fn validate(scene: &Value) -> Result<()> {
    let mut ids = HashSet::new();
    for (key, value) in scene.as_object().ok_or("Expected a scene object")? {
        match key.as_str() {
            "seed" if number(value) && value.as_f64().unwrap().fract() == 0.0 => continue,
            "asphalt" | "streetscape" | "bridges" if value.is_boolean() => continue,
            "trees" | "plazas" | "buildings" => (),
            _ => return Err(format!("Invalid scene option {key}").into()),
        }
        for item in value
            .as_array()
            .ok_or_else(|| format!("Expected an array of {key}"))?
        {
            let id = item["id"]
                .as_str()
                .ok_or_else(|| format!("Missing ID in {key}"))?;
            if id.trim().is_empty() || !ids.insert(id) {
                return Err(format!("Empty or duplicate object ID: {id}").into());
            }
            let valid = match key.as_str() {
                "trees" => {
                    item["position"]
                        .as_array()
                        .is_some_and(|p| p.len() == 3 && p.iter().all(number))
                        && positive(&item["crown_diameter"])
                }
                _ => number(&item["elevation"]) && polygon(&item["footprint"]),
            };
            let plaza = key == "plazas";
            if !valid
                || (!plaza && !positive(&item["height"]))
                || item.as_object().unwrap().len() != if plaza { 3 } else { 4 }
            {
                return Err(format!("Invalid fields or geometry for {key} ID {id}").into());
            }
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    id: i32,
    asset: String,
    position: [f64; 3],
    yaw: f64,
    scale: f64,
    tint: String,
}

pub fn validate_models(models: &[Value], assets: &HashSet<String>) -> Result<()> {
    let mut ids = HashSet::new();
    for record in models {
        let model: Model = serde_json::from_value(record.clone())?;
        if model.id <= 0
            || !ids.insert(model.id)
            || !assets.contains(&model.asset)
            || model.asset.len() != 64
            || !model.asset.bytes().all(|c| c.is_ascii_hexdigit())
            || model.position.iter().any(|v| v.abs() > 1e7)
            || model.yaw.abs() > 1e7
            || !(0.001..=1000.).contains(&model.scale)
            || model.tint.len() != 6
            || !model.tint.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(format!(
                "Invalid model instance or unknown asset for ID {}",
                model.id
            )
            .into());
        }
    }
    Ok(())
}
