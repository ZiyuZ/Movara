//! Edit a parametric road project without starting the client.
mod layout;

use serde_json::{Value, json};

use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "Usage: movara-scene PROJECT.movara.json blank | evaluate-signs | validate-roadworks | review-tapers ROAD --profile wuhan-2024 --design-kmh KMH | export-xodr --output NEW.xodr | import SOURCE.xodr | import-polyline POINTS.json TOLERANCE_M | lane-station ROAD SECTION LANE METRES | lane-at-road ROAD SECTION LANE ROAD_S | inspect | validate | topology | motor-path | review-lanes | clone --output NEW.movara.json | apply | undo | redo (--dry-run | --output NEW.movara.json [--expect-preview TOKEN])
Append --expect-base TOKEN to check the input. Commands with JSON input read from stdin.";

fn check_path(path: &Path) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".movara.json"))
        .ok_or("Expected NAME.movara.json")?;
    if name.is_empty() {
        return Err("Expected NAME.movara.json".into());
    }
    Ok(())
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

fn run(args: &[String]) -> Result<Value> {
    let [path, command, options @ ..] = args else {
        return Err(HELP.into());
    };
    let path = Path::new(path);
    let (options, base) = match (command.as_str(), options) {
        ("apply" | "undo" | "redo" | "clone" | "export-xodr", [other @ .., flag, token])
            if flag == "--expect-base" =>
        {
            (other, Some(token.as_str()))
        }
        _ => (options, None),
    };
    let (options, expected) = match (command.as_str(), options) {
        ("apply" | "undo" | "redo", [output, _, flag, token])
            if output == "--output" && flag == "--expect-preview" =>
        {
            (&options[..2], Some(token.as_str()))
        }
        _ => (options, None),
    };
    let output = match (command.as_str(), options) {
        ("review-tapers", [road, option, name, speed_flag, kmh])
            if option == "--profile" && speed_flag == "--design-kmh" =>
        {
            let profile = match name.as_str() {
                "wuhan-2024" => movara_scene::TaperProfile::Wuhan2024,
                _ => return Err(format!("Unknown taper profile: {name}").into()),
            };
            check_path(path)?;
            let p: movara_scene::RoadProject = serde_json::from_slice(&fs::read(path)?)?;
            let speed = kmh.parse()?;
            let checks = p.review_tapers(road, profile, speed)?;
            return Ok(
                json!({"profile":profile, "reference":profile.reference(),"design_kmh":speed,"road":road,"tapers":checks}),
            );
        }
        ("blank", []) => {
            check_path(path)?;
            return layout::create(path, movara_scene::RoadProject::blank(String::new()));
        }
        ("import-polyline", [source, tolerance]) => {
            check_path(path)?;
            let source = Path::new(source);
            let points = serde_json::from_slice(&fs::read(source)?)?;
            let name = source.file_stem().unwrap_or_default().to_string_lossy();
            return layout::create(
                path,
                movara_scene::RoadProject::from_polyline(&name, points, tolerance.parse()?)?,
            );
        }
        ("lane-station" | "lane-at-road", [road, section, lane, station]) => {
            let network = movara_scene::load_network(path)?;
            let key = movara_core::LaneKey {
                opposite: false,
                road_id: road.clone(),
                section_index: section.parse()?,
                lane_id: lane.parse()?,
            };
            let target = network
                .driving_lanes
                .iter()
                .find(|l| l.key == key)
                .ok_or("Unknown driving lane")?;
            let input = station.parse()?;
            let lane_s = if command == "lane-at-road" {
                target.lane_station(input)?
            } else {
                input
            };
            let mut sample =
                serde_json::to_value(network.sample_lane_geometry(target.index, lane_s)?)?;
            sample["lane_s"] = lane_s.into();
            sample["road_s"] = target.road_station(lane_s)?.into();
            sample["lane_length"] = target.length.into();
            return Ok(sample);
        }
        ("import", [source]) => {
            check_path(path)?;
            return layout::create(
                path,
                movara_scene::RoadProject::import_xodr(Path::new(source))?,
            );
        }
        (
            "inspect" | "validate" | "validate-roadworks" | "evaluate-signs" | "topology"
            | "motor-path" | "review-lanes",
            [],
        ) => None,
        ("apply" | "undo" | "redo", [flag]) if flag == "--dry-run" => None,
        ("apply" | "undo" | "redo" | "clone" | "export-xodr", [flag, dest])
            if flag == "--output" =>
        {
            Some(Path::new(dest))
        }
        _ => return Err(HELP.into()),
    };
    check_path(path)?;
    layout::run(
        serde_json::from_slice(&fs::read(path)?)?,
        command,
        output,
        expected,
        base,
    )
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
