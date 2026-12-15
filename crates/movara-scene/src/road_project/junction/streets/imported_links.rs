//! Additional lanes in an explicit junction. Retain the imported connectors
//! and derive the extra geometry again whenever an approach changes.
use super::*;
use crate::project::JunctionSettings;
use movara_core::{CurveSample3D, RoadNetwork};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn apply(
    layout: &mut Cow<'_, RoadLayout>,
    controls: &BTreeMap<String, JunctionSettings>,
) -> Result<(), CoreError> {
    for (id, settings) in controls {
        let Some(i) = layout.junctions.iter().position(|j| &j.id == id) else {
            continue;
        };
        if settings.geometry.is_some()
            || settings.control.is_some()
            || !settings.prohibited.is_empty()
        {
            return Err(invalid(
                "Use entry permissions and lane links on imported junctions",
            ));
        }
        let layout = layout.to_mut();
        let mut extra = Vec::new();
        for link in &settings.links {
            if link.visits != [0, 0] || link.from == link.to {
                return Err(invalid("Choose two distinct imported approaches"));
            }
            let (src, dst) = (link.lane, link.target);
            let (from, a) = endpoint(&layout.roads, &link.from, src, src < 0)?;
            let (to, b) = endpoint(&layout.roads, &link.to, dst, dst > 0)?;
            let path = movements::tangent_curve(a, b)?;
            let mut road = connection_road(id, from, src, to, dst, path);
            road.id = format!("manual:{id}:{}", road.id);
            movements::connector_width(&mut road, a.width, b.width)?;
            road.elevations = blend(
                road.length,
                a.position.z,
                b.position.z,
                -a.pitch.tan(),
                -b.pitch.tan(),
            );
            road.bank_angles = blend(road.length, a.roll, b.roll, 0., 0.);
            record_connection(&mut layout.junctions[i], &mut extra, from, src, road);
        }
        layout.roads.extend(extra);
    }
    Ok(())
}

// The lane ID belongs to the section touching this junction. Earlier
// sections may have different widths, lane IDs and even lane counts.
fn endpoint<'a>(
    roads: &'a [RoadSpec],
    id: &str,
    lane: i32,
    end: bool,
) -> Result<(&'a RoadSpec, CurveSample3D), CoreError> {
    let r = roads
        .iter()
        .find(|r| {
            r.id == id && r.right_hand_traffic && !r.auto_junctions && r.junction_id.is_none()
        })
        .ok_or_else(|| invalid("Choose a right-hand traffic approach"))?;
    let index = if end {
        r.lane_sections.len().saturating_sub(1)
    } else {
        0
    };
    let section = r
        .lane_sections
        .get(index)
        .ok_or_else(|| invalid("Missing approach section"))?;
    if !section
        .left
        .iter()
        .chain(&section.right)
        .any(|l| l.id == lane && l.lane_type == "driving")
    {
        return Err(invalid("Choose a driving lane at the junction boundary"));
    }
    Ok((
        r,
        r.eval_lane_center(index, lane, if end { r.length } else { 0. })?,
    ))
}

// The connector axis follows the lane centre. Interpolate height with
// travel-direction grades, and bank with zero rates at the contacts.
fn blend(length: f64, a: f64, end: f64, b: f64, out: f64) -> Vec<CubicPoly> {
    if [a, end, b, out].iter().all(|v| *v == 0.) {
        return Vec::new();
    }
    let slope = (end - a) / length;
    vec![CubicPoly {
        s0: 0.,
        a,
        b,
        c: (3. * slope - 2. * b - out) / length,
        d: (b + out - 2. * slope) / length.powi(2),
    }]
}

/// Physical lane indices for one path, including every intermediate section.
pub struct ImportedMovement {
    pub from: usize,
    pub via: Vec<usize>,
    pub to: usize,
    /// Edge to edit to close or restore this path. Branches may share an entrance.
    pub gate: [usize; 2],
    pub allowed: bool,
    pub manual: bool,
}

/// Trace the actual compiled graph, including disabled entries. Validate manual
/// targets against the original paths so a new link cannot validate itself.
pub fn imported_movements(
    net: &RoadNetwork,
    junction: &JunctionSpec,
    original: &JunctionSpec,
) -> Result<Vec<ImportedMovement>, CoreError> {
    let mut paths = Vec::new();
    let lanes = &net.driving_lanes;
    let mut blocked = BTreeSet::new();
    if !junction.blocked_entries.is_empty() {
        let indices = lanes
            .iter()
            .map(|l| (&l.key, l.index))
            .collect::<BTreeMap<_, _>>();
        for [from, via] in &junction.blocked_entries {
            let (Some(&a), Some(&b)) = (indices.get(from), indices.get(via)) else {
                return Err(invalid("Unknown blocked junction entry"));
            };
            blocked.insert([a, b]);
        }
    }
    let connectors = junction
        .connections
        .iter()
        .map(|c| &c.connecting_road)
        .collect::<BTreeSet<_>>();
    let extra = junction
        .connections
        .iter()
        .skip(original.connections.len())
        .map(|c| &c.connecting_road)
        .collect::<BTreeSet<_>>();
    for via in lanes.iter().filter(|l| connectors.contains(&l.key.road_id)) {
        let manual = extra.contains(&via.key.road_id);
        let mut entries = via.predecessors.clone();
        entries.extend(blocked.iter().filter(|e| e[1] == via.index).map(|e| e[0]));
        entries.sort_unstable();
        for from in entries {
            if connectors.contains(&lanes[from].key.road_id) {
                continue;
            }
            let mut pending = vec![vec![via.index]];
            while let Some(path) = pending.pop() {
                let last = *path.last().unwrap();
                let mut next = lanes[last].successors.clone();
                next.extend(blocked.iter().filter(|e| e[0] == last).map(|e| e[1]));
                next.sort_unstable();
                for to in next {
                    if !connectors.contains(&lanes[to].key.road_id) {
                        paths.push(ImportedMovement {
                            from,
                            via: path.clone(),
                            to,
                            gate: [from, via.index],
                            allowed: true,
                            manual,
                        });
                    } else if !path.contains(&to) {
                        let mut extended = path.clone();
                        extended.push(to);
                        pending.push(extended);
                    }
                }
            }
        }
    }
    // Prefer the first edge unique to a route after a fork. Shared exits
    // reached by other approaches must not be closed on their behalf.
    let mut uses = BTreeMap::<[usize; 2], usize>::new();
    for m in &paths {
        for edge in m.edges() {
            *uses.entry(edge).or_default() += 1;
        }
    }
    for m in &mut paths {
        let closed = m.edges().find(|e| blocked.contains(e));
        let unique = m
            .edges()
            .skip(1)
            .find(|e| uses[e] == 1 && lanes[e[0]].successors.len() > 1);
        m.allowed = closed.is_none();
        if let Some(edge) = closed {
            m.gate = edge;
        } else if uses[&m.gate] > 1
            && let Some(edge) = unique
        {
            m.gate = edge;
        }
    }
    let mut seen = BTreeSet::new();
    for m in paths.iter().filter(|m| m.manual) {
        let mut from = false;
        let mut to = false;
        for base in paths.iter().filter(|p| !p.manual) {
            if m.from == base.from && m.to == base.to {
                return Err(invalid(
                    "An imported connection already serves this movement",
                ));
            }
            from |= m.from == base.from;
            to |= m.to == base.to;
        }
        if !from || !to || !m.allowed || !seen.insert(m.via[0]) {
            return Err(invalid(
                "Choose an existing entrance and exit of the same junction",
            ));
        }
    }
    if seen.len() != extra.len() {
        return Err(invalid("Incomplete imported junction connection"));
    }
    Ok(paths)
}

impl ImportedMovement {
    fn edges(&self) -> impl Iterator<Item = [usize; 2]> + '_ {
        std::iter::once(self.from)
            .chain(self.via.iter().copied())
            .zip(self.via.iter().copied().chain([self.to]))
            .map(|(a, b)| [a, b])
    }
}
