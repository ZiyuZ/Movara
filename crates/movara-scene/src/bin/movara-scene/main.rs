//! Edit a road project and its companion scene without starting the client.
mod preview;
use movara_scene::{compile_road_project, edit_draft, road_station};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "Usage: movara-scene PROJECT.movara.json init | inspect | validate [--svg NEW.svg] | junctions | sight X Y Z X Y Z | station ROAD_ID METRES | apply (--dry-run [--svg NEW.svg] | --output NEW.movara.json [--expect-preview TOKEN])
init creates a new grid. Both init and apply read a JSON array on stdin. Example for apply:
[{\"kind\":\"roads\",\"id\":1,\"set\":{\"forward\":2}}]
Kinds: roads, buildings, trees, plazas, models. Settings: project, scene (id 0, scene also supports fill). Actions: set, add, move, place (trees/models), delete.";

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
    write_bytes(path, format!("{data:#}\n").as_bytes())
}

fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    if let Err(error) = file.write_all(bytes) {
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
    let (options, svg) = match (command.as_str(), options) {
        ("validate", [flag, path]) if flag == "--svg" => (&options[..0], Some(Path::new(path))),
        ("apply", [dry, flag, path]) if dry == "--dry-run" && flag == "--svg" => {
            (&options[..1], Some(Path::new(path)))
        }
        _ => (options, None),
    };
    let (options, expected) = match (command.as_str(), options) {
        ("apply", [output, _, flag, token])
            if output == "--output" && flag == "--expect-preview" =>
        {
            (&options[..2], Some(token.as_str()))
        }
        _ => (options, None),
    };
    let output = match (command.as_str(), options) {
        ("junctions", []) => {
            companion(path)?;
            return Ok(movara_scene::junction_options(&fs::read_to_string(path)?)?);
        }
        ("sight", [_, _, _, _, _, _]) => None,
        ("station", [id, metres]) => {
            companion(path)?;
            return Ok(road_station(
                &fs::read_to_string(path)?,
                id.parse()?,
                metres.parse()?,
            )?);
        }
        ("init", []) => Some(path),
        ("inspect" | "validate", []) => None,
        ("apply", [flag]) if flag == "--dry-run" => None,
        ("apply", [flag, dest]) if flag == "--output" => Some(Path::new(dest)),
        _ => return Err(HELP.into()),
    };
    let sidecar = companion(path)?;
    let (project, scene): (Value, Value) = if command == "init" {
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
    if command == "sight" {
        let point = |a: &[String]| -> Result<[f64; 3]> {
            Ok([a[0].parse()?, a[1].parse()?, a[2].parse()?])
        };
        let data = edit_draft(project, scene, json!([]))?;
        return Ok(movara_scene::sight_line(
            &data["scene"],
            point(options)?,
            point(&options[3..])?,
        )?);
    }
    if command == "inspect" {
        return Ok(json!({"project":project, "scene":scene}));
    }
    // Limit placement to immutable assets already imported by the client.
    let assets: std::collections::HashSet<String> = project["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["asset"].as_str().map(String::from))
        .collect();
    let edits = if command == "apply" || command == "init" {
        let edits: Value = serde_json::from_reader(io::stdin().lock())?;
        if edits.as_array().is_some_and(Vec::is_empty) {
            return Err("Expected at least one edit".into());
        }
        edits
    } else {
        json!([])
    };
    // Bind a preview to both inputs and the ordered commands, including edits that
    // overwrite a changed field. Compare the actual result too across tool versions.
    let mut preview = Sha256::new();
    if command == "apply" {
        serde_json::to_writer(&mut preview, &(&project, &scene, &edits))?;
    }
    let original = (command == "apply").then(|| (project.clone(), scene.clone()));
    let mut draft = edit_draft(project, scene, edits)?;
    let project = draft["project"].take();
    let scene = draft["scene"].take();
    if let Some(models) = project["models"].as_array() {
        for model in models {
            if !model["asset"]
                .as_str()
                .is_some_and(|asset| assets.contains(asset))
            {
                return Err(format!("Unknown asset for model ID {}", model["id"]).into());
            }
        }
    }
    let network = compile_road_project(&project.to_string())?;
    let mut report = json!({
        "roads":project["roads"].as_array().unwrap().len(),
        "driving_lanes":network.driving_lanes.len(),
        "trees":scene["trees"].as_array().unwrap().len(),
        "buildings":scene["buildings"].as_array().unwrap().len(),
        "plazas":scene["plazas"].as_array().unwrap().len(),
    });
    if let Some((old_project, old_scene)) = original {
        report["changes"] =
            movara_scene::draft_changes((&old_project, &old_scene), (&project, &scene));
        serde_json::to_writer(&mut preview, &(&project, &scene))?;
        let token = format!("{:x}", preview.finalize());
        if expected.is_some_and(|value| value != token) {
            return Err("Preview mismatch. Check the source and edits, then preview again.".into());
        }
        report["preview"] = json!(token);
    }
    if let Some(dest) = svg {
        if dest.extension().and_then(|s| s.to_str()) != Some("svg") {
            return Err("Expected a new .svg file".into());
        }
        let drawing = preview::render(&project, &scene, &network)?;
        write_bytes(dest, drawing.as_bytes())?;
        report["svg"] = json!(dest);
    }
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
