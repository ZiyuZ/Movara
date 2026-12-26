use axum::{
    Extension, Json, Router,
    body::Body,
    extract::Path,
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

#[derive(Default, serde::Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct AssetManifest {
    scenes: BTreeMap<String, String>,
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
                if let Some(name) = file.strip_suffix(".glb") {
                    let path = entry.path();
                    if fs::canonicalize(&path).is_ok_and(|c| c.starts_with(&root_canon)) {
                        let key = format!("scenes/{file}");
                        catalog
                            .files
                            .insert(key.clone(), (root_canon.clone(), path));
                        m.scenes.insert(name.to_owned(), key);
                    }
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

pub fn routes(library: Arc<Library>) -> Router<crate::Host> {
    Router::new()
        .route(
            "/api/assets/manifest",
            get(|Extension(lib): Extension<Arc<Library>>| async move {
                lib.current().await.map(|catalog| {
                    (
                        [(header::CACHE_CONTROL, "no-cache")],
                        Json(catalog.manifest),
                    )
                })
            }),
        )
        .route("/api/assets/{*path}", get(model))
        .layer(Extension(library))
}

async fn model(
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
    let (root_canon, file_path) = catalog.files.get(&path).ok_or(StatusCode::NOT_FOUND)?;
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
    Ok((
        [
            (header::CONTENT_TYPE, "model/gltf-binary".to_owned()),
            (header::CACHE_CONTROL, "no-cache".into()),
            (header::CONTENT_LENGTH, meta.len().to_string()),
        ],
        Body::from_stream(ReaderStream::new(file)),
    ))
}
