mod scene_cli {
    use serde_json::{Value, json};
    use std::{
        fs,
        io::Write,
        process::{Command, Stdio},
    };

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
    fn taper_review_uses_the_chosen_standard_and_design_speed() {
        let map = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/maps/HarborAvenue.movara.json"
        );
        let review = |profile: &str, speed: &str, ok| {
            invoke(
                map,
                &[
                    "review-tapers",
                    "5",
                    "--profile",
                    profile,
                    "--design-kmh",
                    speed,
                ],
                Value::Null,
                ok,
            )
        };
        let output = review("wuhan-2024", "60", true);
        assert_eq!(output["profile"], "wuhan-2024");
        let tapers = output["tapers"].as_array().unwrap();
        assert!(!tapers.is_empty());
        assert!(tapers.iter().all(|taper| taper["minimum_m"] == 60.));
        let untabulated = review("wuhan-2024", "50", true);
        assert!(untabulated["tapers"][0]["minimum_m"].is_null());
        review("unknown", "60", false);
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
        assert_eq!(saved["layout"]["roads"][0]["spec"]["name"], "West approach");
        let road = saved["layout"]["roads"][0].clone();
        invoke(
            blank.to_str().unwrap(),
            &["apply", "--dry-run"],
            json!([{"kind":"add_road","road":road}]),
            false,
        );
        let compile = |saved: &Value| {
            serde_json::from_value::<movara_scene::RoadProject>(saved.clone())
                .unwrap()
                .compile()
        };
        saved["source"]["xml"] = json!("modified");
        assert!(compile(&saved).is_err());
        saved["source"] = Value::Null;
        assert_eq!(compile(&saved).unwrap().unwrap(), network);
        saved["layout"]["roads"][0]["spec"]["lane_sections"][0]["s"] = json!(1.);
        assert!(compile(&saved).is_err());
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
        let input = dir.join("road.xodr");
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
            json!([{"kind":"delete_selection","ids":["north"]}]),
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
}

mod road_editing {
    use movara_core::CoreError;
    use movara_scene::{LayoutEdit, ProjectAction, RoadProject, SceneBuild};
    fn edit(p: &mut RoadProject, changes: Vec<LayoutEdit>) -> Result<SceneBuild, CoreError> {
        p.transact_build(p.base(), ProjectAction::Apply(changes))
    }
    fn grid() -> Result<RoadProject, CoreError> {
        let mut p = RoadProject::blank("Grid".into());
        for (a, b) in [([-100., 0.], [100., 0.]), ([0., -100.], [0., 100.])] {
            let add = LayoutEdit::DrawRoad {
                start: a,
                through: None,
                end: b,
                crossing: true,
                counts: [2, 2],
                target: None,
            };
            edit(&mut p, vec![add])?;
        }
        Ok(p)
    }

    #[test]
    fn paint_is_clipped_to_each_piece_and_undo_restores_the_original() -> Result<(), CoreError> {
        let mut p = grid()?;
        let before = p.clone();
        let range = |start, end| LayoutEdit::RoadMarkingRange {
            road: "1".into(),
            lane: -1,
            start,
            end,
            pattern: "solid".into(),
            color: "yellow".into(),
            width: 0.19,
        };
        assert!(edit(&mut p, vec![range(60., 30.)]).is_err());
        let scene = edit(&mut p, vec![range(30., 170.)])?;
        let marks = &p.layout().roads[0].lane_sections[0].right[0].road_marks;
        assert_eq!(marks.len(), 3);
        assert_eq!(marks[1].lane_change, "none");
        let pieces = scene.resolved(&p)?;
        for id in ["1", "1@1"] {
            let road = pieces.roads.iter().find(|r| r.id == id).unwrap();
            let m = &road.lane_sections[0].right[0].road_marks;
            let station = if id == "1" { 30. } else { 170. };
            let at = station - scene.spans[id].start;
            let change = m
                .iter()
                .position(|v| (v.s_offset - at).abs() < 1e-7)
                .unwrap();
            assert_eq!(m[change - usize::from(id != "1")].color, "yellow");
            assert_eq!(m[change - usize::from(id == "1")].kind, "broken");
            assert!(
                m.iter()
                    .all(|v| v.s_offset >= 0. && v.s_offset < road.length)
            );
            if id == "1" {
                assert_eq!(m.last().unwrap().kind, "none");
            }
        }
        p.transact(p.base(), ProjectAction::Undo)?;
        assert_eq!(before.layout(), p.layout());
        Ok(())
    }

    #[test]
    fn split_join_and_insert_keep_the_smooth_alignment() -> Result<(), CoreError> {
        use movara_scene::model::RoadTangent;
        for mixed in [false, true] {
            let mut p = RoadProject::blank("Smooth".into());
            let add = LayoutEdit::DrawRoad {
                start: [0., 0.],
                through: None,
                end: [160., 0.],
                crossing: true,
                counts: [2, 2],
                target: None,
            };
            edit(&mut p, vec![add])?;
            let mut points = vec![[0., 0.], [80., 20.], [160., 0.]];
            let mut tangents = vec![None, Some(RoadTangent::Linked([0., 25., 25.])), None];
            let mut radii = vec![];
            if mixed {
                points.push([240., 0.]);
                tangents.push(None);
                radii = vec![None, Some(20.)];
            }
            edit(
                &mut p,
                vec![LayoutEdit::RoadPath {
                    id: "1".into(),
                    points,
                    radii,
                    tangents,
                }],
            )?;
            let old = p.layout().roads[0].clone();
            let check = |p: &RoadProject| -> Result<(), CoreError> {
                let new = &p.layout().roads[0];
                assert!((new.length - old.length).abs() < 0.02);
                for i in 0..101 {
                    let t = i as f64 / 100.;
                    let a = old.eval_reference_line(t * old.length)?.position;
                    let b = new.eval_reference_line(t * new.length)?.position;
                    assert!((a.x - b.x).hypot(a.y - b.y) < 0.01);
                }
                Ok(())
            };
            edit(
                &mut p,
                vec![LayoutEdit::InsertRoadPoint {
                    id: "1".into(),
                    station: 50.,
                }],
            )?;
            check(&p)?;
            p.transact(p.base(), ProjectAction::Undo)?;
            edit(
                &mut p,
                vec![LayoutEdit::SplitRoad {
                    id: "1".into(),
                    station: 50.,
                    new_id: "2".into(),
                }],
            )?;
            let a = &p.layout().roads[0];
            let b = &p.layout().roads[1];
            assert!((a.eval_reference_line(a.length)?.heading - b.geometries[0].hdg).abs() < 1e-6);
            edit(
                &mut p,
                vec![LayoutEdit::MergeRoads {
                    id: "1".into(),
                    other: "2".into(),
                }],
            )?;
            check(&p)?;
            for _ in 0..2 {
                p.transact(p.base(), ProjectAction::Undo)?;
            }
            assert_eq!(old, p.layout().roads[0]);
        }
        Ok(())
    }

    #[test]
    fn sidewalks_gate_generated_crossings_and_restore_after_undo() -> Result<(), CoreError> {
        let mut p = grid()?;
        let original = p.compile()?;
        let scene = edit(
            &mut p,
            vec![LayoutEdit::RoadWalks {
                id: "1".into(),
                left: false,
                right: true,
            }],
        )?;
        let layout = scene.resolved(&p)?;
        for r in layout
            .roads
            .iter()
            .filter(|r| scene.spans.contains_key(&r.id))
        {
            assert_eq!(
                r.objects.iter().any(|o| o.object_type == "crosswalk"),
                scene.spans[&r.id].road == "2"
            );
        }
        assert_eq!(p.transact(p.base(), ProjectAction::Undo)?, original);
        Ok(())
    }

    #[test]
    fn xinjiekou_square_rebuilds_from_the_project_and_replays_each_edit() -> Result<(), CoreError> {
        let mut p: RoadProject = serde_json::from_str(include_str!(
            "../../../assets/maps/XinjiekouSquare.movara.json"
        ))
        .unwrap();
        let before = p.compile()?.unwrap();
        let ring = p.layout().roads.iter().find(|r| r.roundabout).unwrap();
        assert_eq!(ring.name, "Xinjiekou Roundabout");
        assert!(before.view.signals.iter().any(|s| s.dynamic));
        assert!(!before.view.guardrails.is_empty());
        assert!(
            before
                .view
                .road_surfaces
                .iter()
                .any(|surface| surface.kind == "biking")
        );
        for _ in 0..4 {
            p.transact(p.base(), ProjectAction::Undo)?;
        }
        assert!(p.layout().roads.is_empty());
        for _ in 0..4 {
            p.transact(p.base(), ProjectAction::Redo)?;
        }
        assert_eq!(p.compile()?.unwrap(), before);
        Ok(())
    }
}

#[test]
fn documented_scene_requests_match_wire_types() {
    let guide = include_str!("../../../docs/zh/scene/cli.md");
    let mut batches = 0;
    let mut paths = 0;
    for block in guide.split("```json\n").skip(1) {
        let (body, _) = block.split_once("\n```").unwrap();
        let values: Vec<serde_json::Value> = serde_json::from_str(body).unwrap();
        if values[0].get("kind").is_some() {
            serde_json::from_str::<Vec<movara_scene::LayoutEdit>>(body).unwrap();
            batches += 1;
        } else {
            serde_json::from_str::<[movara_scene::LaneLocation; 2]>(body).unwrap();
            paths += 1;
        }
    }
    for block in guide.split("<<'JSON'\n").skip(1) {
        let (body, _) = block.split_once("\nJSON").unwrap();
        serde_json::from_str::<Vec<movara_scene::LayoutEdit>>(body).unwrap();
    }
    assert!(batches > 0 && paths > 0);
}
