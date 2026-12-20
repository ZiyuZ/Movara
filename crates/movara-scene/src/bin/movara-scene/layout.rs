//! Commands for standalone parametric projects.
use super::{Result, check_path, write_bytes};
use movara_scene::SceneBuild;
use movara_scene::{ProjectAction, RoadProject};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

// Two standalone output files can share a project ID and revision but differ in content.
fn base_token(project: &RoadProject) -> Result<String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, project)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn report(project: &RoadProject, build: &SceneBuild) -> Result<Value> {
    let resolved = build.resolved(project)?;
    let network = build.network.as_ref();
    let roads = &project.layout().roads;
    let joins = network
        .map(movara_core::RoadNetwork::lane_joins)
        .transpose()?
        .unwrap_or_default();
    let discontinuities: Vec<_> = joins
        .iter()
        .filter(|j| {
            j.gap_m > 0.01
                || j.heading_delta_rad.abs() > 0.001
                || j.pitch_delta_rad.abs() > 0.001
                || j.roll_delta_rad.abs() > 0.001
        })
        .collect();
    Ok(json!({
        "version":RoadProject::FORMAT_VERSION,
        "project_id":project.base().project_id,
        "revision":project.base().revision,
        "base":base_token(project)?,
        "cloned_from":project.cloned_from(),
        "can_undo":project.can_undo(),
        "can_redo":project.can_redo(),
        "roads":roads.len(),
        "connectors":resolved.roads.iter().filter(|r|r.junction_id.is_some()).count(),
        "junctions":resolved.junctions.len(),
        "temporary_layers":roads.iter().filter(|r|r.temporary_lanes.is_some()).count(),
        "direct_junctions":resolved.junctions.iter().filter(|j|j.direct).count(),
        "lane_links":resolved.junctions.iter().flat_map(|j|&j.connections).map(|c|c.lane_links.len()).sum::<usize>(),
        "lane_joins":joins.len(),
        "discontinuities":discontinuities,
        "bank_profiles":roads.iter().map(|r|r.bank_angles.len()).sum::<usize>(),
        "object_outlines":roads.iter().flat_map(|r|&r.objects).map(|o|o.outlines.len()).sum::<usize>(),
        "object_references":roads.iter().map(|r|r.infrastructure.references.len()).sum::<usize>(),
        "road_structures":roads.iter().map(|r|r.infrastructure.structures.len()).sum::<usize>(),
        "surface_files":roads.iter().map(|r|r.infrastructure.surfaces.len()).sum::<usize>() + project.layout().junctions.iter().map(|j|j.context.surfaces.len()).sum::<usize>(),
        "object_repeats":roads.iter().flat_map(|r|&r.objects).map(|o|o.details.repeats.len()).sum::<usize>(),
        "railroad_switches":roads.iter().filter_map(|r|r.railroad.as_ref()).map(|r|r.switches.len()).sum::<usize>(),
        "rail_stations":resolved.context.stations.len(),
        "source_only":project.source_only(),
        "import_warnings":project.import_warnings(),
        "coordinate_offset":resolved.context.offset,
        "signal_controllers":resolved.context.controllers.len(),
        "virtual_junctions":resolved.junctions.iter().filter(|j|j.context.span.is_some()).count(),
        "cross_paths":resolved.junctions.iter().map(|j|j.context.paths.len()).sum::<usize>(),
        "source_fit":project.source_fit(),
        "network_compiled":network.is_some(),
        "driving_lanes":network.map_or(0,|n|n.driving_lanes.len()),
        "sidewalks":network.map_or(0,|n|n.view.sidewalks.len()),
        "sidewalk_links":network.map_or(0,|n|n.sidewalk_links.len()),
        "crosswalks":network.map_or(0,|n|n.view.crosswalks.len()),
    }))
}

fn save(path: &Path, project: &RoadProject, result: &mut Value) -> Result<()> {
    check_path(path)?;
    let bytes = serde_json::to_vec(project)?;
    if serde_json::from_slice::<RoadProject>(&bytes)? != *project {
        return Err("Project round-trip mismatch".into());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_bytes(path, &bytes)?;
    result["output"] = json!(path);
    Ok(())
}

pub(super) fn create(path: &Path, project: RoadProject) -> Result<Value> {
    let mut result = report(&project, &project.build()?)?;
    save(path, &project, &mut result)?;
    Ok(result)
}

pub(super) fn run(
    mut project: RoadProject,
    command: &str,
    output: Option<&Path>,
    expected: Option<&str>,
    base: Option<&str>,
) -> Result<Value> {
    if let Some(base) = base
        && base_token(&project)? != base
    {
        return Err("Project base mismatch. Read the current revision and retry.".into());
    }
    match command {
        "export-xodr" => {
            let dest = output.ok_or("Expected --output")?;
            if dest.extension().is_none_or(|ext| ext != "xodr") {
                return Err("Expected a new .xodr file".into());
            }
            let result = project.export_xodr()?;
            write_bytes(dest, result.xml.as_bytes())?;
            Ok(
                json!({"output":dest,"base":base_token(&project)?,"profile":"OpenDRIVE 1.9 static","warnings":result.warnings}),
            )
        }
        "inspect" => {
            project.compile()?;
            Ok(json!({"project":project,"base":base_token(&project)?}))
        }
        "evaluate-signs" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Query {
                weather: String,
                #[serde(default)]
                calendar: movara_core::network::SignCalendar,
                #[serde(default)]
                elapsed_s: f64,
            }
            let query: Query = serde_json::from_reader(io::stdin().lock())?;
            if !query.elapsed_s.is_finite() || query.elapsed_s < 0. {
                return Err("Expected nonnegative elapsed_s".into());
            }
            let env = movara_core::EnvironmentState::from_presets(&query.weather, "Noon")?;
            let net = project.compile()?.ok_or("No road network")?;
            query.calendar.validate(&net)?;
            let signals=net.view.signals.iter().filter(|s|s.sign.is_some()||s.conditional.is_some()).map(|s|{
                let rule=|bike|s.effective_sign(&env,&query.calendar,query.elapsed_s,bike);
                let needs_window=s.conditional.is_some_and(|c| c.timed) && !query.calendar.windows.contains_key(&s.id);
                json!({"id":s.id,"car":rule(false),"bicycle":rule(true),"needs_window":needs_window,"conditional":s.conditional})
            }).collect::<Vec<_>>();
            Ok(
                json!({"base":base_token(&project)?,"signals":signals,"elapsed_s":query.elapsed_s,"weather":query.weather}),
            )
        }
        "validate-roadworks" => {
            let build = project.build()?;
            let layout = build.resolved(&project)?;
            if !layout.roads.iter().any(|r| r.temporary_lanes.is_some()) {
                return Err("No temporary lane layer".into());
            }
            let active = layout.with_temporary_lanes()?;
            let net = movara_core::RoadNetwork::from_layout(&active, 2.5)?;
            Ok(
                json!({"base":base_token(&project)?,"driving_lanes":net.driving_lanes.len(),"sidewalks":net.view.sidewalks.len(),"lane_joins":net.lane_joins()?.len(),"lane_sections":active.roads.iter().map(|r|r.lane_sections.len()).sum::<usize>()}),
            )
        }
        "validate" => report(&project, &project.build()?),
        "review-lanes" => {
            let edits = serde_json::from_reader(io::stdin().lock())?;
            Ok(
                json!({"base":base_token(&project)?,"reviews":project.review_lanes(project.base(),edits)?}),
            )
        }
        "topology" => {
            Ok(json!({"base":base_token(&project)?,"topology":project.build()?.topology}))
        }
        "motor-path" => {
            let [from, to]: [movara_scene::LaneLocation; 2] =
                serde_json::from_reader(io::stdin().lock())?;
            let build = project.build()?;
            let path = build.motor_path(&from, &to)?;
            Ok(json!({"base":base_token(&project)?,"path":path}))
        }
        "clone" => create(output.ok_or("Expected --output")?, project.clone_project()),
        "apply" | "undo" | "redo" => {
            let mut digest = Sha256::new();
            serde_json::to_writer(&mut digest, &(&project, command))?;
            let action = match command {
                "undo" => ProjectAction::Undo,
                "redo" => ProjectAction::Redo,
                _ => {
                    let edits: Value = serde_json::from_reader(io::stdin().lock())?;
                    serde_json::to_writer(&mut digest, &edits)?;
                    ProjectAction::Apply(serde_json::from_value(edits)?)
                }
            };
            let build = project.transact_build(project.base(), action)?;
            serde_json::to_writer(&mut digest, &project)?;
            let token = format!("{:x}", digest.finalize());
            if expected.is_some_and(|s| s != token) {
                return Err(
                    "Preview mismatch. Check the source and edits, then preview again.".into(),
                );
            }
            let mut result = report(&project, &build)?;
            result["turn_adjustments"] = json!(build.turn_adjustments);
            result["preview"] = json!(token);
            if let Some(dest) = output {
                save(dest, &project, &mut result)?;
            } else {
                result["project"] = json!(project);
            }
            Ok(result)
        }
        _ => Err(format!("Unsupported command for a parametric road project: {command}").into()),
    }
}
