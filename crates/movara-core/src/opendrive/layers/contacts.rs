//! Repair stale temporary predecessor IDs after a lane appears or disappears.
//! A source successor, matching lane edges and compatible direction are all
//! required. Never infer connectivity from proximity or lane numbering alone.
use super::*;

struct Contact {
    id: i32,
    inner: f64,
    outer: f64,
    direction: Option<LaneDirection>,
    successors: LaneLinks,
}

impl Contact {
    fn matches(&self, other: &Contact) -> bool {
        self.direction == other.direction
            && self.outer > self.inner
            && other.outer > other.inner
            && (self.inner - other.inner).abs() <= STATION_TOLERANCE
            && (self.outer - other.outer).abs() <= STATION_TOLERANCE
    }
}

fn group(section: &LaneSection, left: bool) -> &[LaneSpec] {
    if left { &section.left } else { &section.right }
}

fn contacts(
    road: &str,
    section: &LaneSection,
    offsets: &[CubicPoly],
    left: bool,
    s: f64,
    at_end: bool,
) -> Result<Vec<Contact>, CoreError> {
    let mut edge = offsets
        .iter()
        .rev()
        .find(|p| p.s0 < s || (!at_end && p.s0 == s))
        .map_or(0., |p| p.eval(s));
    if !left {
        edge = -edge;
    }
    let mut contacts = Vec::new();
    for lane in group(section, left) {
        let inner = edge;
        edge += lane.width_at(road, s - section.s)?;
        if lane.is_travel_lane() {
            contacts.push(Contact {
                id: lane.id,
                inner,
                outer: edge,
                direction: lane.direction,
                successors: lane.successors.clone(),
            });
        }
    }
    Ok(contacts)
}

fn reconcile_group(
    source_section: &LaneSection,
    sources: &[Contact],
    targets: &[Contact],
    lanes: &mut [LaneSpec],
    temporary: bool,
    context: &str,
    warnings: &mut Vec<String>,
) {
    // Follow only unambiguous, explicitly declared travel continuations.
    let continuation = |source: &Contact| -> Option<i32> {
        let ids = if temporary {
            &source.successors.temporary
        } else {
            &source.successors.permanent
        };
        let &[id] = ids.as_slice() else { return None };
        targets
            .iter()
            .find(|to| to.id == id && source.matches(to))
            .map(|t| t.id)
    };
    for lane in lanes.iter_mut().filter(|l| l.is_travel_lane()) {
        let [old] = lane.predecessors.temporary.as_slice() else {
            continue;
        };
        let old = *old;
        let Some(to) = targets.iter().find(|to| to.id == lane.id) else {
            continue;
        };
        let prior = sources.iter().find(|c| c.id == old);
        if prior.is_none()
            && source_section
                .left
                .iter()
                .chain(&source_section.right)
                .any(|l| l.id == old)
        {
            // The other lane group and non-driving contacts need their own
            // evidence. A missing lane in this group alone proves nothing.
            continue;
        }
        if let Some(p) = prior {
            // A valid physical overlap can be a split or merge. Preserve it.
            if p.outer.min(to.outer) - p.inner.max(to.inner) > 1e-9 || continuation(p).is_none() {
                continue;
            }
        }
        let mut exact = sources.iter().filter(|c| continuation(c) == Some(to.id));
        if let Some(from) = exact.next() {
            if exact.next().is_some() || from.id == old {
                continue;
            }
            lane.predecessors.temporary = vec![from.id];
            warnings.push(format!("{context} lane {}: corrected temporary predecessor {old} to {} using reciprocal successor and matching edges.",lane.id,from.id));
        } else if to.inner == to.outer
            && prior.is_some()
            && !sources.iter().any(|p| {
                let ids = if temporary {
                    &p.successors.temporary
                } else {
                    &p.successors.permanent
                };
                ids.contains(&to.id)
            })
        {
            lane.predecessors.temporary.clear();
            warnings.push(format!("{context} lane {}: removed temporary predecessor {old} at zero width. Its declared successor continues on a different lane with matching edges.",lane.id));
        }
    }
}

pub(in crate::opendrive) fn reconcile(
    road: &mut RoadSpec,
    warnings: &mut Vec<String>,
) -> Result<(), CoreError> {
    let Some(layer) = &mut road.temporary_lanes else {
        return Ok(());
    };
    for i in 0..layer.lane_sections.len() {
        let (previous, following) = layer.lane_sections.split_at_mut(i + 1);
        let from = &previous[i];
        let s = from.length.map_or_else(
            || following.first().map_or(road.length, |n| n.s),
            |len| from.s + len,
        );
        if s >= road.length {
            continue;
        }
        for left in [false, true] {
            if group(from, left).is_empty() {
                continue;
            }
            let sources = contacts(&road.id, from, &layer.lane_offsets, left, s, true)?;
            let temp = following
                .first()
                .is_some_and(|n| n.s == s && !group(n, left).is_empty());
            let (target, offsets) = if temp {
                (&mut following[0], &layer.lane_offsets)
            } else if let Some(base) = road.lane_sections.iter_mut().find(|n| n.s == s) {
                (base, &road.lane_offsets)
            } else {
                continue;
            };
            let targets = contacts(&road.id, target, offsets, left, s, false)?;
            let lanes = if left {
                &mut target.left
            } else {
                &mut target.right
            };
            reconcile_group(
                from,
                &sources,
                &targets,
                lanes,
                temp,
                &format!("Road {} s={s}", road.id),
                warnings,
            );
        }
    }
    Ok(())
}
