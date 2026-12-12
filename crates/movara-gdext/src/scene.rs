//! Import and validate map data without creating a traffic backend.
use godot::prelude::*;
use std::path::Path;

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
struct MovaraSceneCompiler {
    base: Base<RefCounted>,
    #[init(val = GString::new())]
    last_error: GString,
}

#[godot_api]
impl MovaraSceneCompiler {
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
