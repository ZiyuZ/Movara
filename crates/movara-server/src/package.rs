//! Portable authoring packages. ZIP uploads are mounted in memory under a
//! fresh project ID. Archive entries never become output filesystem paths.
use crate::{ApiError, Host, ProjectInfo, Source, folders::Mount};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use movara_runtime::project::Project;
use movara_scene::{PlanHistory, RoadProject, TrafficPlan, TrafficPlanSet};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Cursor, Read, Write},
    path::Path as FilePath,
};
use uuid::Uuid;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MIB: u64 = 1 << 20;
const MAX_ZIP: u64 = 256 * MIB;
const MAX_FILE: u64 = 128 * MIB;
const MAX_TOTAL: u64 = 512 * MIB;
const MAX_ENTRIES: usize = 8192;
const MANIFEST: &str = "manifest.json";
const ROAD: &str = "static/project.movara.json";
const XODR: &str = "static/network.xodr";
const TRAFFIC: &str = "dynamic/traffic.json";
pub(crate) const SCENE: &str = "static/scene.glb";
pub(crate) const AERIAL: &str = "static/scene.ortho.json";
pub(crate) const VEHICLES: &str = "dynamic/vehicles/";
pub(crate) const VEHICLE_DETAIL: &str = "dynamic/vehicles/detail/";

// Bytes::clone shares immutable storage, including across a traffic-only import.
pub(crate) type Media = BTreeMap<String, Bytes>;
type Result<T> = std::result::Result<T, ApiError>;

#[derive(Serialize, Deserialize, PartialEq)]
pub struct PackageManifest {
    format: String,
    version: u32,
    name: String,
    roads: usize,
    plans: usize,
    active: usize,
    pub scene: bool,
    tiles: usize,
    aerial: bool,
    images: usize,
    vehicles: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    vehicle_details: usize,
    opendrive: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn describe(doc: &RoadProject, media: &Media, opendrive: bool) -> PackageManifest {
    let count = |ext: &str| {
        media
            .keys()
            .filter(|s| s.starts_with("static/scene/") && s.ends_with(ext))
            .count()
    };
    let vehicle_details = media
        .keys()
        .filter(|k| k.starts_with(VEHICLE_DETAIL))
        .count();
    PackageManifest {
        format: "movara-project".into(),
        version: if vehicle_details > 0 { 2 } else { 1 },
        name: doc.layout().name.clone(),
        roads: doc.layout().roads.len(),
        plans: doc.traffic_plans().plans.len(),
        active: doc.traffic_plans().active,
        scene: media.contains_key(SCENE),
        tiles: count(".glb"),
        aerial: media.contains_key(AERIAL),
        images: count(".webp"),
        vehicles: media.keys().filter(|k| k.starts_with(VEHICLES)).count() - vehicle_details,
        vehicle_details,
        opendrive,
    }
}

fn empty_traffic() -> Result<PlanHistory> {
    // The ordinary default plan automatically spawns actors.
    let mut history = PlanHistory::default();
    let blank = TrafficPlan {
        cars: 0,
        pedestrians: Some(0),
        cyclists: Some(0),
        ..Default::default()
    };
    history
        .reconcile_current(TrafficPlanSet {
            active: 0,
            plans: vec![blank],
        })
        .map_err(ApiError::invalid)?;
    Ok(history)
}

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
    read_bytes(file, size)
}

fn read_bytes(reader: impl Read, size: u64) -> Result<Bytes> {
    if size == 0 || size > MAX_FILE {
        return Err(ApiError::invalid("Empty or oversized package entry"));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    reader
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(ApiError::invalid)?;
    if bytes.len() as u64 != size {
        return Err(ApiError::invalid("Invalid package entry size"));
    }
    Ok(bytes.into())
}

pub(crate) fn vehicle(name: &str) -> bool {
    name.strip_suffix(".glb").is_some_and(|stem| {
        !stem.is_empty()
            && stem.len() <= 80
            && stem.bytes().all(|c| c.is_ascii_alphanumeric())
            && movara_core::VehicleModel::deserialize(serde_json::Value::String(stem.to_owned()))
                .is_ok()
    })
}

fn model_json(data: &[u8]) -> Result<&[u8]> {
    let err = || ApiError::invalid("Invalid GLB in project package");
    let field = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
    if data.len() < 20
        || &data[..4] != b"glTF"
        || field(4) != 2
        || field(8) != data.len()
        || &data[16..20] != b"JSON"
    {
        return Err(err());
    }
    data.get(20..)
        .and_then(|s| s.get(..field(12)))
        .ok_or_else(err)
}

fn valid_tile(name: &str, aerial: bool) -> bool {
    let stem = if aerial {
        name.strip_prefix("aerial")
            .and_then(|s| s.strip_suffix(".webp"))
    } else {
        name.strip_suffix(".glb").filter(|s| !s.is_empty())
    };
    name.len() <= 128
        && stem.is_some_and(|s| {
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

#[derive(Deserialize)]
struct Tile {
    file: String,
}
#[derive(Deserialize)]
struct Ortho {
    file: String,
    tiles: Vec<Tile>,
}
#[derive(Deserialize, Default)]
struct Extras {
    #[serde(default, rename = "movaraTiles")]
    tiles: Vec<Tile>,
}
#[derive(Deserialize)]
struct Scene {
    extras: Option<Extras>,
}
#[derive(Deserialize)]
struct Glb {
    #[serde(default)]
    scene: usize,
    scenes: Vec<Scene>,
}

pub(crate) fn references(path: &str, bytes: &[u8]) -> Result<Vec<String>> {
    let files = if path == AERIAL {
        let map: Ortho = serde_json::from_slice(bytes).map_err(ApiError::invalid)?;
        std::iter::once(map.file)
            .chain(map.tiles.into_iter().map(|t| t.file))
            .collect::<Vec<_>>()
    } else {
        let doc: Glb = serde_json::from_slice(model_json(bytes)?).map_err(ApiError::invalid)?;
        doc.scenes
            .into_iter()
            .nth(doc.scene)
            .ok_or_else(|| ApiError::invalid("Missing GLB scene"))?
            .extras
            .unwrap_or_default()
            .tiles
            .into_iter()
            .map(|t| t.file)
            .collect()
    };
    if files.len() > MAX_ENTRIES
        || files.iter().any(|s| !valid_tile(s, path == AERIAL))
        || files.iter().collect::<BTreeSet<_>>().len() != files.len()
    {
        return Err(ApiError::invalid("Invalid scene tile reference"));
    }
    Ok(files)
}

pub(crate) fn asset_key(path: &str) -> bool {
    matches!(path, SCENE | AERIAL)
        || path
            .strip_prefix("static/scene/")
            .is_some_and(|s| valid_tile(s, false) || valid_tile(s, true))
        || path.strip_prefix(VEHICLES).is_some_and(vehicle)
        || path.strip_prefix(VEHICLE_DETAIL).is_some_and(vehicle)
}

fn check_media(media: &Media) -> Result<()> {
    let mut expected = BTreeSet::new();
    for root in [SCENE, AERIAL] {
        if let Some(bytes) = media.get(root) {
            for file in references(root, bytes)? {
                expected.insert(format!("static/scene/{file}"));
            }
        }
    }
    for (path, data) in media {
        if let Some(file) = path.strip_prefix(VEHICLE_DETAIL)
            && !media.contains_key(&format!("{VEHICLES}{file}"))
        {
            return Err(ApiError::invalid(
                "A close-up vehicle needs its standard model",
            ));
        }
        if !asset_key(path) || (path.starts_with("static/scene/") && !expected.remove(path)) {
            return Err(ApiError::invalid("Unexpected asset in package"));
        }
        if path.ends_with(".glb") {
            model_json(data)?;
        } else if path.ends_with(".webp")
            && (!data.starts_with(b"RIFF") || data.get(8..12) != Some(b"WEBP"))
        {
            return Err(ApiError::invalid("Invalid aerial image"));
        }
    }
    if let Some(path) = expected.first() {
        return Err(ApiError::invalid(format!("Missing package asset: {path}")));
    }
    Ok(())
}

fn encode(mut doc: RoadProject, media: Media) -> Result<(Vec<u8>, PackageManifest)> {
    check_media(&media)?;
    // OpenDRIVE is a convenience copy. A blank project or layouts outside that
    // exchange profile must still be shareable without discarding editor data.
    let xml = doc.export_xodr().ok().map(|v| v.xml);
    let manifest = describe(&doc, &media, xml.is_some());
    let history = std::mem::replace(doc.traffic_history_mut(), empty_traffic()?);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut remaining = MAX_TOTAL;
    let mut count = 0usize;
    let mut put = |name: &str, bytes: &[u8]| -> Result<()> {
        let n = bytes.len() as u64;
        count += 1;
        if n == 0
            || n > MAX_FILE
            || n > remaining
            || count > MAX_ENTRIES
            || (name == MANIFEST && n > 64 * 1024)
        {
            return Err(ApiError::invalid("Project exceeds package size limits"));
        }
        remaining -= n;
        // First entry uncompressed for a local, bounded preview before upload.
        let options = if name == MANIFEST || name.ends_with(".webp") {
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
        } else {
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(3))
        };
        zip.start_file(name, options).map_err(ApiError::internal)?;
        zip.write_all(bytes).map_err(ApiError::internal)?;
        Ok(())
    };
    put(
        MANIFEST,
        &serde_json::to_vec(&manifest).map_err(ApiError::internal)?,
    )?;
    put(ROAD, &serde_json::to_vec(&doc).map_err(ApiError::internal)?)?;
    put(
        TRAFFIC,
        &serde_json::to_vec(&history).map_err(ApiError::internal)?,
    )?;
    if let Some(xml) = xml {
        put(XODR, xml.as_bytes())?;
    }
    for (key, data) in media {
        put(&key, &data)?;
    }
    let data = zip.finish().map_err(ApiError::internal)?.into_inner();
    if data.len() as u64 > MAX_ZIP {
        return Err(ApiError::invalid("Compressed package too large"));
    }
    Ok((data, manifest))
}

fn decode(data: Bytes) -> Result<(Box<RoadProject>, Media)> {
    let invalid = || ApiError::invalid("Invalid Movara package");
    if data.len() as u64 > MAX_ZIP {
        return Err(invalid());
    }
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(ApiError::invalid)?;
    if zip.len() > MAX_ENTRIES
        || zip.has_duplicate_names()
        || zip.has_overlapping_files().map_err(ApiError::invalid)?
    {
        return Err(invalid());
    }
    zip.validate_header_consistency()
        .map_err(ApiError::invalid)?;
    let mut remaining = MAX_TOTAL;
    let mut files = Media::new();
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(ApiError::invalid)?;
        let key = file.name().map_err(ApiError::invalid)?.into_owned();
        let n = file.size();
        if !file.is_file()
            || file.is_symlink()
            || file.encrypted()
            || n > remaining
            || !matches!(
                file.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
            || !(matches!(key.as_str(), MANIFEST | ROAD | TRAFFIC | XODR) || asset_key(&key))
            || (i == 0
                && (key != MANIFEST
                    || file.compression() != CompressionMethod::Stored
                    || n > 64 * 1024))
        {
            return Err(invalid());
        }
        remaining -= n;
        // Read to EOF, including the CRC check, with a hard output bound.
        if files.insert(key, read_bytes(file, n)?).is_some() {
            return Err(invalid());
        }
    }
    let manifest: PackageManifest =
        serde_json::from_slice(&files.remove(MANIFEST).ok_or_else(invalid)?)
            .map_err(ApiError::invalid)?;
    let mut doc: Box<RoadProject> =
        serde_json::from_slice(&files.remove(ROAD).ok_or_else(invalid)?)
            .map_err(ApiError::invalid)?;
    *doc.traffic_history_mut() =
        serde_json::from_slice(&files.remove(TRAFFIC).ok_or_else(invalid)?)
            .map_err(ApiError::invalid)?;
    let xodr = files.remove(XODR).is_some();
    if manifest != describe(&doc, &files, xodr) {
        return Err(invalid());
    }
    check_media(&files)?;
    Ok((doc, files))
}

#[derive(Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    #[default]
    All,
    Static,
    Traffic,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    #[serde(default)]
    part: Part,
    target: Option<Uuid>,
    revision: Option<u64>,
}

async fn import(host: &Host, choice: Import, data: Bytes) -> Result<ProjectInfo> {
    let target = if let Some(id) = choice.target {
        if choice.part != Part::Traffic {
            return Err(ApiError::invalid("Targets apply to traffic imports only"));
        }
        let project = host.project(id).await?;
        let doc = {
            let guard = project.read().await;
            if Some(guard.info.revision) != choice.revision {
                return Err(ApiError::conflict("Target revision changed"));
            }
            guard.source().clone()
        };
        Some((doc, host.mount(id).await))
    } else {
        None
    };
    let library = host.assets.clone();
    let (project, media) = tokio::task::spawn_blocking(move || -> Result<_> {
        let (mut doc, mut media) = decode(data)?;
        match choice.part {
            Part::Static => {
                *doc.traffic_history_mut() = empty_traffic()?;
                media.retain(|k, _| k.starts_with("static/"));
            }
            Part::Traffic => {
                media.retain(|k, _| k.starts_with("dynamic/"));
                if let Some((mut base, mounted)) = target {
                    if !doc.same_network(&base) {
                        return Err(ApiError::invalid(
                            "The selected road network does not match this package",
                        ));
                    }
                    let assets = match mounted {
                        Some(m) => m.snapshot()?,
                        None => library.project_media(&base.layout().name)?,
                    };
                    media.extend(assets.into_iter().filter(|(p, _)| p.starts_with("static/")));
                    std::mem::swap(doc.traffic_history_mut(), base.traffic_history_mut());
                    *doc = base;
                }
            }
            Part::All => {}
        }
        let project = Project::load(Source::Project(doc))?;
        if let Some(map) = &project.map {
            movara_runtime::traffic::validate_network(map, project.traffic().traffic_plans())?;
        }
        Ok((project, media))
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
            encode(doc, media)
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

pub(crate) fn routes() -> Router<Host> {
    Router::new()
        .route("/api/projects/{id}/export/package", get(export))
        .route("/api/assets/packages/{id}/{*path}", get(asset))
        .route(
            "/api/projects/import/package",
            post(
                |State(host): State<Host>, Query(choice): Query<Import>, data: Bytes| async move {
                    import(&host, choice, data).await.map(Json)
                },
            )
            .layer(DefaultBodyLimit::max(MAX_ZIP as usize)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mode;
    use serde_json::json;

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
