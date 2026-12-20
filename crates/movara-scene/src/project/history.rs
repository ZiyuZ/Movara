//! Exact inverse records stay private to the project transaction.
use super::*;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum HistoryOp {
    Edit {
        command: LayoutEdit,
    },
    DividedRoads {
        groups: Vec<crate::model::DividedRoad>,
    },
    BoundaryMarks {
        road: String,
        lane: i32,
        marks: Vec<movara_core::road_layout::RoadMarkSpec>,
    },
    // Preserve cubic coefficients exactly through repeated undo and redo.
    RoadElevations {
        id: String,
        elevations: Vec<movara_core::road_layout::CubicPoly>,
    },
    // History stores the exact primitive so undo never has to refit an arc.
    RoadGeometry {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevations: Option<Vec<movara_core::road_layout::CubicPoly>>,
        id: String,
        geometries: Vec<movara_core::PlanGeometry>,
        #[serde(default)]
        points: Vec<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        radii: Vec<Option<f64>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tangents: Vec<Option<RoadTangent>>,
        auto_width: Option<f64>,
    },
    AddRoad {
        road: Box<AuthoredRoad>,
        /// Preserve the order used for compiled lane indices when restoring a road.
        index: Option<usize>,
    },
    /// Exact source junction replacement for reversible topology changes.
    JunctionRecord {
        id: String,
        index: usize,
        record: Option<Box<movara_core::road_layout::JunctionSpec>>,
    },
    /// Low-level record operation used by replacements, splits and history.
    RemoveRoad {
        id: String,
    },
}
impl From<LayoutEdit> for HistoryOp {
    fn from(command: LayoutEdit) -> Self {
        Self::Edit { command }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HistoryEntry {
    pub edits: Vec<HistoryOp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub junction_ids: Option<JunctionDelta>,
}

#[derive(Default)]
pub(super) struct Inverse(Vec<HistoryOp>);
impl Inverse {
    pub fn push(&mut self, op: impl Into<HistoryOp>) {
        self.0.push(op.into());
    }
    pub fn finish(mut self, before: &JunctionIds, after: &JunctionIds) -> HistoryEntry {
        self.0.reverse();
        HistoryEntry {
            edits: self.0,
            junction_ids: (before != after).then(|| before.inverse(after)),
        }
    }
}

impl HistoryOp {
    pub fn apply(
        &self,
        layout: &mut ProjectLayout,
        controls: &mut BTreeMap<String, JunctionSettings>,
        undo: &mut Inverse,
        junction_ids: &mut JunctionIds,
    ) -> Result<(), CoreError> {
        let index = |id: &str| {
            layout
                .roads
                .iter()
                .position(|r| r.id == id)
                .ok_or_else(|| invalid(format!("Unknown road {id}")))
        };

        match self.clone() {
            Self::Edit { command } => command.apply(layout, controls, undo, junction_ids)?,
            Self::BoundaryMarks { road, lane, marks } => {
                let at = index(&road)?;
                let (old, _) = paint::boundary(&mut layout.roads[at], lane)?;
                undo.push(Self::BoundaryMarks {
                    road,
                    lane,
                    marks: std::mem::replace(old, marks),
                });
            }
            Self::DividedRoads { groups } => undo.push(Self::DividedRoads {
                groups: std::mem::replace(&mut layout.divided_roads, groups),
            }),
            Self::RoadElevations { id, elevations } => {
                let at = index(&id)?;
                let road = &mut layout.roads[at];
                let previous = road.elevations.clone();
                crate::compile::profile::replace(road, elevations)?;
                undo.push(Self::RoadElevations {
                    id,
                    elevations: previous,
                });
            }
            Self::RoadGeometry {
                elevations,
                id,
                points,
                radii,
                tangents,
                geometries,
                auto_width,
            } => {
                let at = index(&id)?;
                let r = &mut layout.roads[at];
                if !r.auto_junctions {
                    return Err(invalid("Only drawn roads have editable geometry"));
                }
                let last = geometries
                    .last()
                    .ok_or_else(|| invalid("Missing road geometry"))?;
                let length = last.s + last.length;
                let previous_profile = r.elevations.clone();
                if let Some(saved) = elevations {
                    r.elevations = saved;
                } else if !r.elevations.is_empty() && length != r.length {
                    let mut controls = crate::vertical_profile(r);
                    for p in &mut controls {
                        p[0] *= length / r.length;
                    }
                    r.length = length;
                    crate::compile::profile::set(r, controls)?;
                }
                r.length = length;
                let old = std::mem::replace(&mut r.geometries, geometries);
                let previous = r.junction_crosswalk_width;
                let manual = section::manual_points(r);
                section::set_crossings(r, auto_width, &manual)?;
                undo.push(Self::RoadGeometry {
                    elevations: Some(previous_profile),
                    id,
                    geometries: old,
                    points: std::mem::replace(&mut r.control_points, points),
                    tangents: std::mem::replace(&mut r.tangents, tangents),
                    radii: std::mem::replace(&mut r.corner_radii, radii),
                    auto_width: previous,
                })
            }
            Self::AddRoad { road, index } => {
                let at = index.unwrap_or(layout.roads.len());
                if at > layout.roads.len() {
                    return Err(invalid(format!(
                        "Invalid insertion index {at} for road {}",
                        road.spec.id
                    )));
                }
                if layout.roads.iter().any(|other| other.id == road.id) {
                    return Err(invalid(format!("Duplicate road {}", road.id)));
                }
                let id = road.id.clone();
                layout.roads.insert(at, *road);
                undo.push(Self::RemoveRoad { id })
            }
            Self::JunctionRecord { id, index, record } => {
                if record.as_ref().is_some_and(|r| r.id != id) || index > layout.junctions.len() {
                    return Err(invalid("Invalid junction record"));
                }
                let existing = layout.junctions.iter().position(|j| j.id == id);
                if existing.is_some_and(|at| at != index) || existing.is_none() && record.is_none()
                {
                    return Err(invalid("Unexpected junction position"));
                }
                let previous = existing.map(|at| Box::new(layout.junctions.remove(at)));
                if let Some(j) = record {
                    layout.junctions.insert(index, *j);
                }
                undo.push(Self::JunctionRecord {
                    id,
                    index,
                    record: previous,
                });
            }
            Self::RemoveRoad { id } => {
                let at = index(&id)?;
                let road = Box::new(layout.roads.remove(at));
                undo.push(Self::AddRoad {
                    road,
                    index: Some(at),
                })
            }
        }
        Ok(())
    }
}
