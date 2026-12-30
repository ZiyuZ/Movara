//! Compile parametric roads, lane sections and junctions into network geometry.
pub(crate) mod bezier;
pub(crate) mod construction;
pub(crate) mod guardrails;
mod imported_widths;
mod path;
pub(crate) mod profile;
pub(crate) mod ramp;
mod roads;
pub(crate) mod roundabout;
pub(crate) mod section;
pub(crate) mod space;

use crate::model::{AuthoredLane, AuthoredRoad, ProjectLayout, RoadTangent};

pub(crate) use bezier::insert_smooth;
pub use imported_widths::{WidthSeam, width_seams};
pub(crate) use path::{editable_geometry, path_geometry};
pub use roads::{
    ImportedMovement, can_intersect_import, imported_movements, road_station, source_station,
};
pub(crate) use roads::{
    JunctionDelta, JunctionIds, check_explicit, resolve, resolve_with_spans, segment, validate_axis,
};

use super::invalid;
use crate::compile::construction::{WIDTH, lane, road_crossing};
use movara_core::CoreError;
use movara_core::road_layout::{CubicPoly, PlanGeometry, PlanGeometryKind};
