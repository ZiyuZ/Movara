use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

const DISTRICT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/examples/district.movara.json"
);

fn invoke(path: &str, args: &[&str], input: Value, success: bool) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_movara-scene"))
        .arg(path)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !input.is_null() {
        write!(child.stdin.take().unwrap(), "{input}").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(if success { 0 } else { 2 }),
        "{out:?}"
    );
    let result: Value =
        serde_json::from_slice(if success { &out.stdout } else { &out.stderr }).unwrap();
    if !success {
        assert!(result["error"].is_string());
    }
    result
}

#[test]
fn preview_edits_by_id_without_changing_source() {
    let original = invoke(DISTRICT, &["inspect"], Value::Null, true);
    let preview = invoke(
        DISTRICT,
        &["apply", "--dry-run"],
        json!([
            {"kind":"roads","id":5,"set":{"ramp_length":110}},
            {"kind":"buildings","id":"r1-0-minus-b0","set":{"height":12}},
            {"kind":"trees","id":"r1-0-minus-t0","delete":true},
            {"kind":"trees","id":"linden","add":{"position":[0,0,2],"height":8,"crown_diameter":5}},
            {"kind":"trees","id":"linden","move":[2,3]}
        ]),
        true,
    );
    assert_eq!(preview["project"]["roads"][4]["ramp_length"], 110);
    assert_eq!(preview["scene"]["buildings"][0]["height"], 12);
    let trees = preview["scene"]["trees"].as_array().unwrap();
    assert!(!trees.iter().any(|t| t["id"] == "r1-0-minus-t0"));
    assert_eq!(trees.last().unwrap()["position"], json!([2.0, 3.0, 2]));
    assert_eq!(original, invoke(DISTRICT, &["inspect"], Value::Null, true));
}

#[test]
fn rejects_invalid_edits_and_geometry() {
    for edit in [
        json!({"kind":"roads","id":5,"set":{"ramp_length":50}}),
        json!({"kind":"roads","id":1,"move":[0,0],"delete":true}),
        json!({"kind":"trees","id":"missing","delete":true}),
        json!({"kind":"trees","id":"r1-0-minus-b0","add":{"position":[0,0,0],"height":2,"crown_diameter":1}}),
        json!({"kind":"buildings","id":"r1-0-minus-b0","set":{"footprint":[[0,0],[3,4],[3,0],[0,4]]}}),
    ] {
        invoke(DISTRICT, &["apply", "--dry-run"], json!([edit]), false);
    }
}

#[test]
fn saves_a_valid_pair_and_refuses_either_existing_name() {
    let dir = std::env::temp_dir().join(format!("movara-cli-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("demo.movara.json");
    let scene = dir.join("demo.scene.json");
    let dest = path.to_str().unwrap();
    let args = ["apply", "--output", dest];
    let edits = json!([{"kind":"roads","id":6,"move":[0,3]}]);
    invoke(
        DISTRICT,
        &args,
        json!([{"kind":"roads","id":1,"set":{"forward":0}}]),
        false,
    );
    assert!(!path.exists() && !scene.exists());
    let failure = invoke(
        DISTRICT,
        &args,
        json!([
            {"kind":"roads","id":6,"move":[0,3]},
            {"kind":"scene","id":0,"set":{"bridges":true}},
            {"kind":"trees","id":"missing","delete":true}
        ]),
        false,
    );
    assert!(failure["error"].as_str().unwrap().contains("Edit 3"));
    assert!(!path.exists() && !scene.exists());
    invoke(DISTRICT, &args, edits.clone(), true);
    assert!(scene.is_file());
    assert_eq!(invoke(dest, &["validate"], Value::Null, true)["roads"], 6);
    for (existing, absent) in [(&scene, &path), (&path, &scene)] {
        if absent.exists() {
            fs::remove_file(absent).unwrap();
        }
        fs::write(existing, "preserve").unwrap();
        invoke(DISTRICT, &args, edits.clone(), false);
        assert_eq!(fs::read_to_string(existing).unwrap(), "preserve");
        assert!(!absent.exists());
    }
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn init_builds_a_grid_and_model_references_stay_local() {
    let dir = std::env::temp_dir().join(format!("movara-init-{}", std::process::id()));
    let path = dir.join("demo.movara.json");
    let scene = dir.join("demo.scene.json");
    let dest = path.to_str().unwrap();
    let edits = json!([
        {"kind":"roads","id":1,"add":{"start":[-60,0],"end":[60,0],"forward":1,"reverse":1}},
        {"kind":"trees","id":"oak","add":{"position":[0,15,0],"height":8,"crown_diameter":5}}
    ]);
    invoke(dest, &["init"], json!([]), false);
    assert!(!dir.exists());
    invoke(dest, &["init"], edits.clone(), true);
    invoke(dest, &["init"], edits, false);
    let report = invoke(dest, &["inspect"], Value::Null, true);
    assert_eq!(report["project"]["grid"], true);
    assert_eq!(report["scene"]["trees"][0]["id"], "oak");
    invoke(
        dest,
        &["apply", "--dry-run"],
        json!([{
            "kind":"models","id":1,"add":{"asset":"0".repeat(64),"position":[0,0,0],"yaw":0,"scale":1,"tint":"ffffff"}
        }]),
        false,
    );
    let mut project = report["project"].clone();
    project["models"] = json!([{"id":1,"asset":"0".repeat(64),"position":[0,0,0],"yaw":0,"scale":1,"tint":"ffffff"}]);
    fs::write(&path, project.to_string()).unwrap();
    let edited = invoke(
        dest,
        &["apply", "--dry-run"],
        json!([
            {"kind":"models","id":1,"move":[2,3]},
            {"kind":"models","id":1,"set":{"yaw":90,"scale":2,"tint":"ffdead"}},
            {"kind":"models","id":2,"add":{"asset":"0".repeat(64),"position":[10,0,1],"yaw":0,"scale":1,"tint":"ffffff"}}
        ]),
        true,
    );
    let instances = edited["project"]["models"].as_array().unwrap();
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[0]["position"], json!([2.0, 3.0, 0]));
    assert_eq!(instances[0]["yaw"], 90);
    for patch in [
        json!({"scale":0}),
        json!({"asset":"a".repeat(64)}),
        json!({"tint":"blue"}),
    ] {
        invoke(
            dest,
            &["apply", "--dry-run"],
            json!([{"kind":"models","id":1,"set":patch}]),
            false,
        );
    }
    let change = json!([{"kind":"roads","id":1,"set":{"forward":2}}]);
    let subdir = dir.join("other");
    fs::create_dir(&subdir).unwrap();
    let relocated = subdir.join("copy.movara.json");
    let error = invoke(
        dest,
        &["apply", "--output", relocated.to_str().unwrap()],
        change.clone(),
        false,
    );
    assert!(error["error"].as_str().unwrap().contains("models"));
    fs::remove_dir(subdir).unwrap();
    let local = dir.join("copy.movara.json");
    invoke(
        dest,
        &["apply", "--output", local.to_str().unwrap()],
        change,
        true,
    );
    let copy = invoke(local.to_str().unwrap(), &["inspect"], Value::Null, true);
    assert_eq!(copy["project"]["models"], project["models"]);
    for file in [path, scene, local, dir.join("copy.scene.json")] {
        fs::remove_file(file).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn station_and_guarded_save_use_the_reviewed_input_pair() {
    let loc = invoke(DISTRICT, &["station", "5", "57.5"], Value::Null, true);
    assert!((loc["position"][2].as_f64().unwrap() - 3.5).abs() < 1e-9);
    assert!(loc["grade"].as_f64().unwrap() > 0.0);
    invoke(DISTRICT, &["station", "5", "381"], Value::Null, false);
    let dir = std::env::temp_dir().join(format!("movara-review-{}", std::process::id()));
    let input = dir.join("review.movara.json");
    let src = input.to_str().unwrap();
    let edits = json!([{"kind":"roads","id":5,"set":{"ramp_length":110}}]);
    invoke(DISTRICT, &["apply", "--output", src], edits.clone(), true);
    let preview = invoke(src, &["apply", "--dry-run"], edits.clone(), true);
    let path = dir.join("approved.movara.json");
    let args = [
        "apply",
        "--output",
        path.to_str().unwrap(),
        "--expect-preview",
        preview["preview"].as_str().unwrap(),
    ];
    invoke(
        src,
        &args,
        json!([{"kind":"roads","id":5,"set":{"ramp_length":115}}]),
        false,
    );
    let sidecar = dir.join("review.scene.json");
    let original = fs::read(&sidecar).unwrap();
    fs::write(&sidecar, "{}").unwrap();
    invoke(src, &args, edits.clone(), false);
    assert!(!path.exists() && !dir.join("approved.scene.json").exists());
    fs::write(&sidecar, original).unwrap();
    invoke(src, &args, edits, true);
    for file in [input, sidecar, path, dir.join("approved.scene.json")] {
        fs::remove_file(file).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn placement_uses_current_width_and_resolves_once() {
    let preview = invoke(
        DISTRICT,
        &["apply", "--dry-run"],
        json!([
            {"kind":"roads","id":1,"set":{"forward":2}},
            {"kind":"trees","id":"r1-0-minus-t0","place":{"road":1,"station":40,"side":"right","setback":5}},
            {"kind":"roads","id":1,"set":{"forward":1}}
        ]),
        true,
    );
    let tree = preview["scene"]["trees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "r1-0-minus-t0")
        .unwrap();
    assert_eq!(tree["position"], json!([-140.0, -68.0, 0.0]));
    for invalid in [
        json!({"road":1,"station":40,"side":"right","setback":-1}),
        json!({"road":1,"station":40,"side":"wrong","setback":1}),
        json!({"road":99,"station":40,"side":"right","setback":1}),
    ] {
        invoke(
            DISTRICT,
            &["apply", "--dry-run"],
            json!([
                {"kind":"trees","id":"r1-0-minus-t0","place":invalid}
            ]),
            false,
        );
    }
}

#[test]
fn review_crossroads_from_an_empty_project() {
    let dir = std::env::temp_dir().join(format!("movara-cross-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("market.movara.json");
    let path = file.to_str().unwrap();
    let recipe = include_str!("../../../assets/examples/crossroads.edits.json");
    let initial = invoke(path, &["init"], serde_json::from_str(recipe).unwrap(), true);
    assert!(initial["trees"].as_u64().unwrap() > 10);
    assert!(initial["buildings"].as_u64().unwrap() > 1);
    let options = invoke(path, &["junctions"], Value::Null, true);
    assert_eq!(options.as_array().unwrap().len(), 1);
    assert_eq!(options[0]["lanes"].as_array().unwrap().len(), 5);
    let probe = invoke(
        path,
        &["sight", "0", "25", "1.6", "0", "60", "1.6"],
        Value::Null,
        true,
    );
    assert_eq!(probe["occluder"]["id"], "hall");
    assert_eq!(probe["occluder"]["distance_m"], 23.0);
    let svg = dir.join("market.svg");
    let args = ["apply", "--dry-run", "--svg", svg.to_str().unwrap()];
    let edits = json!([{"kind":"scene","id":0,"fill":{}},{"kind":"roads","id":2,"delete":true}]);
    let report = invoke(path, &args, edits.clone(), true);
    let changes = report["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["id"], 1);
    assert_eq!(changes[0]["fields"], json!(["turns"]));
    let turns = &changes[0]["values"]["turns"];
    assert_eq!(turns["before"].as_array().unwrap().len(), 2);
    assert_eq!(turns["after"], json!([]));
    assert_eq!(changes[1], json!({"kind":"roads","id":2,"action":"delete"}));
    let drawing = fs::read_to_string(&svg).unwrap();
    assert!(drawing.contains("<svg") && drawing.contains("hall"));
    invoke(path, &args, edits.clone(), false);
    assert_eq!(fs::read_to_string(svg).unwrap(), drawing);
    let again = invoke(path, &["apply", "--dry-run"], edits, true);
    assert_eq!(again["preview"], report["preview"]);
    fs::remove_dir_all(dir).unwrap();
}
