//! `movara-server` library exposing the isomorphic wire protocol and TCP server runtime.

pub mod protocol;
mod scenario;
pub mod server;

pub use protocol::{ClientMessage, ClientRole, MAX_FRAME_BYTES, PROTOCOL_VERSION, ServerMessage};
pub use scenario::ScenarioConfig;
pub use server::{RunningServer, ServerConfig};
