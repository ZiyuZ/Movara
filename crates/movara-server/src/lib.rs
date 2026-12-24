//! Shared HTTP and WebSocket simulation host.
mod assets;
pub use assets::AssetManifest;
mod http;
mod project;
mod roads;
pub use roads::{RoadEdits, RoadHistory, RoadUpdate};
pub mod protocol;
mod runtime;
mod scenario;
mod study;
pub use study::{TrialRequest, TrialResult};
mod traffic;
pub mod workspace;
mod ws;
pub use traffic::{
    HistoryRequest, RoutePreviewRequest, RoutePreviewResponse, TrafficLaneOption,
    TrafficPlansState, TrafficWrite,
};

pub use http::{ApiError, HealthResponse, Host, ResetRequest, SessionRequest};
pub use project::{ProjectInfo, Source};
pub use protocol::{ClientMessage, ClientRole, Mode, PROTOCOL_VERSION};
pub use scenario::ScenarioConfig;
