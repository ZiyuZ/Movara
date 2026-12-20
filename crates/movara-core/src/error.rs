//! Strong-typed error definitions for `movara-core`.
//!
//! All boundary inputs must fail fast with a concrete [`CoreError`].
//! Never silently clamp, substitute defaults, or swallow errors.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::entity::EntityId;

/// Error returned by `movara-core` boundary operations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CoreError {
    /// Fixed time step `dt` is non-positive or non-finite.
    InvalidDt { dt: f64 },
    /// A numeric input is `NaN` or infinite.
    NonFiniteValue { field: String, value: f64 },
    /// Configuration or model parameter violates domain invariants.
    InvalidParameter { field: String, reason: String },
    /// Control input exceeds the entity's declared capability bounds.
    ControlOutOfRange {
        entity_id: EntityId,
        field: String,
        value: f64,
        min: f64,
        max: f64,
    },
    /// Requested command or state change is not allowed in the current state.
    InvalidStateTransition {
        entity_id: Option<EntityId>,
        reason: String,
    },
    /// Road network configuration is invalid.
    MapValidation { reason: String },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDt { dt } => write!(f, "invalid dt: {dt} (must be finite and > 0)"),
            Self::NonFiniteValue { field, value } => {
                write!(f, "non-finite value for `{field}`: {value}")
            }
            Self::InvalidParameter { field, reason } => {
                write!(f, "invalid parameter `{field}`: {reason}")
            }
            Self::ControlOutOfRange {
                entity_id,
                field,
                value,
                min,
                max,
            } => write!(
                f,
                "control `{field}` for entity {} is out of range: {value} not in [{min}, {max}]",
                entity_id.0
            ),
            Self::InvalidStateTransition { entity_id, reason } => match entity_id {
                Some(id) => write!(f, "invalid state transition for entity {}: {reason}", id.0),
                None => write!(f, "invalid state transition: {reason}"),
            },
            Self::MapValidation { reason } => write!(f, "map validation failed: {reason}"),
        }
    }
}

impl std::error::Error for CoreError {}

/// Ensure a floating-point value is finite, otherwise return [`CoreError::NonFiniteValue`].
pub fn ensure_finite(field: &str, value: f64) -> Result<f64, CoreError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CoreError::NonFiniteValue {
            field: field.to_owned(),
            value,
        })
    }
}
