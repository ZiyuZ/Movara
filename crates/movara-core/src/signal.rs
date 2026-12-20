//! Signal states shared by road networks and session snapshots.

use serde::{Deserialize, Serialize};

/// Signal phase group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SignalGroup {
    NorthSouth,
    EastWest,
}

/// Signal lamp color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SignalColor {
    Green,
    Yellow,
    Red,
}

/// Snapshot of signal colors at the current tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalSnapshot {
    pub north_south: SignalColor,
    pub east_west: SignalColor,
}
