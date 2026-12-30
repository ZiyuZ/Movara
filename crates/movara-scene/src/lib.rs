//! Source adapters and portable Movara road data. No rendering or simulation loop.
mod boundary;
mod compile;
mod endpoints;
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
pub use compile::space::JunctionSpace;
pub use compile::{
    ImportedMovement, WidthSeam, can_intersect_import, imported_movements, road_station,
    source_station, width_seams,
};
pub use exchange::XodrExport;
pub use project::traffic::{
    DriveCue, DriveGuide, DriverSettings, GuideAction, PlanHistory, PlannedFlow, TrafficPlan,
    TrafficPlanSet, WeatherPreset,
};
pub use project::{
    AccessMovement, AccessPreview, ArmBinding, CameraShot, FitReport, LaneInterval, LaneLocation,
    LanePort, LaneReview, LayoutEdit, MovementBinding, ProfileGuide, ProjectAction,
    ProjectRevision, RoadObjectSettings, RoadProject, RoadSettings, RuleProposal, RuleStatus,
    SceneBuild, SceneTopology, SignalBinding, SignalSettings, TaperProfile, TaperReview,
    TurnAdjustment, Viewpoint, curved_road, initial_controls,
};

use movara_core::{CoreError, RoadNetwork, parse_xodr_file};
use std::{fs, path::Path};

/// Per side on ordinary editable axes. Biking lanes and sidewalks are additional.
const MAX_DRIVING_LANES: usize = 8;

fn invalid(reason: impl ToString) -> CoreError {
    CoreError::MapValidation {
        reason: reason.to_string(),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, CoreError> {
    fs::read(path).map_err(|e| invalid(format!("{}: {e}", path.display())))
}

/// Read and compile a source map (.xodr or .movara.json).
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
        _ => Err(invalid(format!(
            "unsupported map source: {}",
            path.display()
        ))),
    }
}
