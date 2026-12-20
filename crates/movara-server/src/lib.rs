//! Shared HTTP and WebSocket simulation host.
mod http;
mod project;
pub mod protocol;
mod runtime;
mod scenario;
mod traffic;
mod ws;
pub use traffic::{
    HistoryRequest, RoutePreviewRequest, RoutePreviewResponse, TrafficLaneOption, TrafficPlansState,
};

pub use http::{ApiError, HealthResponse, Host, ResetRequest, SessionRequest};
pub use project::{ProjectInfo, Source};
pub use protocol::{ClientMessage, ClientRole, Mode, PROTOCOL_VERSION};
pub use scenario::ScenarioConfig;
