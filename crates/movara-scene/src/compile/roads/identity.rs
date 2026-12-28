//! An ordinal in the intersection scan is local to one revision. Settings and
//! scene references use the persistent number of that physical intersection.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The second carriageway is cut at the same logical crossing as the first.
#[derive(Clone, Copy)]
pub(super) struct Opposite {
    pub axis: usize,
    pub station: f64,
    pub half_median: f64,
}

pub(super) struct Contact {
    pub i: usize,
    pub j: usize,
    pub s: f64,
    pub t: f64,
    pub x: f64,
    pub y: f64,
    pub end_a: bool,
    pub end_b: bool,
    pub(super) median_offset: f64,
    pub opposite: [Option<Opposite>; 2],
    anchor: Anchor,
}

impl Contact {
    pub(super) fn key(&self, axes: &[&AuthoredRoad]) -> String {
        format!("auto:{}+{}", axes[self.j].id, axes[self.i].id)
    }
}

pub(super) fn contacts(
    layout: &ProjectLayout,
    axes: &[&AuthoredRoad],
) -> Result<Vec<Contact>, CoreError> {
    let mut result = vec![];
    let divided = axis::divided_axes(layout, axes)?;
    let bounds = axes
        .iter()
        .map(|r| {
            if r.auto_junctions {
                validate_axis(r)
            } else {
                Ok(imports::bounds(r))
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (i, a) in axes.iter().enumerate() {
        for (j, b) in axes[..=i].iter().enumerate() {
            // Automatic import may pair matching motorway sections even
            // when an XODR has no elevation profile. Never synthesize a
            // signalized crossing between those grade-separated decks.
            // Cross a pair of explicitly grouped corridors only once, at
            // the two medians, independently of their physical lane count.
            let paired = match (divided.get(&i), divided.get(&j)) {
                (Some(axis::Member::Forward(axis)), Some(axis::Member::Forward(_)))
                    if i != j
                        && ![a, b]
                            .iter()
                            .any(|r| r.types.iter().any(|t| t.kind == "motorway")) =>
                {
                    Some(axis)
                }
                _ if !a.auto_junctions && !b.auto_junctions => continue,
                _ => None,
            };
            if bounds[i]
                .into_iter()
                .zip(bounds[j])
                .any(|((lo, hi), (start, end))| hi < start || end < lo)
            {
                continue;
            }
            // Evaluate a divided road once, on its median. Physical lane
            // contacts are expanded only after the logical junction exists.
            let (i, a, j, b) = if paired.is_none() && divided.contains_key(&i) {
                (j, *b, i, *a)
            } else {
                (i, *a, j, *b)
            };
            if let Some(member) = divided.get(&j) {
                let axis = match member {
                    axis::Member::Forward(axis) => axis,
                    axis::Member::Reverse => continue,
                    axis::Member::UnpairedGeometry => {
                        for [s, t] in crossings(a, b)? {
                            let angle = a.eval_reference_line(s)?.heading
                                - b.eval_reference_line(t)?.heading;
                            if !profile::separate(a, b, s, t, angle)? {
                                return Err(invalid(
                                    "Align both carriageways and their elevations at the crossing",
                                ));
                            }
                        }
                        continue;
                    }
                };
                let median = paired.map(|first| first.median(a));
                let approach = median.as_ref().unwrap_or(a);
                for (ordinal, hit) in axis.crossings(approach, b, axes)?.into_iter().enumerate() {
                    let first = if let Some(first) = paired {
                        let other = first.reverse_station(hit.at, approach, axes[first.reverse])?;
                        Some(Opposite {
                            axis: first.reverse,
                            station: other,
                            half_median: first.half,
                        })
                    } else {
                        None
                    };
                    result.push(Contact {
                        i,
                        j,
                        s: hit.at,
                        t: hit.station,
                        x: hit.heading,
                        y: axis.heading,
                        end_a: hit.at == 0. || hit.at == a.length,
                        end_b: false,
                        median_offset: hit.median_offset,
                        opposite: [
                            first,
                            Some(Opposite {
                                axis: axis.reverse,
                                station: hit.other,
                                half_median: axis.half,
                            }),
                        ],
                        anchor: Anchor {
                            ordinal,
                            number: ordinal,
                            xy: hit.xy,
                        },
                    });
                }
                continue;
            }
            let hits = if i == j {
                intersection::self_crossings(a)?
            } else {
                crossings(a, b)?
            };
            for (ordinal, [s, t]) in hits.into_iter().enumerate() {
                let pose = a.eval_reference_line(s)?;
                let x = pose.heading;
                let y = b.eval_reference_line(t)?.heading;
                if profile::separate(a, b, s, t, x - y)? {
                    continue;
                }
                let end_a = s == 0. || s == a.length;
                let end_b = t == 0. || t == b.length;
                result.push(Contact {
                    i,
                    j,
                    s,
                    t,
                    x,
                    y,
                    end_a,
                    end_b,
                    median_offset: 0.,
                    opposite: [None, None],
                    anchor: Anchor {
                        ordinal,
                        number: ordinal,
                        xy: [pose.position.x, pose.position.y],
                    },
                });
            }
        }
    }
    Ok(result)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Anchor {
    ordinal: usize,
    number: usize,
    xy: [f64; 2],
}

impl Anchor {
    fn distance(&self, other: &Self) -> f64 {
        (self.xy[0] - other.xy[0]).hypot(self.xy[1] - other.xy[1])
    }
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
struct Series {
    next: usize,
    active: Vec<Anchor>,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct JunctionIds(BTreeMap<String, Series>);

// History stores only the affected pairs, including records to remove on undo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct JunctionDelta(BTreeMap<String, Option<Series>>);

impl JunctionIds {
    pub(crate) fn inverse(&self, after: &Self) -> JunctionDelta {
        let mut delta = BTreeMap::new();
        for (pair, old) in &self.0 {
            if after.0.get(pair) != Some(old) {
                delta.insert(pair.clone(), Some(old.clone()));
            }
        }
        for pair in after.0.keys() {
            if !self.0.contains_key(pair) {
                delta.insert(pair.clone(), None);
            }
        }
        JunctionDelta(delta)
    }

    pub(crate) fn restore(&mut self, delta: &JunctionDelta) {
        for (pair, entry) in &delta.0 {
            if let Some(series) = entry {
                self.0.insert(pair.clone(), series.clone());
            } else {
                self.0.remove(pair);
            }
        }
    }

    pub(super) fn validate(&self, count: usize) -> Result<(), CoreError> {
        let mut active = 0;
        for (pair, series) in &self.0 {
            active += series.active.len();
            if series.active.len() > 1 {
                let mut seen = std::collections::BTreeSet::new();
                if series.active.iter().any(|site| !seen.insert(site.number)) {
                    return Err(invalid(format!("Duplicate junction identity for {pair}")));
                }
            }
        }
        if !self.is_empty() && active != count {
            return Err(invalid(
                "Junction identities do not match the current road layout",
            ));
        }
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn number(&self, pair: &str, contact: &Contact) -> Result<usize, CoreError> {
        // Projects authored before the first geometry transaction use scan order.
        if self.is_empty() {
            return Ok(contact.anchor.ordinal);
        }
        self.0
            .get(pair)
            .and_then(|s| {
                s.active.iter().find(|p| {
                    p.ordinal == contact.anchor.ordinal
                        && p.distance(&contact.anchor) <= 1e-6
                        && p.number < s.next
                })
            })
            .map(|p| p.number)
            .ok_or_else(|| invalid(format!("Missing or stale junction identity for {pair}")))
    }

    pub(crate) fn refresh(
        &mut self,
        layout: &ProjectLayout,
        structural: bool,
    ) -> Result<(), CoreError> {
        let mut groups = BTreeMap::<String, Vec<Anchor>>::new();
        if layout.divided_roads.len() >= 2 || layout.roads.iter().any(|r| r.auto_junctions) {
            layout.validate_authoring()?;
            let axes: Vec<_> = layout
                .roads
                .iter()
                .filter(|r| r.auto_junctions || can_intersect_import(r))
                .collect();
            for hit in contacts(layout, &axes)? {
                // Two road ends make a continuous seam without a junction.
                if !(hit.end_a && hit.end_b) {
                    groups.entry(hit.key(&axes)).or_default().push(hit.anchor);
                }
            }
        }
        // A split or merge remaps the affected pairs explicitly by lane contacts.
        // A regular deletion keeps the counter so a new site cannot reuse its ID.
        self.0.retain(|pair, series| {
            if groups.contains_key(pair) || series.active.is_empty() {
                return true;
            }
            series.active.clear();
            !structural
        });
        for (pair, current) in groups {
            match self.0.get_mut(&pair) {
                Some(series) => series.reassign(&pair, current)?,
                None => {
                    let next = current.last().unwrap().number + 1;
                    self.0.insert(
                        pair,
                        Series {
                            next,
                            active: current,
                        },
                    );
                }
            }
        }
        Ok(())
    }
}

impl Series {
    fn reassign(&mut self, pair: &str, mut current: Vec<Anchor>) -> Result<(), CoreError> {
        let old = &self.active;
        let mut inherited = vec![None; current.len()];
        // Every member of the smaller set needs a unique, reciprocal nearest
        // neighbour. In particular an inserted point cannot displace a site
        // that stayed in place. Never resolve ties by scan order.
        let adding = old.len() <= current.len();
        let (smaller, larger) = if adding {
            (old, &current)
        } else {
            (&current, old)
        };
        for (i, site) in smaller.iter().enumerate() {
            let ambiguous = || {
                invalid(format!(
                    "Ambiguous junction identities for {pair}. Move or remove one crossing at a time"
                ))
            };
            let j = nearest(site, larger).ok_or_else(ambiguous)?;
            if nearest(&larger[j], smaller) != Some(i) {
                return Err(ambiguous());
            }
            let (from, to) = if adding { (i, j) } else { (j, i) };
            inherited[to] = Some(old[from].number);
        }
        for (site, prior) in current.iter_mut().zip(inherited) {
            if let Some(number) = prior {
                site.number = number;
            } else {
                site.number = self.next;
                self.next = self
                    .next
                    .checked_add(1)
                    .ok_or_else(|| invalid("Junction ID overflow"))?;
            }
        }
        self.active = current;
        Ok(())
    }
}

fn nearest(site: &Anchor, candidates: &[Anchor]) -> Option<usize> {
    let (index, distance) = candidates
        .iter()
        .enumerate()
        .map(|(i, p)| (i, p.distance(site)))
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (!candidates
        .iter()
        .enumerate()
        .any(|(i, p)| i != index && p.distance(site) <= distance + 1e-6))
    .then_some(index)
}
