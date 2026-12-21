use axum::{
    Extension, Json, Router,
    body::Body,
    extract::Path,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use cap_std::fs::Dir;
use std::{io, sync::Arc};
use tokio_util::io::ReaderStream;

#[derive(Default, serde::Serialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
pub struct AssetManifest {
    scenes: std::collections::BTreeMap<String, String>,
    vehicles: Vec<String>,
    two_wheelers: Vec<String>,
    pedestrians: Vec<String>,
    animations: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Library {
    local: Option<std::path::PathBuf>,
}

impl Library {
    pub fn new(root: &std::path::Path) -> io::Result<Self> {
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
}

#[derive(Default)]
struct Catalog {
    root: Option<Dir>,
    scenes: std::collections::HashMap<String, Arc<Dir>>,
    manifest: AssetManifest,
}

impl Library {
    fn scan(&self) -> io::Result<Catalog> {
        let mut library = Catalog::default();
        let mut m = AssetManifest::default();
        // Keep a capability to the exact directory that supplied each scene.
        // Discover bundled assets first so local projects override matching names.
        for path in std::iter::once(std::path::Path::new("assets")).chain(self.local.as_deref()) {
            let dir = match Dir::open_ambient_dir(path, cap_std::ambient_authority()) {
                Ok(dir) => dir,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if dir.symlink_metadata("scenes").is_ok_and(|m| m.is_dir()) {
                let scenes = Arc::new(dir.open_dir("scenes")?);
                for entry in scenes.entries()? {
                    let entry = entry?;
                    let Ok(file) = entry.file_name().into_string() else {
                        continue;
                    };
                    if !file.starts_with('.')
                        && !file.contains(['/', '\\'])
                        && entry.file_type()?.is_file()
                        && let Some(name) = file.strip_suffix(".glb")
                    {
                        let key = format!("scenes/{file}");
                        library.scenes.insert(key.clone(), scenes.clone());
                        m.scenes.insert(name.to_owned(), key);
                    }
                }
            }
            if Some(path) == self.local.as_deref() {
                library.root = Some(dir);
            }
        }
        if let Some(root) = &library.root {
            for (kind, items) in [
                ("vehicles", &mut m.vehicles),
                ("two_wheelers", &mut m.two_wheelers),
                ("pedestrians", &mut m.pedestrians),
                ("animations", &mut m.animations),
            ] {
                for prefix in ["", "carla/"] {
                    let path = format!("{prefix}{kind}");
                    if root.symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
                        collect(&root.open_dir(&path)?, &path, items, 0)?;
                    }
                }
                items.sort();
            }
        }
        library.manifest = m;
        Ok(library)
    }
}

fn collect(dir: &Dir, prefix: &str, out: &mut Vec<String>, depth: u8) -> io::Result<()> {
    for entry in dir.entries()? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') || name.contains(['/', '\\']) {
            continue;
        }
        let path = format!("{prefix}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() && depth < 3 {
            collect(&entry.open_dir()?, &path, out, depth + 1)?;
        } else if kind.is_file() && name.to_ascii_lowercase().ends_with(".glb") {
            out.push(path);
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
    let lib = lib.current().await?;
    let m = &lib.manifest;
    if !lib.scenes.contains_key(&path)
        && ![&m.vehicles, &m.two_wheelers, &m.pedestrians, &m.animations]
            .iter()
            .any(|paths| paths.binary_search(&path).is_ok())
    {
        return Err(StatusCode::NOT_FOUND);
    }
    // Keep resolution confined to the open directory even if a file changes after discovery.
    let file = tokio::task::spawn_blocking(move || {
        if let Some(dir) = lib.scenes.get(&path) {
            let name = path.strip_prefix("scenes/")?;
            return dir.open(name).ok();
        }
        lib.root.as_ref()?.open(path).ok()
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    let file = tokio::fs::File::from_std(file.into_std());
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
