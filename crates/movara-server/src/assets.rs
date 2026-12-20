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
    vehicles: Vec<String>,
    two_wheelers: Vec<String>,
    pedestrians: Vec<String>,
    animations: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Library {
    root: Option<Dir>,
    manifest: Arc<AssetManifest>,
}

impl Library {
    pub fn scan(root: &std::path::Path) -> io::Result<Self> {
        let root = match Dir::open_ambient_dir(root, cap_std::ambient_authority()) {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut m = AssetManifest::default();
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
        Ok(Self {
            root: Some(root),
            manifest: Arc::new(m),
        })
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
            get(
                |Extension(lib): Extension<Arc<Library>>| async move { Json(lib.manifest.clone()) },
            ),
        )
        .route("/api/assets/{*path}", get(model))
        .layer(Extension(library))
}

async fn model(
    Extension(lib): Extension<Arc<Library>>,
    Path(path): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let m = &lib.manifest;
    if ![&m.vehicles, &m.two_wheelers, &m.pedestrians, &m.animations]
        .iter()
        .any(|paths| paths.binary_search(&path).is_ok())
    {
        return Err(StatusCode::NOT_FOUND);
    }
    // Keep resolution confined to the open directory even if a file changes after discovery.
    let file = tokio::task::spawn_blocking(move || lib.root.as_ref()?.open(path).ok())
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
            (header::CACHE_CONTROL, "private, max-age=3600".into()),
            (header::CONTENT_LENGTH, meta.len().to_string()),
        ],
        Body::from_stream(ReaderStream::new(file)),
    ))
}
