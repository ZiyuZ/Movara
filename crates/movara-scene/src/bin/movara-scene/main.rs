//! Edit a road project and its companion scene without starting the client.
mod appearance;

use movara_scene::compile_road_project;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "Usage: movara-scene PROJECT.movara.json init | inspect | validate | apply (--dry-run | --output NEW.movara.json)
init creates a new grid. Both init and apply read a JSON array on stdin. Example for apply:
[{\"kind\":\"roads\",\"id\":1,\"set\":{\"forward\":2}}]
Kinds: roads, buildings, trees, plazas, models. Actions: set, add, move, delete.";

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

fn edit(project: &mut Value, scene: &mut Value, edit: Edit) -> Result<()> {
    let Edit { kind, id, action } = edit;
    let records = match kind.as_str() {
        "models" => project
            .get_mut("models")
            .ok_or("No imported model assets")?,
        "roads" => project.get_mut("roads").ok_or("Missing roads")?,
        "buildings" | "trees" | "plazas" => &mut scene[kind.as_str()],
        _ => return Err(format!("Unknown kind {kind}").into()),
    };
    let records = records
        .as_array_mut()
        .ok_or("Expected an array of records")?;
    if action.len() != 1 {
        return Err("Expected exactly one action".into());
    }
    let (op, value) = action.into_iter().next().unwrap();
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

fn companion(path: &Path) -> Result<PathBuf> {
    let stem = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_suffix(".movara.json"))
        .filter(|s| !s.is_empty())
        .ok_or("Expected NAME.movara.json")?;
    Ok(path.with_file_name(format!("{stem}.scene.json")))
}

fn save(path: &Path, project: &Value, scene: &Value) -> Result<()> {
    let sidecar = companion(path)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Publish the project last. Never truncate either destination.
    write_new(&sidecar, scene)?;
    if let Err(error) = write_new(path, project) {
        fs::remove_file(sidecar)?;
        return Err(error.into());
    }
    Ok(())
}

fn write_new(path: &Path, data: &Value) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    if let Err(error) = file.write_all(format!("{data:#}\n").as_bytes()) {
        drop(file);
        fs::remove_file(path)?;
        return Err(error);
    }
    Ok(())
}

fn project_dir(path: &Path) -> io::Result<PathBuf> {
    let path = env::current_dir()?.join(path);
    path.parent()
        .ok_or(io::ErrorKind::InvalidInput)?
        .canonicalize()
}

fn run(args: &[String]) -> Result<Value> {
    let [path, command, options @ ..] = args else {
        return Err(HELP.into());
    };
    let path = Path::new(path);
    let output = match (command.as_str(), options) {
        ("init", []) => Some(path),
        ("inspect" | "validate", []) => None,
        ("apply", [flag]) if flag == "--dry-run" => None,
        ("apply", [flag, dest]) if flag == "--output" => Some(Path::new(dest)),
        _ => return Err(HELP.into()),
    };
    let sidecar = companion(path)?;
    let (mut project, mut scene) = if command == "init" {
        (json!({"version":1, "grid":true, "roads":[]}), json!({}))
    } else {
        let project = serde_json::from_slice(&fs::read(path)?)?;
        let scene = match fs::read(&sidecar) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
            Err(e) => return Err(e.into()),
        };
        (project, scene)
    };
    if command == "inspect" {
        return Ok(json!({"project":project, "scene":scene}));
    }
    let scene_fields = scene.as_object_mut().ok_or("Expected a scene object")?;
    for kind in ["trees", "buildings", "plazas"] {
        scene_fields.entry(kind).or_insert(json!([]));
    }
    // Limit placement to immutable assets already imported by the client.
    let assets: std::collections::HashSet<String> = project["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["asset"].as_str().map(String::from))
        .collect();
    if command == "apply" || command == "init" {
        let edits: Vec<Edit> = serde_json::from_reader(io::stdin().lock())?;
        if edits.is_empty() {
            return Err("Expected at least one edit".into());
        }
        for (i, change) in edits.into_iter().enumerate() {
            edit(&mut project, &mut scene, change).map_err(|e| format!("Edit {}: {e}", i + 1))?;
        }
    }
    let network = compile_road_project(&project.to_string())?;
    appearance::validate(&scene)?;
    if let Some(models) = project["models"].as_array() {
        appearance::validate_models(models, &assets)?;
    }
    let mut report = json!({
        "roads":project["roads"].as_array().unwrap().len(),
        "driving_lanes":network.driving_lanes.len(),
        "trees":scene["trees"].as_array().unwrap().len(),
        "buildings":scene["buildings"].as_array().unwrap().len(),
        "plazas":scene["plazas"].as_array().unwrap().len(),
    });
    if let Some(dest) = output {
        // Model assets live under models/ beside the source project.
        if project["models"]
            .as_array()
            .is_some_and(|models| !models.is_empty())
            && project_dir(dest).ok() != Some(project_dir(path)?)
        {
            return Err("Projects with models must stay in their original directory".into());
        }
        save(dest, &project, &scene)?;
        report["output"] = json!(dest);
    } else if command == "apply" {
        report["project"] = project;
        report["scene"] = scene;
    }
    Ok(report)
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", json!({"error":error.to_string()}));
            ExitCode::from(2)
        }
    }
}
