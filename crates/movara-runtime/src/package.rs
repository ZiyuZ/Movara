//! Portable Movara archives. Entries are only addressable by validated package keys.
use crate::{
    Error,
    project::{Project, Source},
    traffic,
};
use bytes::Bytes;
use movara_scene::{PlanHistory, RoadProject, TrafficPlan, TrafficPlanSet};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
};
use uuid::Uuid;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MIB: u64 = 1 << 20;
pub const MAX_ZIP: u64 = 256 * MIB;
pub const MAX_FILE: u64 = 128 * MIB;
const MAX_TOTAL: u64 = 512 * MIB;
const MAX_ENTRIES: usize = 8192;
const MANIFEST: &str = "manifest.json";
const ROAD: &str = "static/project.movara.json";
const XODR: &str = "static/network.xodr";
const TRAFFIC: &str = "dynamic/traffic.json";
pub const SCENE: &str = "static/scene.glb";
pub const AERIAL: &str = "static/scene.ortho.json";
pub const VEHICLES: &str = "dynamic/vehicles/";
pub const VEHICLE_DETAIL: &str = "dynamic/vehicles/detail/";

// Bytes::clone shares immutable storage, including across a traffic-only import.
pub type Media = BTreeMap<String, Bytes>;
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, PartialEq)]
pub struct PackageManifest {
    format: String,
    pub version: u32,
    name: String,
    roads: usize,
    plans: usize,
    active: usize,
    pub scene: bool,
    pub tiles: usize,
    aerial: bool,
    pub images: usize,
    pub vehicles: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub vehicle_details: usize,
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

pub fn empty_traffic() -> Result<PlanHistory> {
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
        .map_err(Error::invalid)?;
    Ok(history)
}

pub fn read_bytes(reader: impl Read, size: u64) -> Result<Bytes> {
    if size == 0 || size > MAX_FILE {
        return Err(Error::invalid("Empty or oversized package entry"));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    reader
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(Error::invalid)?;
    if bytes.len() as u64 != size {
        return Err(Error::invalid("Invalid package entry size"));
    }
    Ok(bytes.into())
}

pub fn vehicle(name: &str) -> bool {
    name.strip_suffix(".glb").is_some_and(|stem| {
        !stem.is_empty()
            && stem.len() <= 80
            && stem.bytes().all(|c| c.is_ascii_alphanumeric())
            && movara_core::VehicleModel::deserialize(serde_json::Value::String(stem.to_owned()))
                .is_ok()
    })
}

fn model_json(data: &[u8]) -> Result<&[u8]> {
    let err = || Error::invalid("Invalid GLB in project package");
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

pub fn references(path: &str, bytes: &[u8]) -> Result<Vec<String>> {
    let files = if path == AERIAL {
        let map: Ortho = serde_json::from_slice(bytes).map_err(Error::invalid)?;
        std::iter::once(map.file)
            .chain(map.tiles.into_iter().map(|t| t.file))
            .collect::<Vec<_>>()
    } else {
        let doc: Glb = serde_json::from_slice(model_json(bytes)?).map_err(Error::invalid)?;
        doc.scenes
            .into_iter()
            .nth(doc.scene)
            .ok_or_else(|| Error::invalid("Missing GLB scene"))?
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
        return Err(Error::invalid("Invalid scene tile reference"));
    }
    Ok(files)
}

pub fn asset_key(path: &str) -> bool {
    matches!(path, SCENE | AERIAL)
        || path
            .strip_prefix("static/scene/")
            .is_some_and(|s| valid_tile(s, false) || valid_tile(s, true))
        || path.strip_prefix(VEHICLES).is_some_and(vehicle)
        || path.strip_prefix(VEHICLE_DETAIL).is_some_and(vehicle)
}

pub fn check_media(media: &Media) -> Result<()> {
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
            return Err(Error::invalid(
                "A close-up vehicle needs its standard model",
            ));
        }
        if !asset_key(path) || (path.starts_with("static/scene/") && !expected.remove(path)) {
            return Err(Error::invalid("Unexpected asset in package"));
        }
        if path.ends_with(".glb") {
            model_json(data)?;
        } else if path.ends_with(".webp")
            && (!data.starts_with(b"RIFF") || data.get(8..12) != Some(b"WEBP"))
        {
            return Err(Error::invalid("Invalid aerial image"));
        }
    }
    if let Some(path) = expected.first() {
        return Err(Error::invalid(format!("Missing package asset: {path}")));
    }
    Ok(())
}

pub fn encode(mut doc: RoadProject, media: Media) -> Result<(Vec<u8>, PackageManifest)> {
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
            return Err(Error::invalid("Project exceeds package size limits"));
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
        zip.start_file(name, options).map_err(Error::internal)?;
        zip.write_all(bytes).map_err(Error::internal)?;
        Ok(())
    };
    put(
        MANIFEST,
        &serde_json::to_vec(&manifest).map_err(Error::internal)?,
    )?;
    put(ROAD, &serde_json::to_vec(&doc).map_err(Error::internal)?)?;
    put(
        TRAFFIC,
        &serde_json::to_vec(&history).map_err(Error::internal)?,
    )?;
    if let Some(xml) = xml {
        put(XODR, xml.as_bytes())?;
    }
    for (key, data) in media {
        put(&key, &data)?;
    }
    let data = zip.finish().map_err(Error::internal)?.into_inner();
    if data.len() as u64 > MAX_ZIP {
        return Err(Error::invalid("Compressed package too large"));
    }
    Ok((data, manifest))
}

pub fn decode(data: Bytes) -> Result<(Box<RoadProject>, Media)> {
    let invalid = || Error::invalid("Invalid Movara package");
    if data.len() as u64 > MAX_ZIP {
        return Err(invalid());
    }
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(Error::invalid)?;
    if zip.len() > MAX_ENTRIES
        || zip.has_duplicate_names()
        || zip.has_overlapping_files().map_err(Error::invalid)?
    {
        return Err(invalid());
    }
    zip.validate_header_consistency().map_err(Error::invalid)?;
    let mut remaining = MAX_TOTAL;
    let mut files = Media::new();
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(Error::invalid)?;
        let key = file.name().map_err(Error::invalid)?.into_owned();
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
            .map_err(Error::invalid)?;
    let mut doc: Box<RoadProject> =
        serde_json::from_slice(&files.remove(ROAD).ok_or_else(invalid)?).map_err(Error::invalid)?;
    *doc.traffic_history_mut() =
        serde_json::from_slice(&files.remove(TRAFFIC).ok_or_else(invalid)?)
            .map_err(Error::invalid)?;
    let xodr = files.remove(XODR).is_some();
    if manifest != describe(&doc, &files, xodr) {
        return Err(invalid());
    }
    check_media(&files)?;
    Ok((doc, files))
}

#[derive(Default, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    #[default]
    All,
    Static,
    Traffic,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    #[serde(default)]
    pub part: Part,
    pub target: Option<Uuid>,
    pub revision: Option<u64>,
}

impl Import {
    pub fn target_document(&self, project: &Project) -> Result<RoadProject> {
        if self.part != Part::Traffic {
            return Err(Error::invalid("Targets apply to traffic imports only"));
        }
        if Some(project.info.revision) != self.revision {
            return Err(Error::conflict("Target revision changed"));
        }
        Ok(project.source().clone())
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportStage {
    Check,
    Build,
    Traffic,
}

pub fn open(
    data: Bytes,
    part: Part,
    target: Option<(RoadProject, Media)>,
    progress: impl Fn(ImportStage),
) -> Result<(Project, Media)> {
    progress(ImportStage::Check);
    let (mut doc, mut media) = decode(data)?;
    match part {
        Part::Static => {
            *doc.traffic_history_mut() = empty_traffic()?;
            media.retain(|k, _| k.starts_with("static/"));
        }
        Part::Traffic => {
            media.retain(|k, _| k.starts_with("dynamic/"));
            if let Some((mut base, assets)) = target {
                if !doc.same_network(&base) {
                    return Err(Error::invalid(
                        "The selected road network does not match this package",
                    ));
                }
                media.extend(assets.into_iter().filter(|(p, _)| p.starts_with("static/")));
                std::mem::swap(doc.traffic_history_mut(), base.traffic_history_mut());
                *doc = base;
            }
        }
        Part::All => {}
    }
    progress(ImportStage::Build);
    let project = Project::load(Source::Project(doc))?;
    progress(ImportStage::Traffic);
    if let Some(map) = &project.map {
        traffic::validate_network(map, project.traffic().traffic_plans())?;
    }
    Ok((project, media))
}
