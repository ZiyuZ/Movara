//! Road and lane constructors used by project edits.
mod fit;

use crate::compile::construction::{WIDTH, straight_road};
use crate::model::AuthoredRoad;

use crate::invalid;
pub use fit::{FitReport, curved_road};
pub(in crate::project) use fit::{extend_road, fit_extension, fit_road, prepend_road};
use movara_core::{CoreError, PlanGeometry, PlanGeometryKind};
use serde::Deserialize;
