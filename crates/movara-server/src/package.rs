//! Portable authoring packages. ZIP uploads are mounted in memory under a
//! fresh project ID. Archive entries never become output filesystem paths.
use crate::{ApiError, Host, ProjectInfo, folders::Mount};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
pub use movara_runtime::package::PackageManifest;
use movara_runtime::package::{self, Import, MAX_ZIP, encode, read_bytes};
pub(crate) use movara_runtime::package::{
    AERIAL, Media, SCENE, VEHICLE_DETAIL, VEHICLES, asset_key, references, vehicle,
};
use std::{fs, path::Path as FilePath};
use uuid::Uuid;
type Result<T> = std::result::Result<T, ApiError>;

pub(crate) fn read_local(root: &FilePath, path: &FilePath) -> Result<Bytes> {
    let missing = || {
        ApiError::invalid(format!(
            "Missing or inaccessible package asset: {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ))
    };
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        || !fs::canonicalize(path).is_ok_and(|p| p.starts_with(root))
        || !fs::symlink_metadata(path.parent().ok_or_else(missing)?).is_ok_and(|m| m.is_dir())
    {
        return Err(missing());
    }
    let file = fs::File::open(path).map_err(|_| missing())?;
    let size = file.metadata().map_err(ApiError::internal)?.len();
    Ok(read_bytes(file, size)?)
}

async fn import(host: &Host, choice: Import, data: Bytes) -> Result<ProjectInfo> {
    import_with_progress(host, choice, data, |_| {}).await
}

async fn import_with_progress(
    host: &Host,
    choice: Import,
    data: Bytes,
    progress: impl Fn(package::ImportStage) + Send + 'static,
) -> Result<ProjectInfo> {
    let target = if let Some(id) = choice.target {
        let project = host.project(id).await?;
        let doc = choice.target_document(&*project.read().await)?;
        Some((doc, host.mount(id).await))
    } else {
        None
    };
    let library = host.assets.clone();
    let (project, media) = tokio::task::spawn_blocking(move || -> Result<_> {
        let target = if let Some((doc, mounted)) = target {
            let assets = match mounted {
                Some(m) => m.snapshot()?,
                None => library.project_media(&doc.layout().name)?,
            };
            Some((doc, assets))
        } else {
            None
        };
        Ok(package::open(data, choice.part, target, progress)?)
    })
    .await
    .map_err(ApiError::internal)??;
    Ok(host
        .publish_project(project, Some(Mount::Package(media.into())))
        .await)
}

pub(crate) async fn open_path(host: &Host, path: &FilePath) -> Result<ProjectInfo> {
    use tokio::io::AsyncReadExt;
    let mut data = Vec::new();
    tokio::fs::File::open(path)
        .await
        .map_err(ApiError::invalid)?
        .take(MAX_ZIP + 1)
        .read_to_end(&mut data)
        .await
        .map_err(ApiError::invalid)?;
    import(host, Import::default(), data.into()).await
}

impl Host {
    /// Snapshot one project with its own assets, sharing the exact writer
    /// used by the HTTP endpoint with headless file-to-file builds.
    pub async fn export_package(&self, id: Uuid) -> Result<(Vec<u8>, PackageManifest)> {
        let host = self.clone();
        let p = host.project(id).await?;
        let doc = p.read().await.source().clone();
        let mounted = host.mount(id).await;
        tokio::task::spawn_blocking(move || {
            let fleet = doc.traffic_plans().plans.iter().any(|p| {
                p.urban_fleet
                    || p.flows.iter().any(|f| f.model.is_some())
                    || p.population.vehicles.iter().any(|v| v.model.is_some())
            });
            let mut media = match mounted {
                Some(media) => media.snapshot()?,
                None => host.assets.project_media(&doc.layout().name)?,
            };
            if fleet {
                host.assets.add_fleet(&mut media)?;
            }
            Ok::<_, ApiError>(encode(doc, media)?)
        })
        .await
        .map_err(ApiError::internal)?
    }
}

async fn export(State(host): State<Host>, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    let (data, _) = host.export_package(id).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=project.movara.zip",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        data,
    ))
}

async fn asset(
    State(host): State<Host>,
    Path((id, path)): Path<(Uuid, String)>,
) -> std::result::Result<impl IntoResponse, StatusCode> {
    let mount = host.mount(id).await.ok_or(StatusCode::NOT_FOUND)?;
    let cache = match &mount {
        Mount::Package(_) => "private, max-age=3600, immutable",
        Mount::Folder(_) => "private, no-cache",
    };
    let bytes = mount
        .entry(path.clone())
        .await
        .ok_or(StatusCode::NOT_FOUND)?;
    let mime = if path == AERIAL {
        "application/json"
    } else if path.ends_with(".webp") {
        "image/webp"
    } else {
        "model/gltf-binary"
    };
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, cache),
        ],
        bytes,
    ))
}

// Only interactive clients request progress. CLI imports keep their HTTP status and JSON.
async fn upload(
    State(host): State<Host>,
    Query(choice): Query<Import>,
    headers: axum::http::HeaderMap,
    data: Bytes,
) -> Result<axum::response::Response> {
    const STREAM: &str = "application/x-ndjson";
    if !headers.get(header::ACCEPT).is_some_and(|v| v == STREAM) {
        return Ok(Json(import(&host, choice, data).await?).into_response());
    }

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let stages = tx.clone();
        let result = import_with_progress(&host, choice, data, move |stage| {
            let _ = stages.send(serde_json::json!({ "stage": stage }));
        })
        .await;
        let _ = tx.send(match result {
            Ok(project) => serde_json::json!({ "project": project }),
            Err(error) => serde_json::json!({ "error": error.to_string() }),
        });
    });
    let lines = futures_util::stream::unfold(rx, |mut rx| async move {
        let line = rx.recv().await?;
        Some((Ok::<_, std::convert::Infallible>(format!("{line}\n")), rx))
    });
    Ok((
        [(header::CONTENT_TYPE, STREAM)],
        axum::body::Body::from_stream(lines),
    )
        .into_response())
}

pub(crate) fn routes() -> Router<Host> {
    Router::new()
        .route("/api/projects/{id}/export/package", get(export))
        .route("/api/assets/packages/{id}/{*path}", get(asset))
        .route(
            "/api/projects/import/package",
            post(upload).layer(DefaultBodyLimit::max(MAX_ZIP as usize)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, Source};
    use movara_runtime::package::{MAX_FILE, Part, check_media, decode, empty_traffic};
    use movara_scene::RoadProject;
    use serde_json::json;
    use std::io::Cursor;

    fn scene(tile: &str) -> Bytes {
        let mut json=serde_json::to_vec(&json!({
            "asset":{"version":"2.0"},"scenes":[{"extras":{"movaraTiles":[{"file":tile,"bounds":[1,2,3,4]}]}}]
        })).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut out = b"glTF".to_vec();
        for n in [2, 20 + json.len() as u32, json.len() as u32] {
            out.extend(n.to_le_bytes());
        }
        out.extend(b"JSON");
        out.extend(json);
        out.into()
    }

    fn sample() -> (RoadProject, Media) {
        let mut project = RoadProject::blank("同名工程".into());
        let mut plans = project.traffic_plans().clone();
        plans.plans[0].seed = u64::MAX - 7;
        plans.plans[0].name = "末班车".into();
        project.set_traffic_plans(plans).unwrap();
        let mesh = scene("test.glb");
        let media = Media::from([
            (SCENE.into(), mesh.clone()),
            ("static/scene/test.glb".into(), mesh.clone()),
            (
                AERIAL.into(),
                Bytes::from_static(br#"{"file":"aerial.webp","tiles":[]}"#),
            ),
            (
                "static/scene/aerial.webp".into(),
                Bytes::from_static(b"RIFFxxxxWEBP"),
            ),
            (format!("{VEHICLES}D1.glb"), mesh),
        ]);
        (project, media)
    }

    #[tokio::test]
    async fn same_title_folders_export_only_their_own_referenced_assets() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let host = Host::new(Mode::Lockstep, 0.05, None).unwrap();
        let (doc, media) = sample();
        let mut ids = Vec::new();
        for key in ["East", "West"] {
            let root = dir.join(key);
            let tiles = root.join("scenes").join(key);
            fs::create_dir_all(&tiles).unwrap();
            fs::create_dir(root.join("vehicles")).unwrap();
            fs::write(
                root.join(format!("{key}.movara.json")),
                serde_json::to_vec(&doc).unwrap(),
            )
            .unwrap();
            fs::write(tiles.with_extension("glb"), &media[SCENE]).unwrap();
            fs::write(tiles.with_extension("ortho.json"), &media[AERIAL]).unwrap();
            fs::write(
                tiles.join("aerial.webp"),
                &media["static/scene/aerial.webp"],
            )
            .unwrap();
            fs::write(tiles.join("test.glb"), scene(&format!("{key}.glb"))).unwrap();
            fs::write(tiles.join("unused.glb"), b"draft").unwrap();
            fs::write(
                root.join("vehicles/D1.glb"),
                &media["dynamic/vehicles/D1.glb"],
            )
            .unwrap();
            if key == "East" {
                fs::create_dir(root.join("vehicles/detail")).unwrap();
                fs::write(root.join("vehicles/detail/D1.glb"), scene("Close.glb")).unwrap();
                fs::write(root.join("vehicles/detail/Gl8.glb"), b"unused").unwrap();
            }
            let info = host.load(Source::Path(root)).await.unwrap();
            ids.push((key, info.project_id));
        }
        for (key, id) in ids {
            let (data, manifest) = host.export_package(id).await.unwrap();
            assert_eq!(manifest.tiles, 1);
            assert_eq!(manifest.images, 1);
            assert_eq!(manifest.vehicles, 1);
            assert_eq!(manifest.vehicle_details, usize::from(key == "East"));
            assert_eq!(manifest.version, if key == "East" { 2 } else { 1 });
            let (_, exported) = decode(data.into()).unwrap();
            assert_eq!(
                exported.get("dynamic/vehicles/detail/D1.glb").cloned(),
                (key == "East").then(|| scene("Close.glb"))
            );
            assert_eq!(
                exported["static/scene/test.glb"],
                scene(&format!("{key}.glb"))
            );
            assert_eq!(
                exported["dynamic/vehicles/D1.glb"],
                media["dynamic/vehicles/D1.glb"]
            );
            assert!(!exported.contains_key("static/scene/unused.glb"));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn import_creates_independent_copies_and_mounts_only_the_selected_layers() {
        let (project, mut media) = sample();
        media.insert(format!("{VEHICLE_DETAIL}D1.glb"), scene("Close.glb"));
        let data = Bytes::from(encode(project.clone(), media.clone()).unwrap().0);
        let host = Host::new(Mode::Lockstep, 0.05, None).unwrap();
        let full = import(&host, Import::default(), data.clone())
            .await
            .unwrap();
        assert_eq!(host.package_media(full.project_id).await.unwrap(), media);
        assert_eq!(
            *host
                .project(full.project_id)
                .await
                .unwrap()
                .read()
                .await
                .source(),
            project
        );
        let roads = import(
            &host,
            Import {
                part: Part::Static,
                ..Default::default()
            },
            data.clone(),
        )
        .await
        .unwrap();
        assert_ne!(full.project_id, roads.project_id);
        let only = host.package_media(roads.project_id).await.unwrap();
        assert_eq!(only.len(), 4);
        assert!(only.contains_key(AERIAL) && only.contains_key(SCENE));
        let traffic = import(
            &host,
            Import {
                part: Part::Traffic,
                ..Default::default()
            },
            data.clone(),
        )
        .await
        .unwrap();
        let models = host.package_media(traffic.project_id).await.unwrap();
        assert_eq!(models.len(), 2);
        assert!(models.contains_key("dynamic/vehicles/D1.glb"));
        assert!(models.contains_key("dynamic/vehicles/detail/D1.glb"));
        for revision in [roads.revision + 1, roads.revision] {
            let result = import(
                &host,
                Import {
                    part: Part::Traffic,
                    target: Some(roads.project_id),
                    revision: Some(revision),
                },
                data.clone(),
            )
            .await;
            if revision != roads.revision {
                assert!(result.is_err());
                continue;
            }
            let merged = result.unwrap();
            assert_ne!(merged.project_id, roads.project_id);
            assert_eq!(host.package_media(merged.project_id).await.unwrap(), media);
            let target = host.project(merged.project_id).await.unwrap();
            assert_eq!(
                target.read().await.source().traffic_history(),
                project.traffic_history()
            );
        }
        let original = host.project(roads.project_id).await.unwrap();
        assert_eq!(original.read().await.traffic(), &empty_traffic().unwrap());
        assert_eq!(host.package_media(roads.project_id).await.unwrap(), only);
    }

    #[test]
    fn reject_bad_references_extraneous_files_and_corrupt_entries() {
        let mut orphan = Media::new();
        orphan.insert(format!("{VEHICLE_DETAIL}D1.glb"), scene("Close.glb"));
        assert!(check_media(&orphan).is_err());
        assert!(!asset_key("dynamic/vehicles/detail/../D1.glb"));
        assert!(!asset_key("dynamic/vehicles/detail/arbitrary.glb"));
        let (doc, mut media) = sample();
        let (mut data, _) = encode(doc, media.clone()).unwrap();
        assert!(decode(Bytes::copy_from_slice(&data[..data.len() - 19])).is_err());
        let i = data.windows(12).position(|b| b == b"RIFFxxxxWEBP").unwrap();
        data[i + 5] ^= 1;
        assert!(decode(data.into()).is_err());
        for path in [
            "../private.glb",
            "tiles/z.glb",
            "/absolute.glb",
            "file.webp",
            "C:\\bad.glb",
        ] {
            assert!(references(SCENE, &scene(path)).is_err());
        }
        for path in [
            "static/scene/../x.glb",
            "/static/scene.glb",
            "dynamic/vehicles/arbitrary.glb",
            "note.txt",
        ] {
            assert!(!asset_key(path));
        }
        media.insert("static/scene/extra.glb".into(), scene("test.glb"));
        assert!(check_media(&media).is_err());
        media.remove("static/scene/extra.glb");
        media.remove("static/scene/test.glb");
        assert!(check_media(&media).is_err());
        assert!(read_bytes(Cursor::new(b"more than requested"), 1).is_err());
        assert!(read_bytes(Cursor::new(b"x"), MAX_FILE + 1).is_err());
    }
}
