//! Preview a change against automatic connectivity. Old overrides are stripped
//! only on the private candidate, so a dangling reference can still be repaired.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleStatus {
    Kept,
    Remapped,
    Automatic,
    Invalid,
}

#[derive(Debug, Serialize)]
pub struct RuleProposal {
    pub restriction: Option<String>,
    pub before: StreetLink,
    pub suggested: Option<StreetLink>,
    pub status: RuleStatus,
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
    pub automatic: Vec<(String, StreetLink)>,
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

impl RoadProject {
    /// Read-only, against the caller's revision. Commit the original edits and
    /// any explicit JunctionTurns/JunctionLinks replacements in one Apply.
    pub fn review_lanes(
        &self,
        base: ProjectRevision,
        edits: Vec<LayoutEdit>,
    ) -> Result<Vec<LaneReview>, CoreError> {
        if !edits.iter().any(LayoutEdit::changes_lane_count)
            || edits.iter().any(|e| {
                matches!(
                    e,
                    LayoutEdit::JunctionLinks { .. } | LayoutEdit::JunctionTurns { .. }
                )
            })
        {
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
        let build = candidate.transact_build(base, ProjectAction::Apply(edits))?;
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
        let before = automatic_movements(&self.layout, &self.controls)?;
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
            let ports = ports(arms, build.network.as_ref().unwrap());
            let automatic: Vec<_> = after
                .iter()
                .filter(|m| m.junction == *id)
                .map(|m| (m.id.clone(), m.link.clone()))
                .collect();
            let mut rules = Vec::new();
            let mut taken = BTreeSet::new();
            for key in &s.prohibited {
                let old = before
                    .iter()
                    .find(|m| m.junction == *id && m.id == *key)
                    .ok_or_else(|| invalid(format!("Missing movement {key} at {id}")))?;
                let next = cross_section::restriction_target(old, &after, &s.prohibited)
                    .filter(|m| taken.insert(&m.id));
                let status = match next {
                    Some(new) if new.link == old.link => RuleStatus::Kept,
                    Some(_) => RuleStatus::Remapped,
                    None => RuleStatus::Invalid,
                };
                rules.push(RuleProposal {
                    restriction: Some(key.clone()),
                    before: old.link.clone(),
                    suggested: next.map(|m| m.link.clone()),
                    status,
                });
            }
            for link in &s.links {
                let available = |incoming, road: &str, lane, visit| {
                    ports.iter().any(|p| {
                        p.incoming == incoming
                            && p.road == road
                            && p.lane == lane
                            && p.visit == visit
                    })
                };
                let status = if automatic.iter().any(|(_, l)| l == link) {
                    RuleStatus::Automatic
                } else if available(true, &link.from, link.lane, link.visits[0])
                    && available(false, &link.to, link.target, link.visits[1])
                {
                    RuleStatus::Kept
                } else {
                    RuleStatus::Invalid
                };
                rules.push(RuleProposal {
                    restriction: None,
                    before: link.clone(),
                    suggested: (status != RuleStatus::Invalid).then(|| link.clone()),
                    status,
                });
            }
            reviews.push(LaneReview {
                junction: id.clone(),
                rules,
                ports,
                automatic,
            });
        }
        Ok(reviews)
    }
}
