//! Source adapters and portable Movara road data. No rendering or simulation loop.
mod boundary;
mod compile;
mod exchange;
pub mod model;
mod project;
pub use compile::construction::straight_road;
pub use model::{
    ApproachControl, ApproachLayout, ApproachSign, AuthoredLane, AuthoredRoad, AuthoredSection,
    JunctionControl, JunctionGeometry, MovementCurve, MovementRule, ProjectLayout, RoadSpan,
};

pub use boundary::{BoundaryInterval, BoundaryKey, BoundaryRole};
pub use compile::profile::vertical_profile;
pub use compile::ramp::{RampGuide, ramp_guide};
pub use compile::{
    ImportedMovement, WidthSeam, can_intersect_import, imported_movements, road_station,
    source_station, width_seams,
};
pub use exchange::XodrExport;
pub use project::traffic::{
    DriverSettings, PlanHistory, PlannedFlow, TrafficPlan, TrafficPlanSet, WeatherPreset,
};
pub use project::{
    AccessMovement, AccessPreview, ArmBinding, FitReport, LaneInterval, LaneLocation, LanePort,
    LaneReview, LayoutEdit, MovementBinding, ProfileGuide, ProjectAction, ProjectRevision,
    RoadObjectSettings, RoadProject, RoadSettings, RuleProposal, RuleStatus, SceneBuild,
    SceneTopology, SignalBinding, SignalSettings, TaperProfile, TaperReview, TurnAdjustment,
    curved_road, initial_controls,
};

use movara_core::{CoreError, RoadNetwork, parse_xodr_file};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[derive(Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    network: String,
}

fn invalid(reason: impl ToString) -> CoreError {
    CoreError::MapValidation {
        reason: reason.to_string(),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, CoreError> {
    fs::read(path).map_err(|e| invalid(format!("{}: {e}", path.display())))
}

fn decode(bytes: &[u8]) -> Result<RoadNetwork, CoreError> {
    let network: RoadNetwork = serde_json::from_slice(bytes).map_err(invalid)?;
    let n = network.driving_lanes.len();
    if n == 0
        || network
            .entry_lanes
            .iter()
            .chain(&network.exit_lanes)
            .any(|&i| i >= n)
    {
        return Err(invalid("invalid network boundaries"));
    }
    network.validate_sidewalks()?;
    for surface in &network.view.road_surfaces {
        if surface.key.lane_id == 0
            || surface.inner_boundary.len() < 2
            || surface.inner_boundary.len() != surface.outer_boundary.len()
        {
            return Err(invalid(format!("invalid road surface {:?}", surface.key)));
        }
    }
    for mark in &network.view.road_markings {
        if mark.length <= 0.0
            || mark.spec.s_offset < 0.0
            || mark.spec.width < 0.0
            || mark.stations.len() < 2
            || mark.stations.len() != mark.polyline.len()
            || mark.stations.windows(2).any(|p| p[0] > p[1])
            || (mark.stations[mark.stations.len() - 1] - mark.stations[0] - mark.length).abs()
                > 1e-6
            || mark
                .spec
                .lines
                .iter()
                .any(|line| line.width < 0.0 || line.length < 0.0 || line.space < 0.0)
        {
            return Err(invalid(format!("invalid road marking {:?}", mark.key)));
        }
    }
    for (i, lane) in network.driving_lanes.iter().enumerate() {
        lane.validate_geometry()?;
        lane.validate_speeds()?;
        network.sample_lane_geometry(i, 0.)?;
        network.sample_lane_geometry(i, lane.length)?;
        if lane.index != i
            || lane.polyline.len() < 2
            || lane.widths.len() != lane.polyline.len()
            || lane
                .predecessors
                .iter()
                .chain(&lane.successors)
                .chain(&lane.left_adjacent_lane)
                .chain(&lane.right_adjacent_lane)
                .any(|&j| j >= n)
        {
            return Err(invalid(format!(
                "invalid geometry or references for lane {i}"
            )));
        }
    }
    Ok(network)
}

/// Read a source map or the semantic portion of a compiled package.
pub fn load_network(path: &Path) -> Result<RoadNetwork, CoreError> {
    load_network_revision(path).map(|(_, network)| network)
}

/// Source revision and compiled geometry. Standalone imports start at revision zero.
pub fn load_network_revision(path: &Path) -> Result<(u64, RoadNetwork), CoreError> {
    match path.extension().and_then(|s| s.to_str()) {
        Some("xodr") => Ok((0, RoadNetwork::from_xodr(&parse_xodr_file(path)?, 2.5)?)),
        Some("json") if path.to_string_lossy().ends_with(".movara.json") => {
            let project: RoadProject = serde_json::from_slice(&read(path)?).map_err(invalid)?;
            project
                .compile()?
                .map(|network| (project.base().revision, network))
                .ok_or_else(|| invalid("The project contains no roads"))
        }
        Some("scene") if path.to_string_lossy().ends_with(".movara.scene") => {
            let manifest: Manifest = serde_json::from_slice(&read(path)?).map_err(invalid)?;
            if manifest.format != "movara.scene" || manifest.version != 1 {
                return Err(invalid("unsupported Movara scene version"));
            }
            let key = manifest.network;
            if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("invalid network digest"));
            }
            let bytes = read(&path.with_file_name(format!("{key}.json")))?;
            if format!("{:x}", Sha256::digest(&bytes)) != key {
                return Err(invalid("network checksum mismatch"));
            }
            Ok((0, decode(&bytes)?))
        }
        _ => Err(invalid(format!(
            "unsupported map source: {}",
            path.display()
        ))),
    }
}

/// Compile one source into an immutable network blob. Publish the manifest last.
pub fn compile_network(source: &Path, directory: &Path) -> Result<String, CoreError> {
    let net = load_network(source)?;
    let bytes = serde_json::to_vec(&net).map_err(invalid)?;
    if decode(&bytes)? != net {
        return Err(invalid("network round-trip mismatch"));
    }
    let key = format!("{:x}", Sha256::digest(&bytes));
    fs::create_dir_all(directory).map_err(invalid)?;
    let path = directory.join(format!("{key}.json"));
    if !path.exists() || read(&path)? != bytes {
        let temp = directory.join(format!(".{key}.{}.tmp", std::process::id()));
        fs::write(&temp, &bytes).map_err(invalid)?;
        fs::rename(temp, path).map_err(invalid)?;
    }
    Ok(key)
}

#[cfg(test)]
#[test]
fn package_round_trip_rejects_a_corrupted_payload() {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/maps/HarborAvenue.movara.json");
    let dir = std::env::temp_dir().join(format!("movara-{}", uuid::Uuid::new_v4()));
    let key = compile_network(&source, &dir).unwrap();
    let manifest = dir.join("map.movara.scene");
    fs::write(
        &manifest,
        serde_json::json!({"format":"movara.scene","version":1,"network":key}).to_string(),
    )
    .unwrap();
    assert_eq!(
        load_network(&manifest).unwrap(),
        load_network(&source).unwrap()
    );
    fs::write(dir.join(format!("{key}.json")), b"{}").unwrap();
    assert!(
        load_network(&manifest)
            .unwrap_err()
            .to_string()
            .contains("checksum")
    );
    fs::remove_dir_all(dir).unwrap();
}
