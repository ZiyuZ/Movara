//! Atomic changes to editable source data, independent of network compilation.
mod appearance;
mod frontage;
pub(crate) use appearance::validate as validate_scene;

use super::Project;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Apply edits in order and validate the resulting draft. An empty batch validates only.
/// The caller checks model asset availability and compiles geometry before a trial.
pub fn edit_draft(
    mut project: Value,
    mut scene: Value,
    edits: Value,
) -> std::result::Result<Value, String> {
    let fields = scene.as_object_mut().ok_or("Expected a scene object")?;
    for kind in ["trees", "buildings", "plazas"] {
        fields.entry(kind).or_insert(json!([]));
    }
    let Value::Array(edits) = edits else {
        return Err("Expected an array of edits".into());
    };
    for (i, change) in edits.into_iter().enumerate() {
        let change: Edit =
            serde_json::from_value(change).map_err(|e| format!("Edit {}: {e}", i + 1))?;
        edit(&mut project, &mut scene, change).map_err(|e| format!("Edit {}: {e}", i + 1))?;
    }
    validate_project(&project).map_err(|e| e.to_string())?;
    appearance::validate(&scene).map_err(|e| e.to_string())?;
    Ok(Value::Object(Map::from_iter([
        ("project".into(), project),
        ("scene".into(), scene),
    ])))
}

fn validate_project(value: &Value) -> Result<()> {
    let project = Project::deserialize(value)?;
    if !value.is_object() || project.version != 1 {
        return Err("Expected a Movara road project (v1)".into());
    }
    let mut ids = HashSet::new();
    let mut branches = HashSet::new();
    let mut parents = HashSet::new();
    for (i, road) in project.roads.iter().enumerate() {
        let id = road.id;
        let record = &value["roads"][i];
        if !record.is_object() || !(1..=9_007_199_254_740_991).contains(&id) || !ids.insert(id) {
            return Err(format!("Invalid or duplicate road ID {id}").into());
        }
        super::alignment::chord_length(road)?;
        if road.start.iter().chain(&road.end).any(|v| v.abs() > 1e7) {
            return Err(format!("Invalid coordinate on road {id}").into());
        }
        if let Some(parent) = road.branch_of {
            if !parents.insert(parent) && !project.grid {
                return Err(format!("Road {parent} supports only one branch").into());
            }
            branches.insert(id);
        } else if record.get("branch_of").is_some() {
            return Err(format!("Invalid parent for road {id}").into());
        }
    }
    for parent in parents {
        if !ids.contains(&parent) || branches.contains(&parent) {
            return Err(format!("Invalid main road {parent}").into());
        }
    }
    super::validate_turns(&project)?;
    if let Some(models) = value["models"].as_array() {
        appearance::validate_models(models)?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct Edit {
    kind: String,
    id: Value,
    #[serde(flatten)]
    action: Map<String, Value>,
}

fn translate(point: &mut Value, delta: [f64; 2]) -> Result<()> {
    for (i, offset) in delta.into_iter().enumerate() {
        point[i] = json!(point[i].as_f64().ok_or("Expected XY coordinates")? + offset);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Left,
    Right,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    road: i64,
    station: f64,
    side: Side,
    setback: f64,
    elevation: Option<f64>,
}

// Resolve once against the draft as it exists at this point in the batch.
// A later road edit never silently moves a surveyed object.
fn place(project: &Value, spec: Value) -> Result<Value> {
    let placement: Placement = serde_json::from_value(spec)?;
    if placement.setback < 0. {
        return Err("Expected non-negative setback".into());
    }
    let draft = Project::deserialize(project)?;
    let sample = super::sample_station(&draft, placement.road, placement.station)?;
    let ([x, y, z], signed) = match placement.side {
        Side::Left => (sample.left_edge, placement.setback),
        Side::Right => (sample.right_edge, -placement.setback),
    };
    let [dx, dy] = sample.tangent;
    Ok(json!([
        x - dy * signed,
        y + dx * signed,
        placement.elevation.unwrap_or(z)
    ]))
}

fn edit(project: &mut Value, scene: &mut Value, edit: Edit) -> Result<()> {
    let Edit { kind, id, action } = edit;
    if action.len() != 1 {
        return Err("Expected exactly one action".into());
    }
    let (op, value) = action.into_iter().next().unwrap();
    if kind == "scene" && id == 0 && op == "fill" {
        validate_project(project)?;
        appearance::validate(scene)?;
        return frontage::fill(project, scene, value);
    }
    if kind == "project" || kind == "scene" {
        let Value::Object(fields) = value else {
            return Err("Expected settings".into());
        };
        if op != "set" || id != 0 || fields.is_empty() {
            return Err("Settings require id 0 and a non-empty set".into());
        }
        let (target, allowed): (_, &[&str]) = if kind == "project" {
            (project, &["grid"])
        } else {
            (scene, &["seed", "asphalt", "streetscape", "bridges"])
        };
        if let Some(key) = fields.keys().find(|key| !allowed.contains(&key.as_str())) {
            return Err(format!("Unknown {kind} setting {key}").into());
        }
        target
            .as_object_mut()
            .ok_or("Expected an object")?
            .extend(fields);
        return Ok(());
    }
    let (op, value) = if op == "place" {
        if !matches!(kind.as_str(), "trees" | "models") {
            return Err("Roadside placement requires a tree or model".into());
        }
        ("set".to_owned(), json!({"position":place(project,value)?}))
    } else {
        (op, value)
    };
    let records = match kind.as_str() {
        "models" => project
            .as_object_mut()
            .ok_or("Expected a project object")?
            .entry("models")
            .or_insert(json!([])),
        "roads" => project.get_mut("roads").ok_or("Missing roads")?,
        "buildings" | "trees" | "plazas" => &mut scene[kind.as_str()],
        _ => return Err(format!("Unknown kind {kind}").into()),
    };
    let records = records
        .as_array_mut()
        .ok_or("Expected an array of records")?;
    let index = records.iter().position(|r| r["id"] == id);
    if op == "add" || op == "set" {
        let Value::Object(mut fields) = value else {
            return Err("Expected an object".into());
        };
        if fields.contains_key("id") || fields.is_empty() {
            return Err("Supply non-empty fields without id".into());
        }
        if op == "add" {
            if index.is_some() {
                return Err(format!("Duplicate {kind} ID {id}").into());
            }
            fields.insert("id".into(), id);
            records.push(Value::Object(fields));
        } else {
            let i = index.ok_or_else(|| format!("Unknown {kind} ID {id}"))?;
            records[i]
                .as_object_mut()
                .ok_or("Expected a record")?
                .extend(fields);
        }
        return Ok(());
    }
    let i = index.ok_or_else(|| format!("Unknown {kind} ID {id}"))?;
    match op.as_str() {
        "delete" if value == true => {
            records.remove(i);
            if kind == "roads" {
                records.retain(|road| road["branch_of"] != id);
                for road in records {
                    if let Some(turns) = road.get_mut("turns").and_then(Value::as_array_mut) {
                        turns.retain(|rule| rule["cross"] != id);
                    }
                }
            }
        }
        "move" => {
            let delta = serde_json::from_value(value)?;
            let item = records[i].as_object_mut().ok_or("Expected a record")?;
            match kind.as_str() {
                "roads" => {
                    translate(item.get_mut("start").ok_or("Missing start")?, delta)?;
                    translate(item.get_mut("end").ok_or("Missing end")?, delta)?;
                }
                "trees" | "models" => {
                    translate(item.get_mut("position").ok_or("Missing position")?, delta)?
                }
                _ => {
                    for point in item
                        .get_mut("footprint")
                        .and_then(Value::as_array_mut)
                        .ok_or("Expected a footprint")?
                    {
                        translate(point, delta)?;
                    }
                }
            }
        }
        _ => return Err(format!("Invalid action {op}").into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Value {
        json!({"version":1,"roads":[
            {"id":1,"start":[0,0],"end":[100,0],"forward":1,"reverse":1},
            {"id":2,"start":[50,0],"end":[50,100],"forward":1,"reverse":1,"branch_of":1}
        ]})
    }

    #[test]
    fn deleting_main_road_allows_grid_and_first_model_in_one_batch() {
        let draft = edit_draft(project(),json!({"seed":3,"asphalt":true}),json!([
            {"kind":"project","id":0,"set":{"grid":true}},
            {"kind":"roads","id":1,"delete":true},
            {"kind":"scene","id":0,"set":{"streetscape":true}},
            {"kind":"models","id":1,"add":{"asset":"a".repeat(64),"position":[0,0,0],"yaw":0,"scale":1,"tint":"ffffff"}}
        ])).unwrap();
        assert_eq!(draft["project"]["grid"], true);
        assert_eq!(draft["project"]["roads"], json!([]));
        assert_eq!(draft["scene"]["seed"], 3);
        assert_eq!(draft["scene"]["streetscape"], true);
        assert_eq!(draft["project"]["models"][0]["id"], 1);
    }

    #[test]
    fn validation_preserves_order_and_allows_overlapping_roads() {
        let mut source = project();
        source["roads"][1] = source["roads"][0].clone();
        source["roads"][0]["id"] = json!(9);
        let draft = edit_draft(source.clone(), json!({}), json!([])).unwrap();
        assert_eq!(draft["project"], source);
        assert!(crate::compile_road_project(&source.to_string()).is_err());
    }

    #[test]
    fn enabling_grid_preserves_existing_branches() {
        let draft = edit_draft(
            project(),
            json!({}),
            json!([
                {"kind":"project","id":0,"set":{"grid":true}}
            ]),
        )
        .unwrap();
        assert_eq!(draft["project"]["roads"], project()["roads"]);
        crate::compile_road_project(&draft["project"].to_string()).unwrap();
    }

    #[test]
    fn reject_invalid_fields_and_relationships() {
        for patch in [
            json!({"branch_of":99}),
            json!({"branch_of":2}),
            json!({"branch_of":null}),
            json!({"forward":5}),
            json!({"reverse":1.5}),
            json!({"bend":"left"}),
            json!({"end":[50,1]}),
            json!({"end":[50,5001]}),
            json!({"unknown":0}),
        ] {
            let edits = json!([{"kind":"roads","id":2,"set":patch}]);
            assert!(edit_draft(project(), json!({}), edits).is_err(), "{patch}");
        }
        for change in [
            json!({"kind":"project","id":0,"set":{"grid":1}}),
            json!({"kind":"scene","id":0,"set":{"trees":[]}}),
            json!({"kind":"scene","id":0,"set":{"bridges":1}}),
            json!({"kind":"roads","id":1,"move":[10000000,1]}),
            json!({"kind":"roads","id":1,"set":{"branch_of":2}}),
        ] {
            assert!(
                edit_draft(project(), json!({}), json!([change])).is_err(),
                "{change}"
            );
        }
        for id in [1, 9007199254740992_i64] {
            let mut source = project();
            source["roads"][1]["id"] = json!(id);
            assert!(edit_draft(source, json!({}), json!([])).is_err());
        }
    }
}
