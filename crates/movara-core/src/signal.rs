//! Deterministic two-phase traffic signal controller for the standard intersection.

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, ensure_finite};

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

/// Timing configuration for the cyclic signal controller (seconds).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SignalTimingConfig {
    pub green_duration: f64,
    pub yellow_duration: f64,
    pub all_red_duration: f64,
}

impl Default for SignalTimingConfig {
    fn default() -> Self {
        Self {
            green_duration: 15.0,
            yellow_duration: 3.0,
            all_red_duration: 2.0,
        }
    }
}

/// Snapshot of signal colors at the current tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalSnapshot {
    pub north_south: SignalColor,
    pub east_west: SignalColor,
}

/// Deterministic signal controller supporting automatic cycle and explicit overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalController {
    timing: SignalTimingConfig,
    elapsed_in_cycle: f64,
    override_ns: Option<SignalColor>,
    override_ew: Option<SignalColor>,
}

impl SignalController {
    /// Validate timing parameters (`> 0` and finite, `all_red >= 0` and finite) and create controller.
    pub fn new(timing: SignalTimingConfig) -> Result<Self, CoreError> {
        for (field, value, allows_zero) in [
            ("green_duration", timing.green_duration, false),
            ("yellow_duration", timing.yellow_duration, false),
            ("all_red_duration", timing.all_red_duration, true),
        ] {
            ensure_finite(field, value)?;
            if value < 0.0 || (!allows_zero && value == 0.0) {
                return Err(CoreError::InvalidParameter {
                    field: field.to_owned(),
                    reason: if allows_zero {
                        "must be >= 0"
                    } else {
                        "must be > 0"
                    }
                    .to_owned(),
                });
            }
        }
        ensure_finite(
            "signal_cycle_duration",
            2.0 * (timing.green_duration + timing.yellow_duration + timing.all_red_duration),
        )?;
        Ok(Self {
            timing,
            elapsed_in_cycle: 0.0,
            override_ns: None,
            override_ew: None,
        })
    }

    /// Advance signal clock by `dt` seconds and return `(previous_snapshot, current_snapshot)`.
    pub fn advance(&mut self, dt: f64) -> Result<(SignalSnapshot, SignalSnapshot), CoreError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(CoreError::InvalidDt { dt });
        }
        let previous = self.snapshot();
        let cycle = 2.0
            * (self.timing.green_duration
                + self.timing.yellow_duration
                + self.timing.all_red_duration);
        let advance = dt % cycle;
        let remaining = cycle - self.elapsed_in_cycle;
        self.elapsed_in_cycle = if advance >= remaining {
            advance - remaining
        } else {
            (self.elapsed_in_cycle + advance) % cycle
        };
        Ok((previous, self.snapshot()))
    }

    /// Set or clear an explicit color override for one signal group.
    pub fn set_override(&mut self, group: SignalGroup, color: Option<SignalColor>) {
        match group {
            SignalGroup::NorthSouth => self.override_ns = color,
            SignalGroup::EastWest => self.override_ew = color,
        }
    }

    /// Read current effective signal colors.
    pub fn snapshot(&self) -> SignalSnapshot {
        let green = self.timing.green_duration;
        let yellow_end = green + self.timing.yellow_duration;
        let half = yellow_end + self.timing.all_red_duration;
        let elapsed = self.elapsed_in_cycle;
        let color = |start| {
            if elapsed < start {
                SignalColor::Red
            } else if elapsed < start + green {
                SignalColor::Green
            } else if elapsed < start + yellow_end {
                SignalColor::Yellow
            } else {
                SignalColor::Red
            }
        };
        SignalSnapshot {
            north_south: self.override_ns.unwrap_or_else(|| color(0.0)),
            east_west: self.override_ew.unwrap_or_else(|| color(half)),
        }
    }

    /// Read effective color for a specific group.
    pub fn color(&self, group: SignalGroup) -> SignalColor {
        let snap = self.snapshot();
        match group {
            SignalGroup::NorthSouth => snap.north_south,
            SignalGroup::EastWest => snap.east_west,
        }
    }
}
