//! `movara-server` library exposing the isomorphic wire protocol and TCP server runtime.

pub mod protocol;
pub mod server;

pub use protocol::{ClientMessage, ClientRole, MAX_FRAME_BYTES, PROTOCOL_VERSION, ServerMessage};
pub use server::{RunningServer, ScenarioConfig, ServerConfig};
