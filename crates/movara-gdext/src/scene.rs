//! Import and validate map data without creating a traffic backend.
use godot::prelude::*;
use std::path::{Path, PathBuf};
use std::thread::{Builder, JoinHandle};

const BUSY: &str = "A scene compilation is already pending";

#[derive(Default)]
struct Compilation {
    worker: Option<JoinHandle<Result<String, movara_core::CoreError>>>,
}

impl Drop for Compilation {
    fn drop(&mut self) {
        // A detached worker could outlive the extension when Godot shuts down.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Compilation {
    fn begin(&mut self, source: PathBuf, output: PathBuf) -> Result<(), String> {
        if self.worker.is_some() {
            return Err(BUSY.into());
        }
        let worker = Builder::new()
            .name("scene-compiler".into())
            .spawn(move || movara_scene::compile_network(&source, &output))
            .map_err(|err| err.to_string())?;
        self.worker = Some(worker);
        Ok(())
    }

    fn poll(&mut self) -> Result<Option<String>, String> {
        let Some(worker) = self.worker.as_ref() else {
            return Err("No pending scene compilation".into());
        };
        if !worker.is_finished() {
            return Ok(None);
        }
        match self.worker.take().unwrap().join() {
            Ok(Ok(key)) => Ok(Some(key)),
            Ok(Err(err)) => Err(err.to_string()),
            Err(_) => Err("Scene compiler worker panicked".into()),
        }
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
struct MovaraSceneCompiler {
    base: Base<RefCounted>,
    compilation: Compilation,
    #[init(val = GString::new())]
    last_error: GString,
}

#[godot_api]
impl MovaraSceneCompiler {
    /// Draft editing does not require a compiled network or a running world.
    #[func]
    fn edit_draft(&mut self, project: GString, scene: GString, edits: GString) -> GString {
        let parse =
            |json: GString| serde_json::from_str(&json.to_string()).map_err(|e| e.to_string());
        self.reply((|| {
            movara_scene::edit_draft(parse(project)?, parse(scene)?, parse(edits)?)
        })())
    }

    /// Retain the exact candidate for a single revision-checked editor confirmation.
    #[func]
    fn preview_draft(&mut self, project: GString, scene: GString, edits: GString) -> GString {
        let parse = |json: GString| {
            serde_json::from_str::<serde_json::Value>(&json.to_string()).map_err(|e| e.to_string())
        };
        self.reply((|| {
            let (project, scene, edits) = (parse(project)?, parse(scene)?, parse(edits)?);
            if edits.as_array().is_none_or(Vec::is_empty) {
                return Err("Expected a non-empty array of edits".to_owned());
            }
            let mut draft = movara_scene::edit_draft(project.clone(), scene.clone(), edits)?;
            draft["changes"] = movara_scene::draft_changes(
                (&project, &scene),
                (&draft["project"], &draft["scene"]),
            );
            Ok(draft)
        })())
    }

    #[func]
    fn junction_options(&mut self, project: GString) -> GString {
        self.reply(movara_scene::junction_options(&project.to_string()).map_err(|e| e.to_string()))
    }

    #[func]
    fn sight_line(&mut self, scene: GString, from: Vector3, to: Vector3) -> GString {
        let point = |p: Vector3| [p.x as f64, p.y as f64, p.z as f64];
        self.reply(
            serde_json::from_str(&scene.to_string())
                .map_err(|e| e.to_string())
                .and_then(|data| movara_scene::sight_line(&data, point(from), point(to))),
        )
    }

    #[func]
    fn road_station(&mut self, project: GString, road_id: i64, station: f64) -> GString {
        self.reply(
            movara_scene::road_station(&project.to_string(), road_id, station)
                .map_err(|e| e.to_string()),
        )
    }

    fn reply(&mut self, result: Result<serde_json::Value, String>) -> GString {
        match result {
            Ok(data) => {
                self.last_error = GString::new();
                GString::from(&data.to_string())
            }
            Err(message) => {
                self.last_error = GString::from(&message);
                GString::new()
            }
        }
    }

    #[func]
    fn import_draft(&mut self, source: GString) -> GString {
        match movara_scene::import_draft(Path::new(&source.to_string())) {
            Ok(json) => {
                self.last_error = GString::new();
                GString::from(json.as_str())
            }
            Err(err) => {
                self.last_error = GString::from(&err.to_string());
                GString::new()
            }
        }
    }

    #[func]
    fn compile_network(&mut self, source: GString, output: GString) -> GString {
        if self.compilation.worker.is_some() {
            self.last_error = GString::from(BUSY);
            return GString::new();
        }
        match movara_scene::compile_network(
            Path::new(&source.to_string()),
            Path::new(&output.to_string()),
        ) {
            Ok(key) => {
                self.last_error = GString::new();
                GString::from(key.as_str())
            }
            Err(err) => {
                self.last_error = GString::from(&err.to_string());
                GString::new()
            }
        }
    }

    /// Convert both paths on the calling thread. Only Rust values enter the worker.
    #[func]
    fn begin_compile(&mut self, source: GString, output: GString) -> GString {
        self.last_error = match self
            .compilation
            .begin(source.to_string().into(), output.to_string().into())
        {
            Ok(()) => GString::new(),
            Err(err) => GString::from(&err),
        };
        self.last_error.clone()
    }

    /// Return "pending", the content digest, or an empty string with last_error set.
    #[func]
    fn poll_compile(&mut self) -> GString {
        match self.compilation.poll() {
            Ok(None) => GString::from("pending"),
            Ok(Some(key)) => {
                self.last_error = GString::new();
                GString::from(&key)
            }
            Err(err) => {
                self.last_error = GString::from(&err);
                GString::new()
            }
        }
    }

    #[func]
    fn last_error(&self) -> GString {
        self.last_error.clone()
    }

    #[func]
    fn validate_network(path: GString) -> GString {
        match movara_scene::load_network(Path::new(&path.to_string())) {
            Ok(_) => GString::new(),
            Err(err) => GString::from(&err.to_string()),
        }
    }
}

#[test]
fn compilation_delivers_each_result_once_and_can_restart_after_failure() {
    use std::fs;
    use std::time::{Duration, Instant};

    fn finish(job: &mut Compilation) -> Result<String, String> {
        let start = Instant::now();
        loop {
            if let Some(key) = job.poll()? {
                return Ok(key);
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    let dir = std::env::temp_dir().join(format!("movara-compiler-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let source = dir.join("test.movara.json");
    let mut job = Compilation::default();
    assert!(job.poll().is_err());
    job.begin(source.clone(), dir.clone()).unwrap();
    assert_eq!(job.begin(source.clone(), dir.clone()).unwrap_err(), BUSY);
    assert!(finish(&mut job).is_err());

    fs::write(
        &source,
        r#"{"version":1,"roads":[{"id":1,"start":[0,0],"end":[80,0],"forward":2,"reverse":1}]}"#,
    )
    .unwrap();
    job.begin(source.clone(), dir.clone()).unwrap();
    let key = finish(&mut job).unwrap();
    assert!(job.poll().is_err());
    let package = dir.join(format!("{key}.json"));
    assert_eq!(
        fs::read(&package).unwrap(),
        serde_json::to_vec(&movara_scene::load_network(&source).unwrap()).unwrap()
    );
    assert_eq!(key, movara_scene::compile_network(&source, &dir).unwrap());
    fs::remove_file(source).unwrap();
    fs::remove_file(package).unwrap();
    fs::remove_dir(dir).unwrap();
}
