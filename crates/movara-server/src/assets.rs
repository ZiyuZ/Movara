use crate::package::{AERIAL, Media, SCENE, VEHICLES};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Component, Path as StdPath, PathBuf},
    sync::Arc,
};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

#[derive(Default, serde::Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct AssetManifest {
    scenes: BTreeMap<String, String>,
    orthophotos: BTreeMap<String, String>,
    vehicles: Vec<String>,
    two_wheelers: Vec<String>,
    pedestrians: Vec<String>,
    animations: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Library {
    local: Option<PathBuf>,
}

impl Library {
    pub fn new(root: &StdPath) -> io::Result<Self> {
        let library = Self {
            local: Some(root.to_owned()),
        };
        library.scan()?;
        Ok(library)
    }

    async fn current(self: Arc<Self>) -> Result<Catalog, StatusCode> {
        tokio::task::spawn_blocking(move || self.scan())
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    }

    /// Resolve just the current project's assets. Never recursively include a
    /// local asset folder, an unrelated scene, or the user's actor library.
    pub(crate) fn project_media(&self, name: &str) -> Result<Media, crate::ApiError> {
        use crate::ApiError;
        let catalog = self.scan().map_err(ApiError::internal)?;
        let mut result = Media::default();
        let key = |s: &str| {
            let lower = s.to_lowercase();
            lower
                .trim_end_matches(".movara.json")
                .chars()
                .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-'))
                .collect::<String>()
        };
        let wanted = key(name);
        for (index, dest) in [
            (&catalog.manifest.scenes, SCENE),
            (&catalog.manifest.orthophotos, AERIAL),
        ] {
            let Some((stem, path)) = index.iter().find(|(s, _)| key(s) == wanted) else {
                continue;
            };
            let (root, file) = &catalog.files[path];
            let data = crate::package::read_local(root, file)?;
            for file in crate::package::references(dest, &data)? {
                let data = crate::package::read_local(root, &root.join(stem).join(&file))?;
                result.insert(format!("static/scene/{file}"), data);
            }
            result.insert(dest.into(), data);
        }
        Ok(result)
    }

    // Use the editor's named fleet only. A static-only project can acquire
    // new fleet plans long after the original package was imported.
    pub(crate) fn add_fleet(&self, result: &mut Media) -> Result<(), crate::ApiError> {
        use crate::ApiError;
        // Resolve model overrides from the same library as the scene.
        // Bundled known models fill any gaps in a partial local set.
        let mut dirs = self
            .local
            .iter()
            .map(|root| root.join("vehicles"))
            .collect::<Vec<_>>();
        dirs.extend(
            [
                "app/public/assets/vehicles",
                "app/dist/assets/vehicles",
                "assets/vehicles",
            ]
            .map(PathBuf::from),
        );
        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            let root = fs::canonicalize(dir).map_err(ApiError::internal)?;
            for entry in fs::read_dir(&root).map_err(ApiError::internal)? {
                let entry = entry.map_err(ApiError::internal)?;
                let Some(file) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if crate::package::vehicle(&file)
                    && entry.file_type().is_ok_and(|t| t.is_file())
                    && !result.contains_key(&format!("{VEHICLES}{file}"))
                {
                    result.insert(
                        format!("{VEHICLES}{file}"),
                        crate::package::read_local(&root, &entry.path())?,
                    );
                }
            }
        }
        Ok(())
    }

    fn scan(&self) -> io::Result<Catalog> {
        let mut catalog = Catalog::default();
        let mut m = AssetManifest::default();
        // Discover bundled assets first so local assets override matching scene names.
        for base in std::iter::once(StdPath::new("assets")).chain(self.local.as_deref()) {
            let scenes_dir = base.join("scenes");
            let meta = match fs::symlink_metadata(&scenes_dir) {
                Ok(meta) if meta.is_dir() => meta,
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let _ = meta;
            let root_canon = fs::canonicalize(&scenes_dir)?;
            for entry in fs::read_dir(&scenes_dir)? {
                let entry = entry?;
                let Ok(file) = entry.file_name().into_string() else {
                    continue;
                };
                if file.starts_with('.') || !entry.file_type()?.is_file() {
                    continue;
                }
                let (name, map) = if let Some(name) = file.strip_suffix(".glb") {
                    (name, &mut m.scenes)
                } else if let Some(name) = file.strip_suffix(".ortho.json") {
                    (name, &mut m.orthophotos)
                } else {
                    continue;
                };
                let path = entry.path();
                if fs::canonicalize(&path).is_ok_and(|c| c.starts_with(&root_canon)) {
                    let key = format!("scenes/{file}");
                    catalog
                        .files
                        .insert(key.clone(), (root_canon.clone(), path));
                    map.insert(name.to_owned(), key);
                }
            }
        }
        if let Some(root) = &self.local
            && fs::symlink_metadata(root).is_ok_and(|meta| meta.is_dir())
        {
            let root_canon = fs::canonicalize(root)?;
            for (kind, items) in [
                ("vehicles", &mut m.vehicles),
                ("two_wheelers", &mut m.two_wheelers),
                ("pedestrians", &mut m.pedestrians),
                ("animations", &mut m.animations),
            ] {
                for prefix in ["", "carla/"] {
                    let rel = format!("{prefix}{kind}");
                    let dir = root.join(&rel);
                    match fs::symlink_metadata(&dir) {
                        Ok(meta) if meta.is_dir() => {
                            collect(&root_canon, &dir, &rel, items, &mut catalog.files, 0)?;
                        }
                        Ok(_) => continue,
                        Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(e),
                    }
                }
                items.sort();
            }
        }
        catalog.manifest = m;
        Ok(catalog)
    }
}

#[derive(Default)]
struct Catalog {
    files: HashMap<String, (PathBuf, PathBuf)>,
    manifest: AssetManifest,
}

impl Catalog {
    // Detail GLBs are siblings under scenes/<scene stem>/. They follow the
    // winning base asset (including local overrides) without becoming projects
    // in the manifest or requiring a recursive scan for each tile request.
    async fn locate(&self, path: &str) -> Option<(&StdPath, PathBuf)> {
        if let Some((root, file)) = self.files.get(path) {
            return Some((root, file.clone()));
        }
        let (scene, file) = path.strip_prefix("scenes/")?.split_once('/')?;
        if scene.starts_with('.') || file.starts_with('.') || file.contains(['/', '\\']) {
            return None;
        }
        let base = if file.ends_with(".glb") {
            "glb"
        } else if file.starts_with("aerial") && file.ends_with(".webp") {
            "ortho.json"
        } else {
            return None;
        };
        let (root, _) = self.files.get(&format!("scenes/{scene}.{base}"))?;
        let dir = root.join(scene);
        let tile = dir.join(file);
        if !tokio::fs::symlink_metadata(&dir).await.ok()?.is_dir()
            || !tokio::fs::symlink_metadata(&tile).await.ok()?.is_file()
        {
            return None;
        }
        Some((root, tile))
    }
}

fn collect(
    root_canon: &StdPath,
    dir: &StdPath,
    prefix: &str,
    out: &mut Vec<String>,
    files: &mut HashMap<String, (PathBuf, PathBuf)>,
    depth: u8,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{prefix}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() && depth < 3 {
            collect(root_canon, &entry.path(), &rel, out, files, depth + 1)?;
        } else if kind.is_file() && name.to_ascii_lowercase().ends_with(".glb") {
            let path = entry.path();
            if fs::canonicalize(&path).is_ok_and(|c| c.starts_with(root_canon)) {
                files.insert(rel.clone(), (root_canon.to_owned(), path));
                out.push(rel);
            }
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct Scope {
    project_id: Option<Uuid>,
}

async fn manifest(
    Extension(lib): Extension<Arc<Library>>,
    State(host): State<crate::Host>,
    Query(scope): Query<Scope>,
) -> Result<impl IntoResponse, StatusCode> {
    let mut m = lib.current().await?.manifest;
    if let Some(id) = scope.project_id
        && let Some(media) = host.mount(id).await
    {
        let project = host.project(id).await.map_err(|_| StatusCode::NOT_FOUND)?;
        let name = project.read().await.info.name.clone();
        // An empty layer intentionally hides same-named entries on this machine.
        m.scenes.clear();
        m.orthophotos.clear();
        for path in media.keys() {
            let scoped = format!("packages/{id}/{path}");
            match path.as_str() {
                SCENE => {
                    m.scenes.insert(name.clone(), scoped);
                }
                AERIAL => {
                    m.orthophotos.insert(name.clone(), scoped);
                }
                key if key.starts_with(VEHICLES) => m.vehicles.push(scoped),
                _ => {}
            }
        }
    }
    Ok(([(header::CACHE_CONTROL, "no-cache")], Json(m)))
}
pub fn routes(library: Arc<Library>) -> Router<crate::Host> {
    Router::new()
        .route("/api/assets/manifest", get(manifest))
        .route("/api/assets/{*path}", get(asset))
        .layer(Extension(library))
}

async fn asset(
    Extension(lib): Extension<Arc<Library>>,
    Path(path): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    if StdPath::new(&path)
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let catalog = lib.current().await?;
    let (root_canon, file_path) = catalog.locate(&path).await.ok_or(StatusCode::NOT_FOUND)?;
    let canon = tokio::fs::canonicalize(file_path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    if !canon.starts_with(root_canon) {
        return Err(StatusCode::NOT_FOUND);
    }
    let file = tokio::fs::File::open(&canon)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let meta = file.metadata().await.map_err(|_| StatusCode::NOT_FOUND)?;
    if !meta.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let mime = if path.ends_with(".ortho.json") {
        "application/json"
    } else if path.ends_with(".webp") {
        "image/webp"
    } else {
        "model/gltf-binary"
    };
    Ok((
        [
            (header::CONTENT_TYPE, mime.to_owned()),
            (header::CACHE_CONTROL, "no-cache".into()),
            (header::CONTENT_LENGTH, meta.len().to_string()),
        ],
        Body::from_stream(ReaderStream::new(file)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn scene_tiles_are_private_to_the_base_scene() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let scenes = dir.join("scenes");
        let tiles = scenes.join("Example");
        fs::create_dir_all(&tiles).unwrap();
        fs::write(scenes.join("Example.glb"), b"scene").unwrap();
        fs::write(scenes.join("Example.ortho.json"), b"{}").unwrap();
        fs::write(tiles.join("aerial_1_2.webp"), b"image").unwrap();
        fs::write(tiles.join("private.webp"), b"other").unwrap();
        fs::write(tiles.join("west.glb"), b"detail").unwrap();
        fs::write(tiles.join(".private.glb"), b"hidden").unwrap();
        fs::write(tiles.join("notes.txt"), b"other").unwrap();
        let c = Library::new(&dir).unwrap().scan().unwrap();
        assert!(c.manifest.scenes.contains_key("Example"));
        assert_eq!(
            c.manifest.orthophotos["Example"],
            "scenes/Example.ortho.json"
        );
        let (_, tile) = c.locate("scenes/Example/aerial_1_2.webp").await.unwrap();
        assert_eq!(fs::read(tile).unwrap(), b"image");
        assert!(!c.manifest.scenes.contains_key("west"));
        let (_, tile) = c.locate("scenes/Example/west.glb").await.unwrap();
        assert_eq!(fs::read(tile).unwrap(), b"detail");
        for path in [
            "scenes/Example/missing.glb",
            "scenes/Example/.private.glb",
            "scenes/Example/notes.txt",
            "scenes/Example/private.webp",
            "scenes/Example/aerial/../private.webp",
            "scenes/Example/aerial_1_2.json",
            "scenes/Example/sub/west.glb",
            "scenes/Example/../Example.glb",
            "scenes/Other/west.glb",
        ] {
            assert!(c.locate(path).await.is_none(), "{path}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tiles.join("west.glb"), tiles.join("alias.glb")).unwrap();
            assert!(c.locate("scenes/Example/alias.glb").await.is_none());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
