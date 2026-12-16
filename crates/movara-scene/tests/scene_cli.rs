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

#[test]
fn full_town_import_reopens_without_source_and_matches_the_original_network() {
    let dir = std::env::temp_dir().join(format!("movara-full-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let input = dir.join("town.xodr");
    let file = dir.join("town.movara.json");
    let dest = file.to_str().unwrap();
    let xml = include_str!("../../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    fs::write(&input, xml).unwrap();
    let original = movara_scene::load_network(&input).unwrap();
    let report = invoke(
        dest,
        &["import", input.to_str().unwrap()],
        Value::Null,
        true,
    );
    fs::remove_file(input).unwrap();
    for (key, count) in [
        ("roads", 108),
        ("connectors", 85),
        ("junctions", 9),
        ("lane_links", 163),
        ("sidewalks", 74),
        ("sidewalk_links", 74),
        ("bank_profiles", 772),
        ("object_outlines", 41),
    ] {
        assert_eq!(report[key], count, "{key}");
    }
    assert_eq!(report["signal_controllers"], 16);
    assert!(report["source_only"].get("controller").is_none());
    let exported = dir.join("exchange.xodr");
    let export = ["export-xodr", "--output", exported.to_str().unwrap()];
    let receipt = invoke(dest, &export, Value::Null, true);
    assert!(
        receipt["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| !m.as_str().unwrap().contains("<controller>"))
    );
    let reread = movara_core::parse_xodr_file(&exported).unwrap();
    assert_eq!(reread.layout.roads.len(), 108);
    assert_eq!(reread.layout.junctions.len(), 9);
    assert!(reread.layout.context.geo_reference.is_some());
    assert_eq!(reread.layout.context.controllers.len(), 16);
    assert!(reread.source_only.is_empty());
    let count = |tag: &str| {
        reread
            .layout
            .roads
            .iter()
            .flat_map(|r| &r.lane_sections)
            .flat_map(|s| s.left.iter().chain(&s.right))
            .flat_map(|l| &l.user_data)
            .flat_map(|u| &u.records)
            .filter(|v| v.tag() == tag)
            .count()
    };
    assert_eq!(count("vectorLane"), 1880);
    assert_eq!(
        reread
            .layout
            .context
            .controllers
            .iter()
            .map(|c| c.controls.len())
            .sum::<usize>(),
        58
    );
    assert_eq!(
        reread
            .layout
            .junctions
            .iter()
            .map(|j| j.context.controllers.len())
            .sum::<usize>(),
        16
    );
    // Outgoing sidewalk/shoulder links are already encoded by the road lane links.
    assert_eq!(
        reread
            .layout
            .junctions
            .iter()
            .flat_map(|j| &j.connections)
            .map(|c| c.lane_links.len())
            .sum::<usize>(),
        123
    );
    assert_eq!(
        movara_scene::load_network(&exported)
            .unwrap()
            .sidewalk_links,
        original.sidewalk_links
    );
    invoke(dest, &export, Value::Null, false);
    fs::remove_file(exported).unwrap();
    let restored = movara_scene::load_network(&file).unwrap();
    assert_eq!(original, restored);
    let project: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(project["source"]["xml"], xml);
    let corners: usize = project["layout"]["roads"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["objects"].as_array().unwrap())
        .flat_map(|o| o["outlines"].as_array().unwrap())
        .map(|outline| outline["points"].as_array().unwrap().len())
        .sum();
    assert_eq!(corners, 219);
    assert_eq!(
        movara_scene::compile_network(&file, &dir).unwrap().len(),
        64
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn blank_project_and_transactional_speed_edit_use_only_internal_data() {
    let dir = std::env::temp_dir().join(format!("movara-layout-{}", std::process::id()));
    let blank = dir.join("empty.movara.json");
    let report = invoke(blank.to_str().unwrap(), &["blank"], Value::Null, true);
    assert_eq!(report["network_compiled"], false);
    assert_eq!(
        invoke(blank.to_str().unwrap(), &["validate"], Value::Null, true)["roads"],
        0
    );
    assert!(movara_scene::load_network(&blank).is_err());

    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="west" length="40" junction="-1">
    <type s="0" type="town"><speed max="36" unit="km/h"/></type>
    <planView><geometry s="0" x="0" y="0" hdg="0" length="40"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
    <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes>
    <userData><example attribute="retain"/></userData>
    </road></OpenDRIVE>"#;
    let source = dir.join("west.xodr");
    fs::write(&source, xml).unwrap();
    let project = dir.join("west.movara.json");
    let path = project.to_str().unwrap();
    let imported = invoke(
        path,
        &["import", source.to_str().unwrap()],
        Value::Null,
        true,
    );
    assert_eq!(imported["source_only"]["userData"], 1);
    fs::remove_file(&source).unwrap();
    let before = fs::read(&project).unwrap();
    let edited = dir.join("edited.movara.json");
    let output = edited.to_str().unwrap();
    let edits = json!([
        {"kind":"roads","id":"west","set":{"name":"West approach"}},
        {"kind":"lane_speeds","road":"west","section":0,"lane":-1,"speeds":[{"s_offset":12.0,"mps":6.0}]}
    ]);
    let preview = invoke(path, &["apply", "--dry-run"], edits.clone(), true);
    let args = [
        "apply",
        "--output",
        output,
        "--expect-preview",
        preview["preview"].as_str().unwrap(),
    ];
    let mut changed = edits.clone();
    changed[1]["speeds"][0]["mps"] = json!(7.);
    invoke(path, &args, changed.clone(), false);
    changed[1]["speeds"][0]["mps"] = json!(-1.);
    invoke(path, &["apply", "--output", output], changed, false);
    assert!(!edited.exists());
    invoke(path, &args, edits.clone(), true);
    invoke(path, &args, edits, false);
    assert_eq!(fs::read(&project).unwrap(), before);
    let network = movara_scene::load_network(&edited).unwrap();
    let lane = &network.driving_lanes[0];
    assert_eq!(lane.speed_limit_at(11.), 10.);
    assert_eq!(lane.speed_limit_at(12.), 6.);
    let mut saved = invoke(output, &["inspect"], Value::Null, true)["project"].take();
    assert_eq!(saved["source"]["xml"], xml);
    assert_eq!(saved["layout"]["roads"][0]["name"], "West approach");
    let road = saved["layout"]["roads"][0].clone();
    let addition = invoke(
        blank.to_str().unwrap(),
        &["apply", "--dry-run"],
        json!([{"kind":"add_road","road":road}]),
        true,
    );
    assert_eq!(addition["driving_lanes"], 1);
    saved["source"]["xml"] = json!("modified");
    assert!(movara_scene::compile_road_project(&saved.to_string()).is_err());
    saved["source"] = Value::Null;
    assert_eq!(
        movara_scene::compile_road_project(&saved.to_string()).unwrap(),
        network
    );
    saved["layout"]["roads"][0]["lane_sections"][0]["s"] = json!(1.);
    assert!(movara_scene::compile_road_project(&saved.to_string()).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn persisted_history_and_clones_keep_separate_road_revisions() {
    let dir = std::env::temp_dir().join(format!("movara-history-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = |name: &str| {
        dir.join(format!("{name}.movara.json"))
            .to_string_lossy()
            .into_owned()
    };
    let input = dir.join("street.xodr");
    let (original, edited, undone, redone, copy, branch) = (
        file("original"),
        file("edited"),
        file("undone"),
        file("redone"),
        file("copy"),
        file("branch"),
    );
    fs::write(
        &input,
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="north" length="80" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
    <lanes><laneSection s="0"><right><lane id="-1" type="driving">
    <width sOffset="0" a="3" b="0" c="0" d="0"/></lane></right></laneSection></lanes>
    </road></OpenDRIVE>"#,
    )
    .unwrap();
    let first = invoke(
        &original,
        &["import", input.to_str().unwrap()],
        Value::Null,
        true,
    );
    let batch = json!([
        {"kind":"roads","id":"north","set":{"name":"temporary"}},
        {"kind":"lane_speeds","road":"north","section":0,"lane":-1,"speeds":[{"s_offset":10.,"mps":8.}]},
        {"kind":"roads","id":"north","set":{"name":"updated"}}
    ]);
    let second = invoke(
        &original,
        &[
            "apply",
            "--output",
            &edited,
            "--expect-base",
            first["base"].as_str().unwrap(),
        ],
        batch,
        true,
    );
    assert_eq!(first["project_id"], second["project_id"]);
    assert_eq!(second["revision"], 1);
    assert_eq!(second["can_undo"], true);
    invoke(
        &edited,
        &[
            "undo",
            "--output",
            &undone,
            "--expect-base",
            first["base"].as_str().unwrap(),
        ],
        Value::Null,
        false,
    );
    assert!(!std::path::Path::new(&undone).exists());
    let preview = invoke(&edited, &["undo", "--dry-run"], Value::Null, true);
    let third = invoke(
        &edited,
        &[
            "undo",
            "--output",
            &undone,
            "--expect-preview",
            preview["preview"].as_str().unwrap(),
        ],
        Value::Null,
        true,
    );
    assert_eq!(third["revision"], 2);
    assert_eq!(third["can_undo"], false);
    assert_eq!(third["can_redo"], true);
    let layout =
        |path: &str| invoke(path, &["inspect"], Value::Null, true)["project"]["layout"].take();
    assert_eq!(layout(&original), layout(&undone));
    let fourth = invoke(&undone, &["redo", "--output", &redone], Value::Null, true);
    assert_eq!(fourth["revision"], 3);
    assert_eq!(layout(&edited), layout(&redone));
    let clone = invoke(&redone, &["clone", "--output", &copy], Value::Null, true);
    assert_ne!(clone["project_id"], fourth["project_id"]);
    assert_eq!(
        clone["cloned_from"],
        json!({"project_id":fourth["project_id"],"revision":3})
    );
    assert_eq!(clone["revision"], 0);
    assert_eq!(clone["can_undo"], false);
    assert_eq!(clone["can_redo"], false);
    assert_eq!(layout(&copy), layout(&redone));
    invoke(&copy, &["undo", "--dry-run"], Value::Null, false);
    let result = invoke(
        &undone,
        &["apply", "--output", &branch],
        json!([{"kind":"remove_road","id":"north"}]),
        true,
    );
    assert_eq!(result["can_redo"], false);
    assert_eq!(result["network_compiled"], false);
    assert_eq!(
        invoke(&branch, &["undo", "--dry-run"], Value::Null, true)["project"]["layout"],
        layout(&original)
    );
    for source in [&original, &edited, &undone, &redone, &branch] {
        fs::remove_file(source).unwrap();
    }
    fs::remove_file(input).unwrap();
    assert_eq!(
        movara_scene::load_network(std::path::Path::new(&copy))
            .unwrap()
            .driving_lanes[0]
            .speed_limit_at(12.),
        8.
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn review_lane_counts_and_downstream_rules_before_writing_a_project() {
    use movara_scene::{LayoutEdit, ProjectAction, RoadProject};
    let mut p = RoadProject::blank("Review".into());
    let edits = vec![
        p.draw_street([-250., 0.], None, [100., 0.], false, [1, 1])
            .unwrap(),
    ];
    p.transact(p.base(), ProjectAction::Apply(edits)).unwrap();
    let cross = p
        .draw_street([0., -100.], None, [0., 100.], false, [1, 1])
        .unwrap();
    let rule = LayoutEdit::JunctionTurns {
        id: "auto:1+2".into(),
        prohibited: ["1:0:-1:Right".into()].into(),
    };
    p.transact(p.base(), ProjectAction::Apply(vec![cross, rule]))
        .unwrap();
    let file =
        std::env::temp_dir().join(format!("movara-review-{}.movara.json", p.base().project_id));
    let source = serde_json::to_vec(&p).unwrap();
    fs::write(&file, &source).unwrap();
    let request = json!([{"kind":"street_lane_count","road":"1","side":-1,
        "start":40,"end":156,"count":3,"mode":"shared"}]);
    let inspect =
        |command: &str, input: Value| invoke(file.to_str().unwrap(), &[command], input, true);
    let topology = inspect("topology", Value::Null);
    assert_eq!(
        topology["topology"]["arms"]["auto:1+2"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let reviews = inspect("review-lanes", request.clone());
    assert_eq!(reviews["base"], topology["base"]);
    assert_eq!(reviews["reviews"][0]["rules"][0]["status"], "remapped");
    let at = |s| json!({"key":{"road_id":"1","section_index":0,"lane_id":-1},"station":s});
    let path = inspect("motor-path", json!([at(40), at(300)]));
    assert_eq!(path["path"].as_array().unwrap().len(), 3);
    assert_eq!(path["base"], topology["base"]);
    let output = invoke(
        file.to_str().unwrap(),
        &["apply", "--dry-run"],
        request,
        true,
    );
    assert_eq!(fs::read(&file).unwrap(), source);
    fs::remove_file(&file).unwrap();
    assert_eq!(output["turn_adjustments"][0]["junction"], "auto:1+2");
    assert_eq!(output["turn_adjustments"][0]["previous"]["lane"], -1);
    assert_eq!(output["turn_adjustments"][0]["current"]["lane"], -3);
}

#[test]
fn evaluate_rules_against_trial_conditions_without_editing_the_project() {
    let path =
        std::env::temp_dir().join(format!("movara-rules-{}.movara.json", std::process::id()));
    let file = path.to_str().unwrap();
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/structures.xodr"
    );
    invoke(file, &["import", input], Value::Null, true);
    let before = fs::read(&path).unwrap();
    let read = |weather: &str| invoke(file, &["evaluate-signs"], json!({"weather":weather}), true);
    let dry = read("Clear");
    let wet = read("Rain");
    let sign = |v: &Value| {
        v["signals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "46")
            .unwrap()
            .clone()
    };
    assert_eq!(sign(&dry)["bicycle"], Value::Null);
    assert_eq!(sign(&wet)["car"], Value::Null);
    assert_eq!(sign(&wet)["bicycle"]["kind"], "speed_limit");
    assert_eq!(wet["base"], dry["base"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::remove_file(path).unwrap();
}
