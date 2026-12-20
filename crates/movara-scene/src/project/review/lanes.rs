//! Preview a change against automatic connectivity. Old overrides are stripped
//! only on the private candidate, so a dangling reference can still be repaired.
use crate::project::JunctionSettings;
use crate::project::road_edit::{cross_section, remap};
use crate::{
    ArmBinding, LayoutEdit, MovementRule, ProjectAction, ProjectRevision, RoadProject, invalid,
};
use movara_core::{CoreError, RoadNetwork};
use remap::automatic_movements;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

type Point = [f64; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleStatus {
    Kept,
    Remapped,
    Automatic,
    Invalid,
    Removed,
}

#[derive(Debug, Serialize)]
pub struct RuleProposal {
    pub restriction: Option<String>,
    pub before: MovementRule,
    /// Individually available endpoints. Check status before accepting the
    /// set, since two otherwise valid rows may require a joint decision.
    pub suggested: Option<MovementRule>,
    pub status: RuleStatus,
    pub issue: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct LanePort {
    pub road: String,
    pub visit: usize,
    pub lane: i32,
    pub incoming: bool,
    pub point: Point,
    pub tangent: Point,
}

#[derive(Debug, Serialize)]
pub struct LaneReview {
    pub junction: String,
    pub rules: Vec<RuleProposal>,
    pub ports: Vec<LanePort>,
    pub automatic: Vec<(String, MovementRule)>,
}

fn ports(arms: &[ArmBinding], net: &RoadNetwork) -> Vec<LanePort> {
    let mut result = Vec::new();
    for arm in arms {
        for (incoming, indices) in [(true, &arm.incoming), (false, &arm.outgoing)] {
            for &idx in indices {
                let l = &net.driving_lanes[idx];
                let end = l.polyline.len() - 1;
                let (a, b) = if incoming { (end, end - 1) } else { (0, 1) };
                let (p, q) = (l.polyline[a], l.polyline[b]);
                result.push(LanePort {
                    road: arm.key.road.clone(),
                    visit: arm.key.visit,
                    lane: l.key.lane_id,
                    incoming,
                    point: [p.x, p.y],
                    tangent: [q.x - p.x, q.y - p.y],
                });
            }
        }
    }
    result
}

impl RuleProposal {
    fn new(
        restriction: Option<String>,
        before: MovementRule,
        suggested: Option<MovementRule>,
    ) -> Self {
        Self {
            restriction,
            before,
            suggested,
            status: RuleStatus::Kept,
            issue: None,
        }
    }

    fn invalidate(&mut self, reason: &'static str) {
        self.status = RuleStatus::Invalid;
        self.issue = Some(reason);
    }
}

impl LaneReview {
    /// Validate the entire row set together. An available movement can still
    /// be the last exit on its lane, or conflict with another edited row.
    fn resolve(
        &mut self,
        choices: Option<Vec<Option<MovementRule>>>,
    ) -> Result<Vec<LayoutEdit>, CoreError> {
        let mut changed = false;
        if let Some(choices) = choices {
            if choices.len() != self.rules.len() {
                return Err(invalid(format!(
                    "Rule count changed at junction {}",
                    self.junction
                )));
            }
            for (row, next) in self.rules.iter_mut().zip(choices) {
                changed |= row.suggested != next || next.is_none();
                if next.is_none() {
                    row.status = RuleStatus::Removed;
                }
                row.suggested = next;
            }
        }
        let automatic: BTreeMap<_, _> = self.automatic.iter().map(|(id, l)| (l, id)).collect();
        let mut links = BTreeSet::new();
        let mut prohibited = BTreeSet::new();
        let mut assigned = BTreeSet::new();
        let mut duplicates = BTreeSet::new();
        for row in &mut self.rules {
            if row.status == RuleStatus::Removed {
                continue;
            }
            let Some(link) = row.suggested.as_ref() else {
                row.invalidate("Choose an automatic movement");
                continue;
            };
            let available = |incoming, road: &str, lane, visit| {
                self.ports.iter().any(|p| {
                    p.incoming == incoming && p.road == road && p.lane == lane && p.visit == visit
                })
            };
            if !available(true, &link.from, link.lane, link.visits[0])
                || !available(false, &link.to, link.target, link.visits[1])
            {
                row.invalidate("Choose the missing lane");
                continue;
            }
            if link.from == link.to
                && link.visits[0] == link.visits[1]
                && link.lane.signum() != link.target.signum()
            {
                row.invalidate("Choose another arm");
                continue;
            }
            if !assigned.insert(link.clone()) {
                duplicates.insert(link.clone());
            }
            row.status = if *link == row.before {
                RuleStatus::Kept
            } else {
                RuleStatus::Remapped
            };
            match (row.restriction.is_some(), automatic.get(link)) {
                (true, Some(id)) => {
                    prohibited.insert((*id).clone());
                }
                (true, None) => row.invalidate("Choose an automatic movement"),
                (false, Some(_)) => row.status = RuleStatus::Automatic,
                (false, None) => {
                    links.insert(link.clone());
                }
            }
        }
        let entrance = |link: &MovementRule| (link.from.clone(), link.visits[0], link.lane);
        let open = self
            .automatic
            .iter()
            .filter(|(id, _)| !prohibited.contains(id))
            .map(|(_, l)| l)
            .chain(&links)
            .map(entrance)
            .collect::<BTreeSet<_>>();
        for row in &mut self.rules {
            if row.issue.is_some() {
                row.suggested = None;
                continue;
            }
            if let Some(link) = row.suggested.as_ref() {
                if duplicates.contains(link) {
                    row.invalidate(cross_section::DUPLICATE_MOVEMENT);
                } else if row.restriction.is_some() && !open.contains(&entrance(link)) {
                    row.invalidate("Keep at least one exit open per approach");
                }
            }
        }
        if !changed || self.rules.iter().any(|r| r.issue.is_some()) {
            return Ok(vec![]);
        }
        Ok(vec![
            LayoutEdit::JunctionMovements {
                id: self.junction.clone(),
                links,
            },
            LayoutEdit::JunctionTurns {
                id: self.junction.clone(),
                prohibited,
            },
        ])
    }
}

fn reviewable_batch(edits: &[LayoutEdit]) -> bool {
    edits.iter().any(LayoutEdit::changes_lane_count)
        && !edits.iter().any(|e| {
            matches!(
                e,
                LayoutEdit::JunctionMovements { .. } | LayoutEdit::JunctionTurns { .. }
            )
        })
}

impl RoadProject {
    /// The workbench asks for a review only when a cross-section edit may
    /// invalidate existing, generated-junction overrides.
    pub fn needs_lane_review(&self, edits: &[LayoutEdit]) -> bool {
        reviewable_batch(edits)
            && self.controls.iter().any(|(id, s)| {
                (!s.links.is_empty() || !s.prohibited.is_empty())
                    && !self.layout.junctions.iter().any(|j| &j.id == id)
            })
    }

    /// Inspect the default remapping without changing the project or history.
    pub fn review_lanes(
        &self,
        base: ProjectRevision,
        edits: Vec<LayoutEdit>,
    ) -> Result<Vec<LaneReview>, CoreError> {
        self.prepare_lane_edits(base, edits, BTreeMap::new())
            .map(|(reviews, _)| reviews)
    }

    /// Resolve user choices in the order returned by review_lanes for this
    /// revision. An absent junction accepts defaults, a null row deletes one
    /// override. A returned Apply batch has passed full transaction validation.
    pub fn prepare_lane_edits(
        &self,
        base: ProjectRevision,
        mut edits: Vec<LayoutEdit>,
        mut choices: BTreeMap<String, Vec<Option<MovementRule>>>,
    ) -> Result<(Vec<LaneReview>, Option<Vec<LayoutEdit>>), CoreError> {
        if !reviewable_batch(&edits) {
            return Err(invalid(
                "Preview lane changes before supplying turn overrides",
            ));
        }
        let mut candidate = self.clone();
        for (id, s) in &mut candidate.controls {
            if self.layout.junctions.iter().any(|j| j.id == *id) {
                continue;
            }
            s.links.clear();
            s.prohibited.clear();
        }
        candidate
            .controls
            .retain(|_, s| s != &JunctionSettings::default());
        let build = candidate.transact_build(base, ProjectAction::Apply(edits.clone()))?;
        let original: BTreeMap<_, _> = self.layout.roads.iter().map(|r| (&r.id, r)).collect();
        let changed: BTreeSet<_> = candidate
            .layout
            .roads
            .iter()
            .filter(|r| original.get(&r.id) != Some(r))
            .map(|r| &r.id)
            .collect();
        let resolved = build.resolved(&candidate)?;
        let after = remap::collect_movements(&candidate.layout, resolved, &build.spans)?;
        let before = automatic_movements(&self.layout, &self.controls, &self.junction_ids)?;
        let mut reviews = vec![];
        for (id, s) in &self.controls {
            if s.links.is_empty() && s.prohibited.is_empty() {
                continue;
            }
            let Some(arms) = build.topology.arms.get(id) else {
                continue;
            };
            if !arms.iter().any(|a| changed.contains(&a.key.road)) {
                continue;
            }
            let mut rules = Vec::new();
            for key in &s.prohibited {
                let old = before
                    .iter()
                    .find(|m| m.junction == *id && m.id == *key)
                    .ok_or_else(|| invalid(format!("Missing movement {key} at {id}")))?;
                let suggested = cross_section::restriction_target(old, &after, &s.prohibited)
                    .map(|m| m.link.clone());
                rules.push(RuleProposal::new(
                    Some(key.clone()),
                    old.link.clone(),
                    suggested,
                ));
            }
            for link in &s.links {
                rules.push(RuleProposal::new(None, link.clone(), Some(link.clone())));
            }
            let mut review = LaneReview {
                junction: id.clone(),
                rules,
                ports: ports(arms, build.network.as_ref().unwrap()),
                automatic: after
                    .iter()
                    .filter(|m| m.junction == *id)
                    .map(|m| (m.id.clone(), m.link.clone()))
                    .collect(),
            };
            edits.extend(review.resolve(choices.remove(id))?);
            reviews.push(review);
        }
        if let Some(id) = choices.keys().next() {
            return Err(invalid(format!("Unexpected review for junction {id}")));
        }
        if reviews
            .iter()
            .flat_map(|r| &r.rules)
            .any(|r| r.issue.is_some())
        {
            return Ok((reviews, None));
        }
        // The automatic-only candidate does not contain restored prohibitions,
        // custom connector geometry or final arrows. Verify the exact Apply.
        self.clone()
            .transact_build(base, ProjectAction::Apply(edits.clone()))?;
        Ok((reviews, Some(edits)))
    }
}
