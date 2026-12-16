//! Compare access on the same compiled passages without changing the project.
use super::*;
use movara_core::LaneKey;

/// One existing turn, checked over its entire incoming, connecting and
/// outgoing lanes. An access restriction never removes a physical link.
#[derive(Debug, Serialize)]
pub struct AccessMovement {
    pub junction: String,
    pub from: LaneKey,
    pub to: LaneKey,
    /// Indices in the inspected build. Never persist these between revisions.
    pub path: Vec<usize>,
    pub before: bool,
    pub after: bool,
}

#[derive(Debug, Serialize)]
pub struct AccessPreview {
    /// Reapplying identical rules can be inspected but must not add a revision.
    pub modified: bool,
    /// Directed pieces of the edited source lanes and their access before/after.
    pub pieces: Vec<(usize, bool, bool)>,
    pub movements: Vec<AccessMovement>,
}

impl SceneBuild {
    /// Evaluate complete-lane access for one participant on a private revision.
    /// This checks permissions, independently of queues, signal phases or route choice.
    pub fn preview_lane_access(
        &self,
        project: &RoadProject,
        edits: Vec<LayoutEdit>,
        participant: &str,
    ) -> Result<AccessPreview, CoreError> {
        self.resolved(project)?;
        if edits.is_empty() || !movara_core::road_layout::LaneAccess::valid_participant(participant)
        {
            return Err(invalid(
                "Select lanes and a participant for the access preview",
            ));
        }
        let mut affected = std::collections::BTreeSet::new();
        let mut modified = false;
        for edit in &edits {
            let LayoutEdit::LaneAccess {
                road,
                section,
                lane,
                access,
            } = edit
            else {
                return Err(invalid("Access preview only accepts lane access edits"));
            };
            if !affected.insert((road.clone(), *section, *lane)) {
                return Err(invalid("Select each lane only once"));
            }
            let target = project
                .layout()
                .roads
                .iter()
                .find(|r| &r.id == road)
                .and_then(|r| r.lane_sections.get(*section))
                .and_then(|s| s.left.iter().chain(&s.right).find(|l| l.id == *lane))
                .ok_or_else(|| invalid("Unknown access lane"))?;
            modified |= &target.properties.access != access;
        }
        let next = if modified {
            Some(
                project
                    .clone()
                    .transact_build(self.base, ProjectAction::Apply(edits))?,
            )
        } else {
            None
        };
        let before = self
            .network
            .as_ref()
            .ok_or_else(|| invalid("Access preview needs a road network"))?;
        let after = next
            .as_ref()
            .unwrap_or(self)
            .network
            .as_ref()
            .ok_or_else(|| invalid("No network after editing access"))?;
        let mut result = AccessPreview {
            modified,
            pieces: vec![],
            movements: vec![],
        };
        if before.driving_lanes.len() != after.driving_lanes.len() {
            return Err(invalid("Access edits changed the physical lane count"));
        }
        let mut changed = std::collections::BTreeMap::new();
        for (a, b) in before.driving_lanes.iter().zip(&after.driving_lanes) {
            if a.key != b.key || a.index != b.index {
                return Err(invalid("Access edits changed physical lane identities"));
            }
            let source = self.source_lane(&a.key);
            if !affected.contains(&(source.road_id, source.section_index, source.lane_id)) {
                continue;
            }
            let old = a.permits(participant, 0., a.length)?;
            let new = b.permits(participant, 0., b.length)?;
            changed.insert(a.index, (old, new));
            result.pieces.push((a.index, old, new));
        }
        let mut check =
            |junction: &str, from: usize, via: &[usize], to: usize| -> Result<(), CoreError> {
                if !changed.contains_key(&from)
                    && !changed.contains_key(&to)
                    && !via.iter().any(|i| changed.contains_key(i))
                {
                    return Ok(());
                }
                let path = std::iter::once(from)
                    .chain(via.iter().copied())
                    .chain([to])
                    .collect::<Vec<_>>();
                let (mut old, mut new) = (true, true);
                for &index in &path {
                    if let Some(&(a, b)) = changed.get(&index) {
                        old &= a;
                        new &= b;
                    } else {
                        let lane = &before.driving_lanes[index];
                        if !lane.permits(participant, 0., lane.length)? {
                            old = false;
                            new = false;
                        }
                    }
                }
                result.movements.push(AccessMovement {
                    junction: junction.into(),
                    from: self.source_lane(&before.driving_lanes[from].key),
                    to: self.source_lane(&before.driving_lanes[to].key),
                    path,
                    before: old,
                    after: new,
                });
                Ok(())
            };
        for (id, turns) in &self.topology.movements {
            for t in turns {
                if let Some(via) = t.via {
                    check(id, t.from, &[via], t.to)?;
                }
            }
        }
        for (id, turns) in &self.topology.imported {
            for t in turns.iter().filter(|t| t.allowed) {
                check(id, t.from, &t.via, t.to)?;
            }
        }
        Ok(result)
    }
}
