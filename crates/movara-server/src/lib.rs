//! Shared HTTP and WebSocket simulation host.
mod assets;
mod folders;
mod http;
mod package;
mod roads;
mod runtime;
mod study;
mod traffic;
pub mod workspace;
mod ws;

pub use assets::AssetManifest;
pub use folders::resolve_project_path;
pub use http::{ApiError, Host};
use movara_runtime::{project, scenario};
pub use movara_runtime::{
    project::{ProjectInfo, Source},
    protocol::{
        self, ClientMessage, ClientRole, HealthResponse, Mode, PROTOCOL_VERSION, ResetRequest,
        SessionRequest,
    },
    roads::{RoadEdits, RoadHistory, RoadUpdate},
    scenario::ScenarioConfig,
    study::{TrialRequest, TrialResult},
    traffic::{
        HistoryRequest, RoutePreviewRequest, RoutePreviewResponse, TrafficLaneOption,
        TrafficPlansState, TrafficVersion, TrafficWrite,
    },
};
pub use package::PackageManifest;
