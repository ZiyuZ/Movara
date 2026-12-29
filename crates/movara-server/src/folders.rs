//! The local project shelf is separate from the shared asset library.
//! Listing it only touches filenames and optional small display metadata.
use crate::{
    ApiError,
    package::{
        AERIAL, Media, SCENE, VEHICLE_DETAIL, VEHICLES, asset_key, read_local, references, vehicle,
    },
};
use axum::{Json, body::Bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Label {
    title: String,
    description: String,
}

#[derive(Serialize)]
pub(crate) struct Entry {
    key: String,
    path: PathBuf,
    #[serde(flatten)]
    label: Label,
}

fn directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

// Resolve a livery and its optional higher detail mesh as a single unit.
// A project override must never pick up another library's detail model.
pub(crate) fn vehicle_files(fleet: &Path) -> Result<BTreeMap<String, PathBuf>, ApiError> {
    let mut files = BTreeMap::new();
    if !directory(fleet) {
        return Ok(files);
    }
    let detail = fleet.join("detail");
    let has_detail = directory(&detail);
    for entry in fs::read_dir(fleet).map_err(ApiError::internal)? {
        let file = entry.map_err(ApiError::internal)?;
        let name = file.file_name().to_string_lossy().into_owned();
        if vehicle(&name) && regular(&file.path()) {
            files.insert(format!("{VEHICLES}{name}"), file.path());
            if has_detail && regular(&detail.join(&name)) {
                files.insert(format!("{VEHICLE_DETAIL}{name}"), detail.join(name));
            }
        }
    }
    Ok(files)
}

// A loose document wins over an older distributable in the same directory.
fn document(dir: &Path) -> Option<PathBuf> {
    let key = dir.file_name()?.to_str()?;
    if key.starts_with('.') || key.contains('\\') || !directory(dir) {
        return None;
    }
    ["movara.json", "xodr", "movara.zip"]
        .map(|suffix| dir.join(format!("{key}.{suffix}")))
        .into_iter()
        .find(|file| regular(file))
}

fn list(root: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    if !directory(root) {
        return Ok(entries);
    }
    for item in fs::read_dir(root)? {
        let item = item?;
        let path = item.path();
        if document(&path).is_none() {
            continue;
        }
        let key = item.file_name().to_string_lossy().into_owned();
        let file = path.join("catalog.json");
        let mut label: Label = fs::symlink_metadata(&file)
            .ok()
            .filter(|m| m.is_file() && m.len() <= 8192)
            .and_then(|_| fs::read(file).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        if label.title.trim().is_empty() {
            label.title.clone_from(&key);
        }
        entries.push(Entry { key, path, label });
    }
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(entries)
}

pub(crate) async fn index() -> Result<Json<Vec<Entry>>, ApiError> {
    tokio::task::spawn_blocking(|| list(Path::new("projects")))
        .await
        .map_err(ApiError::internal)?
        .map(Json)
        .map_err(ApiError::internal)
}

/// Resolve a project directory for both the HTTP host and the offline packer.
pub fn resolve_project_path(path: PathBuf) -> Result<PathBuf, ApiError> {
    if !path.is_dir() {
        return Ok(path);
    }
    document(&path).ok_or_else(|| ApiError::invalid("No matching document in project directory"))
}

/// Both media sources use the same project-scoped URLs. Folder tiles stay
/// on disk until requested. Only declared references enter a distribution.
#[derive(Clone)]
pub(crate) enum Mount {
    Package(Arc<Media>),
    Folder(Arc<Folder>),
}

pub(crate) struct Folder {
    #[cfg(all(unix, debug_assertions))]
    pub(crate) source: PathBuf,
    root: PathBuf,
    files: BTreeMap<String, PathBuf>,
}

impl Folder {
    pub(crate) fn open(source: &Path) -> Result<Option<Self>, ApiError> {
        let Some(dir) = source.parent() else {
            return Ok(None);
        };
        let Some(key) = dir.file_name().and_then(|n| n.to_str()) else {
            return Ok(None);
        };
        if !directory(dir)
            || !regular(source)
            || !["movara.json", "xodr"]
                .iter()
                .any(|suffix| dir.join(format!("{key}.{suffix}")) == source)
        {
            return Ok(None);
        }
        let root = dir.canonicalize().map_err(ApiError::internal)?;
        let mut files = BTreeMap::new();
        let scenes = root.join("scenes");
        if directory(&scenes) {
            for (suffix, dest) in [("glb", SCENE), ("ortho.json", AERIAL)] {
                let path = scenes.join(format!("{key}.{suffix}"));
                if regular(&path) {
                    files.insert(dest.to_owned(), path);
                }
            }
        }
        files.extend(vehicle_files(&root.join("vehicles"))?);
        Ok(Some(Self {
            #[cfg(all(unix, debug_assertions))]
            source: source.to_owned(),
            root,
            files,
        }))
    }

    fn read(&self, key: &str) -> Result<Bytes, ApiError> {
        if let Some(path) = self.files.get(key) {
            return read_local(&self.root, path);
        }
        let Some(tile) = key.strip_prefix("static/scene/").filter(|_| asset_key(key)) else {
            return Err(ApiError::invalid("Unknown project asset"));
        };
        let base = if tile.ends_with(".webp") {
            AERIAL
        } else {
            SCENE
        };
        if !self.files.contains_key(base) || !directory(&self.root.join("scenes")) {
            return Err(ApiError::invalid("Missing root asset"));
        }
        let stem = self.root.file_name().expect("named directory");
        read_local(&self.root, &self.root.join("scenes").join(stem).join(tile))
    }
}

impl Mount {
    pub(crate) fn keys(&self) -> Box<dyn Iterator<Item = &String> + '_> {
        match self {
            Self::Package(media) => Box::new(media.keys()),
            Self::Folder(folder) => Box::new(folder.files.keys()),
        }
    }

    pub(crate) async fn entry(&self, path: String) -> Option<Bytes> {
        match self {
            Self::Package(media) => media.get(&path).cloned(),
            Self::Folder(folder) => {
                let folder = folder.clone();
                tokio::task::spawn_blocking(move || folder.read(&path))
                    .await
                    .ok()?
                    .ok()
            }
        }
    }

    pub(crate) fn snapshot(&self) -> Result<Media, ApiError> {
        match self {
            Self::Package(media) => Ok((**media).clone()),
            Self::Folder(folder) => {
                let mut media = Media::new();
                for key in folder.files.keys() {
                    let bytes = folder.read(key)?;
                    if matches!(key.as_str(), SCENE | AERIAL) {
                        for file in references(key, &bytes)? {
                            let tile = format!("static/scene/{file}");
                            media.insert(tile.clone(), folder.read(&tile)?);
                        }
                    }
                    media.insert(key.clone(), bytes);
                }
                Ok(media)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_matching_directories_are_listed_and_authoring_files_win() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        assert!(list(&root).unwrap().is_empty());
        for key in ["南岸", "A", ".staging", "backup"] {
            fs::create_dir_all(root.join(key)).unwrap();
        }
        let dir = root.join("南岸");
        fs::write(dir.join("catalog.json"), r#"{"title":"客运站"}"#).unwrap();
        fs::write(dir.join("南岸.movara.zip"), b"zip").unwrap();
        fs::write(dir.join("南岸.movara.json"), b"json").unwrap();
        fs::write(root.join("A/A.xodr"), b"road").unwrap();
        fs::write(root.join("A/catalog.json"), b"unfinished").unwrap();
        fs::write(root.join(".staging/.staging.xodr"), b"road").unwrap();
        fs::write(root.join("backup/A.xodr"), b"other").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, root.join("linked")).unwrap();
        let entries = list(&root).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].label.title, "A");
        assert_eq!(entries[1].label.title, "客运站");
        assert_eq!(
            resolve_project_path(dir.clone()).unwrap(),
            dir.join("南岸.movara.json")
        );
        fs::remove_file(dir.join("南岸.movara.json")).unwrap();
        assert_eq!(
            resolve_project_path(dir.clone()).unwrap(),
            dir.join("南岸.movara.zip")
        );
        assert!(resolve_project_path(root.join("backup")).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mounts_are_lazy_and_private_to_the_selected_directory() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let dir = root.join("Park");
        let tiles = dir.join("scenes/Park");
        fs::create_dir_all(&tiles).unwrap();
        let source = dir.join("Park.movara.json");
        fs::write(&source, b"{}").unwrap();
        fs::write(dir.join("scenes/Park.glb"), b"base").unwrap();
        fs::write(dir.join("scenes/Second.glb"), b"other scene").unwrap();
        let folder = Folder::open(&source).unwrap().unwrap();
        assert_eq!(folder.files.len(), 1);
        fs::write(tiles.join("west.glb"), b"requested").unwrap();
        assert_eq!(
            folder.read("static/scene/west.glb").unwrap(),
            &b"requested"[..]
        );
        for path in [
            "static/scene/../Second.glb",
            "scenes/Second.glb",
            "static/scene/aerial.webp",
            "static/scene/note.txt",
        ] {
            assert!(folder.read(path).is_err(), "{path}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&source, tiles.join("link.glb")).unwrap();
            assert!(folder.read("static/scene/link.glb").is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
