//! Import only unambiguous, matching opposing freeway sections. Later edits use
//! the stored relationship, never proximity between arbitrary nearby roads.
use super::*;
use crate::model::DividedRoad;
use movara_core::road_layout::PlanGeometryKind;

// Explicitly paired frontage roads can enclose a whole viaduct and
// several ramps. Keep automatic inference conservative on imported maps.
pub(super) const MAX_MEDIAN_M: f64 = 60.;
const AUTO_MEDIAN_M: f64 = 30.;

fn carriageway(r: &AuthoredRoad) -> bool {
    r.junction_id.is_none()
        && r.right_hand_traffic
        && r.ramp_anchor.is_none()
        && crate::can_intersect_import(r)
        && r.geometries.len() == 1
        && r.geometries[0].kind == PlanGeometryKind::Line
        && r.lane_sections.iter().all(|s| {
            s.left
                .iter()
                .all(|l| matches!(l.lane_type.as_str(), "shoulder" | "sidewalk"))
                && s.right.iter().any(|l| l.lane_type == "driving")
        })
}

fn candidates(layout: &ProjectLayout, automatic: bool) -> Vec<DividedRoad> {
    let limit = if automatic {
        AUTO_MEDIAN_M
    } else {
        MAX_MEDIAN_M
    };
    let used: BTreeSet<_> = layout
        .divided_roads
        .iter()
        .flat_map(|g| [&g.forward, &g.reverse])
        .collect();
    let candidates: Vec<_> = layout
        .roads
        .iter()
        .filter(|r| {
            !used.contains(&r.id)
                && carriageway(r)
                && (!automatic
                    || (r.types.iter().any(|t| t.kind == "motorway")
                        && r.lane_sections
                            .iter()
                            .all(|s| s.left.iter().any(|l| l.lane_type == "shoulder"))))
        })
        .collect();
    let mut matches = Vec::new();
    for (i, a) in candidates.iter().enumerate() {
        let g = a.geometries[0];
        let (sn, cs) = g.hdg.sin_cos();
        for b in &candidates[i + 1..] {
            let h = b.geometries[0];
            if (g.length - h.length).abs() > 0.01 || (g.hdg - h.hdg).cos() > -1. + 1e-10 {
                continue;
            }
            let (dx, dy) = (h.x - g.x, h.y - g.y);
            let median = dy * cs - dx * sn;
            if (dx * cs + dy * sn - g.length).abs() > 0.01
                || !(1.5 - 1e-6..=limit + 1e-6).contains(&median)
            {
                continue;
            }
            if [0., 0.5, 1.].iter().any(|&u| {
                let z = crate::compile::profile::sample;
                (z(a, u * a.length)[1] - z(b, (1. - u) * b.length)[1]).abs() > 0.1
            }) {
                continue;
            }
            matches.push(DividedRoad {
                forward: a.id.clone(),
                reverse: b.id.clone(),
                median,
            });
        }
    }
    matches
}

impl RoadProject {
    /// Geometrically compatible, currently independent carriageways. Only an
    /// explicit action creates a group after the original import.
    pub fn carriageway_pairs(&self) -> Vec<DividedRoad> {
        candidates(self.layout(), false)
    }
}

pub(super) fn recognize(layout: &ProjectLayout) -> Vec<DividedRoad> {
    let mut matches = candidates(layout, true);
    let mut counts = BTreeMap::new();
    for group in &matches {
        for id in [&group.forward, &group.reverse] {
            *counts.entry(id.clone()).or_insert(0) += 1;
        }
    }
    matches.retain(|g| counts[&g.forward] == 1 && counts[&g.reverse] == 1);
    matches
}

pub(super) fn pair(
    layout: &mut ProjectLayout,
    id: &str,
    opposite: Option<&str>,
    undo: &mut Inverse,
) -> Result<(), CoreError> {
    let mut groups = layout.divided_roads.clone();
    let includes = |g: &DividedRoad, road: &str| g.forward == road || g.reverse == road;
    if let Some(other) = opposite {
        let group = candidates(layout, false)
            .into_iter()
            .find(|g| id != other && includes(g, id) && includes(g, other))
            .ok_or_else(|| invalid("Choose two aligned opposing carriageways"))?;
        groups.push(group);
    } else {
        let i = groups
            .iter()
            .position(|g| includes(g, id))
            .ok_or_else(|| invalid("Select a divided road"))?;
        groups.remove(i);
    }
    undo.push(HistoryOp::DividedRoads {
        groups: std::mem::replace(&mut layout.divided_roads, groups),
    });
    Ok(())
}

pub(super) fn validate(layout: &ProjectLayout) -> Result<(), CoreError> {
    if layout.divided_roads.is_empty() {
        return Ok(());
    }
    let mut seen = BTreeSet::new();
    let roads: BTreeSet<_> = layout
        .roads
        .iter()
        .filter(|r| !r.auto_junctions && r.junction_id.is_none() && r.ramp_anchor.is_none())
        .map(|r| &r.id)
        .collect();
    for group in &layout.divided_roads {
        if !(1.5 - 1e-6..=MAX_MEDIAN_M + 1e-6).contains(&group.median)
            || [&group.forward, &group.reverse]
                .into_iter()
                .any(|id| !roads.contains(id) || !seen.insert(id))
        {
            return Err(invalid("Invalid divided road membership"));
        }
    }
    Ok(())
}

pub(super) fn prune(layout: &mut ProjectLayout, undo: &mut Inverse) {
    let ids: BTreeSet<_> = layout.roads.iter().map(|r| &r.id).collect();
    let old = layout.divided_roads.clone();
    layout
        .divided_roads
        .retain(|g| ids.contains(&g.forward) && ids.contains(&g.reverse));
    if old.len() != layout.divided_roads.len() {
        undo.push(HistoryOp::DividedRoads { groups: old });
    }
}
