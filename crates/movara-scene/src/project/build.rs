//! Commit authoring state only after the complete candidate has compiled.
use super::*;
use movara_core::LaneKey;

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

/// Immutable derivatives of one project revision. Generated pieces record exact stations.
pub struct SceneBuild {
    pub base: ProjectRevision,
    resolved: movara_core::RoadLayout,
    pub spans: BTreeMap<String, RoadSpan>,
    pub turn_adjustments: Vec<TurnAdjustment>,
    pub topology: SceneTopology,
    pub junction_indices: BTreeMap<String, u64>,
    pub junction_space: BTreeMap<u64, crate::JunctionSpace>,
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
        source: &ProjectLayout,
        controls: &BTreeMap<String, JunctionSettings>,
        static_objects: &[movara_core::StaticObject],
        resolved: movara_core::RoadLayout,
        spans: BTreeMap<String, RoadSpan>,
        network: Option<RoadNetwork>,
    ) -> Result<Self, CoreError> {
        let mut network = network;
        if let Some(net) = &mut network {
            net.static_objects.extend_from_slice(static_objects);
            crate::compile::guardrails::build(source, &resolved, &spans, net);
        }
        let topology = SceneTopology::new(source, &resolved, &spans, network.as_ref())?;
        let (junction_indices, junction_space) = if let Some(net) = &mut network {
            // The editor addresses an authored string ID; the view uses compiled numeric IDs.
            let by_road: BTreeMap<_, _> = resolved
                .roads
                .iter()
                .filter_map(|r| Some((&r.id, r.junction_id.as_ref()?)))
                .collect();
            let indices: BTreeMap<_, _> = net
                .view
                .road_surfaces
                .iter()
                .filter_map(|s| Some(((*by_road.get(&s.key.road_id)?).to_string(), s.junction_id?)))
                .collect();
            let enabled = controls
                .iter()
                .filter(|(_, s)| s.geometry.and_then(|g| g.corner_plantings) == Some(true))
                .filter_map(|(id, _)| indices.get(id).copied())
                .collect();
            let space = crate::compile::space::build(&mut net.view, &enabled);
            (indices, space)
        } else {
            Default::default()
        };
        Ok(Self {
            junction_indices,
            junction_space,
            topology,
            base,
            resolved,
            spans,
            turn_adjustments: Vec::new(),
            network,
        })
    }
    pub fn resolved(&self, source: &RoadProject) -> Result<&movara_core::RoadLayout, CoreError> {
        if source.base() != self.base {
            return Err(invalid("Build and project revisions differ"));
        }
        Ok(&self.resolved)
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
        SceneBuild::new(
            self.base(),
            &self.layout,
            &self.controls,
            &self.static_objects,
            resolved,
            spans,
            network,
        )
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
        let (edits, restore) = match &action {
            ProjectAction::Apply(edits) => (edits.as_slice(), None),
            ProjectAction::Undo => (
                &[][..],
                Some(
                    self.history
                        .undo
                        .last()
                        .ok_or_else(|| invalid("Nothing to undo"))?,
                ),
            ),
            ProjectAction::Redo => (
                &[][..],
                Some(
                    self.history
                        .redo
                        .last()
                        .ok_or_else(|| invalid("Nothing to redo"))?,
                ),
            ),
        };
        if edits.is_empty() && restore.is_none_or(|entry| entry.edits.is_empty()) {
            return Err(invalid("Expected at least one edit"));
        }
        let restore_ids = restore.and_then(|entry| entry.junction_ids.as_ref());
        let mut junction_ids = self.junction_ids.clone();
        if junction_ids.is_empty() && restore_ids.is_none() {
            junction_ids.refresh(&self.layout, false)?;
        }
        let mut layout = self.layout.clone();
        let mut controls = self.controls.clone();
        let mut inverse = Inverse::default();
        if let Some(entry) = restore {
            for op in &entry.edits {
                op.apply(&mut layout, &mut controls, &mut inverse, &mut junction_ids)?;
            }
        }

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
                                | LayoutEdit::JunctionCurves{id:k,..}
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
                if !previous.curves.is_empty() {
                    inverse.push(LayoutEdit::JunctionCurves {
                        id: id.clone(),
                        curves: previous.curves,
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
            &controls,
            &self.static_objects,
            resolved,
            spans,
            network,
        )?;
        build.turn_adjustments = adjustments;
        let inverse = inverse.finish(&self.junction_ids, &junction_ids);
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
    layout: &ProjectLayout,
    resolved: &movara_core::RoadLayout,
) -> Result<Option<RoadNetwork>, CoreError> {
    if layout.roads.is_empty() && layout.junctions.is_empty() {
        return Ok(None);
    }

    let mut network = RoadNetwork::from_layout(resolved, 2.5)?;
    network.view.plaza_walks.clone_from(&layout.plaza_walks);
    if layout.roads.iter().any(|r| r.auto_junctions) {
        crate::compile::check_explicit(layout, resolved, &network)?;
    }
    Ok(Some(network))
}
