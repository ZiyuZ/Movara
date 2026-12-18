//! Source adapters and portable Movara road data. No rendering or simulation loop.
mod boundary;
pub use boundary::{BoundaryInterval, BoundaryKey, BoundaryRole};
mod changes;
mod exchange;
pub use exchange::OpenDriveExport;
mod project;
pub use project::ramp::{RampGuide, ramp_guide};
pub use project::traffic::{
    DriverSettings, GeneratorSettings, PlanEnvironment, PlannedFlow, TrafficPlan, TrafficPlans,
    WeatherPreset,
};
pub use project::{
    AccessMovement, AccessPreview, ApproachControl, ApproachLayout, ApproachSign, ArmBinding,
    JunctionControl, JunctionGeometry, LaneInterval, LaneLocation, LanePort, LaneReview,
    LayoutEdit, MovementBinding, ProfileGuide, ProjectAction, ProjectRevision, RoadObjectSettings,
    RoadProject, RoadSettings, RoadSpan, RuleProposal, RuleStatus, SceneBuild, SceneTopology,
    SignalBinding, SignalSettings, StreetLink, TurnAdjustment, import_controls,
};
mod road_project;
pub use road_project::profile::vertical_profile;
mod sight;
mod taper_check;
pub use changes::draft_changes;
pub use road_project::{
    FitReport, ImportedMovement, WidthSeam, can_intersect_import, compile_road_project,
    curved_street, edit_draft, imported_movements, junction_options, road_station, source_station,
    straight_street, street_station, width_seams,
};
pub use sight::sight_line;
pub use taper_check::TaperCheck;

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
    for surface in &network.road_surfaces {
        if surface.key.lane_id == 0
            || surface.inner_boundary.len() < 2
            || surface.inner_boundary.len() != surface.outer_boundary.len()
        {
            return Err(invalid(format!("invalid road surface {:?}", surface.key)));
        }
    }
    for mark in &network.road_markings {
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
            || network
                .lane_conflicts(i)
                .iter()
                .any(|zone| zone.other_lane >= n)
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
    match path.extension().and_then(|s| s.to_str()) {
        Some("xodr") => RoadNetwork::from_opendrive(&parse_xodr_file(path)?, 2.5),
        Some("json") if path.to_string_lossy().ends_with(".movara.json") => {
            compile_road_project(std::str::from_utf8(&read(path)?).map_err(invalid)?)
        }
        Some("movara") => {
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
            decode(&bytes)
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
mod tests {
    use super::*;
    use movara_core::{OpenWorldTraffic, TrafficFlowConfig, TrafficModelPreset};

    fn package_directory() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "movara-scene-{}-{:?}-{}",
            std::process::id(),
            std::thread::current().id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn saved_project_and_trial_share_the_same_network() {
        let dir = package_directory();
        let path = dir.join("angled.movara.json");
        let data = r#"{"version":1,"roads":[{"id":4,"start":[-54.3,10],"end":[32,-21.4],"forward":3,"reverse":2}]}"#;
        fs::write(&path, data).unwrap();
        let key = compile_network(&path, &dir).unwrap();
        let bytes = read(&dir.join(format!("{key}.json"))).unwrap();
        assert_eq!(decode(&bytes).unwrap(), compile_road_project(data).unwrap());
        fs::remove_file(path).unwrap();
        fs::remove_file(dir.join(format!("{key}.json"))).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn compiled_town10_preserves_and_validates_walk_links_and_speeds() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
        let mut net = load_network(&source).unwrap();
        let bytes = serde_json::to_vec(&net).unwrap();
        assert_eq!(decode(&bytes).unwrap(), net);
        let first = net.sidewalk_links[0];
        net.sidewalk_links[0][0].path = net.sidewalks.len();
        assert!(decode(&serde_json::to_vec(&net).unwrap()).is_err());
        net.sidewalk_links[0] = first;
        net.driving_lanes[0].speed_changes = vec![(1., -1.)];
        assert!(decode(&serde_json::to_vec(&net).unwrap()).is_err());
    }

    #[test]
    fn compiled_network_preserves_traffic_decisions() {
        let dir = package_directory();
        let source = dir.join("test.xodr");
        fs::write(&source, r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="17" length="120" junction="-1">
        <type s="0" type="town"><speed max="12"/></type><type s="60" type="town"><speed max="8"/></type>
        <planView><geometry s="0" x="11.25" y="-10" hdg="0.47" length="120"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        <roadMark sOffset="3.2" type="broken solid" color="yellow" width="0.125" laneChange="increase"/></lane>
        <lane id="-2" type="sidewalk"><width sOffset="0" a="2" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes>
        </road></OpenDRIVE>"#).unwrap();
        let key = compile_network(&source, &dir).unwrap();
        let manifest = dir.join("scene.movara");
        fs::write(
            &manifest,
            serde_json::json!({"format":"movara.scene","version":1,"network":key}).to_string(),
        )
        .unwrap();
        let original = load_network(&source).unwrap();
        fs::remove_file(source).unwrap();
        let loaded = load_network(&manifest).unwrap();
        assert_eq!(loaded, original);
        assert_eq!(loaded.road_markings[0].spec.lane_change, "increase");
        let mut json = serde_json::to_value(&loaded).unwrap();
        assert_eq!(json["road_markings"][0]["kind"], "broken solid");
        json["road_markings"][0]["stations"] = serde_json::json!([]);
        assert!(decode(&serde_json::to_vec(&json).unwrap()).is_err());
        json.as_object_mut().unwrap().remove("road_markings");
        json.as_object_mut().unwrap().remove("road_surfaces");
        // Surface geometry participates in walking. Keep the unmodified
        // source network for the behavioral round trip below.
        let mut stripped = original.clone();
        stripped.road_markings.clear();
        stripped.road_surfaces.clear();
        assert_eq!(
            decode(&serde_json::to_vec(&json).unwrap()).unwrap(),
            stripped
        );
        fs::remove_file(manifest).unwrap();
        fs::remove_file(dir.join(format!("{key}.json"))).unwrap();
        fs::remove_dir(dir).unwrap();
        for traffic_model in [
            TrafficModelPreset::IdmStandard,
            TrafficModelPreset::Krauss,
            TrafficModelPreset::Gipps,
            TrafficModelPreset::CarlaTm,
            TrafficModelPreset::MovaraNative,
        ] {
            let config = TrafficFlowConfig {
                traffic_model,
                target_vehicle_count: 6,
                ..Default::default()
            };
            let mut baseline = OpenWorldTraffic::new(original.clone(), config, 2026).unwrap();
            let mut package = OpenWorldTraffic::new(loaded.clone(), config, 2026).unwrap();
            assert!(!baseline.pedestrians().is_empty());
            assert_eq!(package.network().sidewalk_widths, vec![2.0]);
            for tick in 1..=500 {
                baseline.step(0.02).unwrap();
                package.step(0.02).unwrap();
                assert_eq!(baseline.pedestrians(), package.pedestrians());
                assert_eq!(
                    baseline.vehicles(),
                    package.vehicles(),
                    "{traffic_model:?} tick {tick}"
                );
            }
        }
    }

    #[test]
    fn portable_network_is_lossless_and_rejects_damaged_packages() {
        let dir = package_directory();
        let source = dir.join("test.xodr");
        fs::write(&source,r#"<OpenDRIVE><header revMajor="1" revMinor="8" name="test"/>
<road id="1" length="80" junction="-1">
<planView><geometry s="0" x="1.123456789" y="3" hdg="0.1234" length="80"><line/></geometry></planView>
<lanes><laneSection s="0"><right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes></road></OpenDRIVE>"#).unwrap();
        let original = load_network(&source).unwrap();
        let key = compile_network(&source, &dir).unwrap();
        let manifest = dir.join("scene.movara");
        let write = |version, hash: &str| {
            fs::write(
                &manifest,
                serde_json::json!({"format":"movara.scene","version":version,"network":hash})
                    .to_string(),
            )
            .unwrap()
        };
        fs::remove_file(source).unwrap();
        write(1, &key);
        assert_eq!(load_network(&manifest).unwrap(), original);
        write(2, &key);
        assert!(load_network(&manifest).is_err());
        write(1, "../other");
        assert!(load_network(&manifest).is_err());
        write(1, &key);
        let blob = dir.join(format!("{key}.json"));
        fs::write(&blob, b"{}").unwrap();
        assert!(
            load_network(&manifest)
                .unwrap_err()
                .to_string()
                .contains("checksum")
        );
        fs::remove_file(blob).unwrap();
        fs::remove_file(manifest).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

#[cfg(test)]
#[test]
fn town10_has_one_object_per_sign_and_seven_lane_bindings() {
    use movara_core::TrafficSign;
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let net = load_network(&source).unwrap();
    assert_eq!(net.name, "Town10HD_Opt");
    assert!(!net.road_surfaces.is_empty() && !net.road_markings.is_empty());
    use movara_core::road_layout::PavementKind::*;
    for (kind, count) in [
        (StopLine, 21),
        (StopText, 3),
        (ArrowLeft, 4),
        (ArrowRight, 8),
    ] {
        assert_eq!(
            net.pavement_marks.iter().filter(|m| m.kind == kind).count(),
            count
        );
    }
    let mut counts = [0; 2];
    let mut bindings = [0; 2];
    for signal in &net.signals {
        let kind = match signal.sign {
            Some(TrafficSign::Stop) => 0,
            Some(TrafficSign::Yield) => 1,
            _ => continue,
        };
        counts[kind] += 1;
        for reference in &signal.references {
            for &index in &reference.lane_indices {
                assert_eq!(net.driving_lanes[index].key.road_id, reference.road_id);
                bindings[kind] += 1;
            }
        }
    }
    assert_eq!(counts, [3, 1]);
    assert_eq!(bindings, [6, 1]);
    assert_eq!(decode(&serde_json::to_vec(&net).unwrap()).unwrap(), net);
}

#[cfg(test)]
#[test]
fn display_names_do_not_change_compiled_marks_or_light_bindings() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let mut parsed = parse_xodr_file(&source).unwrap();
    let mut before = RoadNetwork::from_opendrive(&parsed, 2.5).unwrap();
    for road in &mut parsed.layout.roads {
        for object in &mut road.objects {
            object.name = "Unrelated".into();
        }
        for signal in &mut road.signals {
            signal.name = "Pedestrian warning beacon".into();
        }
    }
    let after = RoadNetwork::from_opendrive(&parsed, 2.5).unwrap();
    for mark in &mut before.pavement_marks {
        mark.name = "Unrelated".into();
    }
    for signal in &mut before.signals {
        signal.name = "Pedestrian warning beacon".into();
    }
    assert!(before == after, "source labels changed network semantics");
}
