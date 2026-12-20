//! Commit authoring state only after the complete candidate has compiled.
use super::*;
use movara_core::LaneKey;
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq)]
pub struct RoadSpan {
    pub road: String,
    pub first_section: usize,
    pub start: f64,
    pub end: f64,
    /// A generated corner belongs to its first road at one endpoint.
    pub bend: bool,
    pub(crate) reversed: bool,
    pub(crate) approaches: [Option<movara_core::road_layout::ApproachKey>; 2],
    // (compiled, authored) driving lane counts at a narrowed curb.
    pub(crate) curbs: [Option<(i32, i32)>; 2],
}

/// Derived changes to existing turn rules in one accepted cross-section edit.
/// These reference source roads, never compiler-generated lane indices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TurnAdjustment {
    RightTurnRestriction {
        junction: String,
        previous: MovementRule,
        current: MovementRule,
    },
    RestrictionRemapped {
        junction: String,
        previous: MovementRule,
        current: MovementRule,
    },
    AutomaticConnection {
        junction: String,
        link: MovementRule,
    },
}

impl RoadSpan {
    pub(crate) fn straight(road: String, start: f64, end: f64) -> Self {
        Self {
            road,
            first_section: 0,
            start,
            end,
            bend: false,
            reversed: false,
            approaches: [None, None],
            curbs: [None; 2],
        }
    }
    /// A corner shares the owner's endpoint and curb identities. The other
    /// end of that owner may touch a junction, which the corner never does.
    pub(crate) fn corner(&self, reversed: bool) -> Self {
        let station = if reversed { self.start } else { self.end };
        Self {
            road: self.road.clone(),
            first_section: self.first_section,
            start: station,
            end: station,
            bend: true,
            reversed,
            curbs: self.curbs,
            approaches: [None, None],
        }
    }

    pub fn station(&self, local: f64) -> f64 {
        if self.bend {
            self.start
        } else {
            self.start + local
        }
    }
    pub(super) fn origin(&self, key: &LaneKey, mark: bool) -> LaneKey {
        let mut id = if self.reversed {
            -key.lane_id
        } else {
            key.lane_id
        };
        if let Some((active, original)) = self.curbs[usize::from(id > 0)] {
            // The sidewalk and the curb marking belong to different lanes.
            let rank = active + i32::from(!mark);
            if id.unsigned_abs() == rank as u32 {
                id = id.signum() * (original + i32::from(!mark));
            }
        }
        LaneKey {
            opposite: key.opposite,
            road_id: self.road.clone(),
            section_index: self.first_section + key.section_index,
            lane_id: id,
        }
    }
}

/// Immutable derivatives of one project revision. Unmodified imported
/// layouts share the authored layout. Generated pieces record exact stations.
pub struct SceneBuild {
    pub base: ProjectRevision,
    resolved: Option<RoadLayout>,
    pub spans: BTreeMap<String, RoadSpan>,
    pub turn_adjustments: Vec<TurnAdjustment>,
    pub topology: SceneTopology,
    pub network: Option<RoadNetwork>,
}
impl SceneBuild {
    /// Pick the source lane for a compiled surface or a traffic participant.
    pub fn source_lane(&self, key: &LaneKey) -> LaneKey {
        self.spans
            .get(&key.road_id)
            .map_or_else(|| key.clone(), |s| s.origin(key, false))
    }

    /// An outer marking follows its original curb across a narrowing.
    pub fn source_marking(&self, key: &LaneKey) -> LaneKey {
        self.spans
            .get(&key.road_id)
            .map_or_else(|| key.clone(), |s| s.origin(key, true))
    }
    fn new(
        base: ProjectRevision,
        source: &RoadLayout,
        resolved: Cow<'_, RoadLayout>,
        spans: BTreeMap<String, RoadSpan>,
        network: Option<RoadNetwork>,
    ) -> Result<Self, CoreError> {
        let topology = SceneTopology::new(source, &resolved, &spans, network.as_ref())?;
        let resolved = match resolved {
            Cow::Owned(r) => Some(r),
            Cow::Borrowed(_) => None,
        };
        Ok(Self {
            topology,
            base,
            resolved,
            spans,
            turn_adjustments: Vec::new(),
            network,
        })
    }
    pub fn resolved<'a>(&'a self, source: &'a RoadProject) -> Result<&'a RoadLayout, CoreError> {
        if source.base() != self.base {
            return Err(invalid("Build and project revisions differ"));
        }
        Ok(self.resolved.as_ref().unwrap_or(source.layout()))
    }
}

impl RoadProject {
    /// Empty drafts can be saved, but have no network to run.
    pub fn compile(&self) -> Result<Option<RoadNetwork>, CoreError> {
        Ok(self.build()?.network)
    }

    pub fn build(&self) -> Result<SceneBuild, CoreError> {
        self.validate_metadata()?;
        corridor::validate(&self.layout)?;
        let mut spans = BTreeMap::new();
        let resolved = crate::compile::resolve_with_spans(
            &self.layout,
            &self.controls,
            &self.junction_ids,
            &mut spans,
        )?;
        for id in self.controls.keys() {
            if !resolved.junctions.iter().any(|j| &j.id == id) {
                return Err(invalid(format!("Unknown junction {id}")));
            }
        }
        let network = compile_layout(&self.layout, &resolved)?;
        SceneBuild::new(self.base(), &self.layout, resolved, spans, network)
    }

    /// Compile a private candidate before advancing either history stack.
    pub fn transact(
        &mut self,
        base: ProjectRevision,
        action: ProjectAction,
    ) -> Result<Option<RoadNetwork>, CoreError> {
        Ok(self.transact_build(base, action)?.network)
    }

    pub fn transact_build(
        &mut self,
        base: ProjectRevision,
        action: ProjectAction,
    ) -> Result<SceneBuild, CoreError> {
        if base != self.base() {
            return Err(invalid(format!(
                "Expected project {} revision {}, got {} revision {}",
                self.project_id, self.revision, base.project_id, base.revision
            )));
        }
        self.validate_metadata()?;
        let revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("Project revision overflow"))?;
        let (edits, restore_ids) = match &action {
            ProjectAction::Apply(edits) => (edits.as_slice(), None),
            ProjectAction::Undo => self
                .history
                .undo
                .last()
                .ok_or_else(|| invalid("Nothing to undo"))?
                .parts(),
            ProjectAction::Redo => self
                .history
                .redo
                .last()
                .ok_or_else(|| invalid("Nothing to redo"))?
                .parts(),
        };
        if edits.is_empty() {
            return Err(invalid("Expected at least one edit"));
        }
        let mut junction_ids = self.junction_ids.clone();
        if junction_ids.is_empty() && restore_ids.is_none() {
            junction_ids.refresh(&self.layout, false)?;
        }
        let mut layout = self.layout.clone();
        let mut controls = self.controls.clone();
        let mut inverse = Vec::with_capacity(edits.len());
        for (i, edit) in edits.iter().enumerate() {
            // Only reshaping moves a shared endpoint. Extensions, deletions and
            // exact geometry records in the history have their own semantics.
            let linked = road_edit::linked_endpoints(edit, &layout)?;
            edit.apply(&mut layout, &mut controls, &mut inverse, &mut junction_ids)
                .map_err(|e| invalid(format!("edit {i}: {e}")))?;
            for neighbor in linked {
                neighbor.apply(&mut layout, &mut controls, &mut inverse, &mut junction_ids)?;
            }
        }
        if matches!(action, ProjectAction::Apply(_)) {
            roundabout::clear_seams(&mut layout, &mut inverse)?;
        }
        corridor::prune(&mut layout, &mut inverse);
        corridor::validate(&layout)?;
        if let Some(saved) = restore_ids {
            junction_ids.restore(saved);
        } else if layout.roads != self.layout.roads
            || layout.divided_roads != self.layout.divided_roads
        {
            junction_ids.refresh(&layout, false)?;
        }
        // Only the final cross sections of a batch define its approaches.
        // Undo and redo already carry the exact previous movement settings.
        let adjustments = if matches!(action, ProjectAction::Apply(_))
            && edits.iter().any(LayoutEdit::changes_lane_count)
        {
            road_edit::reconcile_turns(self, &layout, &mut controls, &mut inverse, &junction_ids)?
        } else {
            Vec::new()
        };
        if layout == self.layout && controls == self.controls {
            return Err(invalid("Batch leaves the project unchanged"));
        }
        // Removing a crossing also removes its override. Restore both on undo.
        let mut spans = BTreeMap::new();
        let resolved =
            crate::compile::resolve_with_spans(&layout, &controls, &junction_ids, &mut spans)?;
        if !controls.is_empty() {
            let mut stale = Vec::new();
            for id in controls.keys() {
                if !resolved.junctions.iter().any(|j| &j.id == id) {
                    if !self.controls.contains_key(id)
                        || edits.iter().any(|e| {
                            matches!(e,
                                LayoutEdit::JunctionControl { id: k, .. }
                                | LayoutEdit::JunctionApproaches{id:k,..}
                                | LayoutEdit::JunctionGeometry { id: k, .. }
                                | LayoutEdit::JunctionMovements {id:k,..}
                                | LayoutEdit::JunctionTurns { id: k, .. } if k == id
                            )
                        })
                    {
                        return Err(invalid(format!("Unknown junction {id}")));
                    }
                    stale.push(id.clone());
                }
            }
            for id in stale {
                let previous = controls.remove(&id).unwrap();
                if previous.control.is_some() {
                    inverse.push(LayoutEdit::JunctionControl {
                        id: id.clone(),
                        control: previous.control,
                    });
                }
                if !previous.approaches.is_empty() {
                    inverse.push(LayoutEdit::JunctionApproaches {
                        id: id.clone(),
                        approaches: previous.approaches,
                    });
                }
                if previous.geometry.is_some() {
                    inverse.push(LayoutEdit::JunctionGeometry {
                        id: id.clone(),
                        geometry: previous.geometry,
                    });
                }
                if !previous.links.is_empty() {
                    inverse.push(LayoutEdit::JunctionMovements {
                        id: id.clone(),
                        links: previous.links,
                    });
                }
                if !previous.prohibited.is_empty() {
                    inverse.push(LayoutEdit::JunctionTurns {
                        id,
                        prohibited: previous.prohibited,
                    });
                }
            }
        }
        let network = compile_layout(&layout, &resolved)?;
        let mut build = SceneBuild::new(
            ProjectRevision {
                project_id: self.project_id,
                revision,
            },
            &layout,
            resolved,
            spans,
            network,
        )?;
        build.turn_adjustments = adjustments;
        inverse.reverse();
        let inverse = if self.junction_ids == junction_ids {
            HistoryEntry::Edits(inverse)
        } else {
            HistoryEntry::Tracked {
                edits: inverse,
                junction_ids: self.junction_ids.inverse(&junction_ids),
            }
        };
        match action {
            ProjectAction::Apply(_) => {
                self.history.undo.push(inverse);
                self.history.redo.clear();
            }
            ProjectAction::Undo => {
                self.history.undo.pop();
                self.history.redo.push(inverse);
            }
            ProjectAction::Redo => {
                self.history.redo.pop();
                self.history.undo.push(inverse);
            }
        }
        self.junction_ids = junction_ids;
        self.layout = layout;
        self.controls = controls;
        self.revision = revision;
        Ok(build)
    }
}

fn compile_layout(
    layout: &RoadLayout,
    resolved: &RoadLayout,
) -> Result<Option<RoadNetwork>, CoreError> {
    if layout.roads.is_empty() && layout.junctions.is_empty() {
        return Ok(None);
    }

    let network = RoadNetwork::from_layout(resolved, 2.5)?;
    if layout.roads.iter().any(|r| r.auto_junctions) {
        crate::compile::check_explicit(layout, resolved, &network)?;
    }
    Ok(Some(network))
}
