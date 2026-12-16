//! Lane links follow increasing road s. The target layer is independent of
//! the layer containing the link and of the lane's travel direction.
use super::*;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneLinks {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permanent: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub temporary: Vec<i32>,
}

impl From<i32> for LaneLinks {
    fn from(id: i32) -> Self {
        Self {
            permanent: vec![id],
            temporary: vec![],
        }
    }
}

impl LaneLinks {
    pub fn is_empty(&self) -> bool {
        self.permanent.is_empty() && self.temporary.is_empty()
    }
    /// Only an unambiguous permanent contact can own a shared width edit.
    pub fn unique(&self) -> Option<i32> {
        match (self.permanent.as_slice(), self.temporary.as_slice()) {
            ([id], []) => Some(*id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneLayer {
    pub lane_offsets: Vec<CubicPoly>,
    pub lane_sections: Vec<LaneSection>,
}

pub(super) fn validate(road: &RoadSpec) -> Result<(), CoreError> {
    let id = &road.id;
    for (sections, temp) in std::iter::once((&road.lane_sections, false)).chain(
        road.temporary_lanes
            .iter()
            .map(|l| (&l.lane_sections, true)),
    ) {
        if sections.first().is_none_or(|s| !temp && s.s != 0.)
            || !ordered(sections.iter().map(|s| s.s))
            || sections.last().is_some_and(|s| s.s >= road.length)
        {
            return Err(map_error(format!("invalid lane sections on road {id}")));
        }
        for (i, section) in sections.iter().enumerate() {
            if section.center.as_ref().is_some_and(|l| l.id != 0)
                || section.left.iter().any(|l| l.id <= 0)
                || section.right.iter().any(|l| l.id >= 0)
                || section.left.windows(2).any(|p| p[0].id >= p[1].id)
                || section.right.windows(2).any(|p| p[0].id <= p[1].id)
            {
                return Err(map_error(format!(
                    "invalid lane IDs on road {id} section {i}"
                )));
            }
            let available = sections.get(i + 1).map_or(road.length, |s| s.s) - section.s;
            let length = section.length.unwrap_or(available);
            if !length.is_finite()
                || section.s + length <= section.s
                || length > available + 1e-7
                || (!temp && section.length.is_some())
            {
                return Err(map_error(format!(
                    "invalid length on road {id} section {i}"
                )));
            }
            for lane in section
                .left
                .iter()
                .chain(&section.right)
                .chain(&section.center)
            {
                if !ordered(lane.widths.iter().map(|p| p.s0))
                    || !ordered(lane.road_marks.iter().map(|m| m.s_offset))
                    || !ordered(lane.speeds.iter().map(|s| s.s_offset))
                    || lane
                        .speeds
                        .iter()
                        .any(|s| !s.mps.is_finite() || s.mps < 0. || s.s_offset >= length)
                {
                    return Err(map_error(format!(
                        "invalid width, marking or speed on road {id} section {i} lane {}",
                        lane.id
                    )));
                }
            }
        }
    }
    if let Some(layer) = &road.temporary_lanes {
        if !ordered(layer.lane_offsets.iter().map(|p| p.s0)) {
            return Err(map_error(format!(
                "invalid temporary offsets on road {}",
                road.id
            )));
        }
        validate_footprint(road, layer)?;
    }
    Ok(())
}

fn spans(layer: &LaneLayer, length: f64) -> impl Iterator<Item = (&LaneSection, f64)> {
    layer.lane_sections.iter().enumerate().map(move |(i, s)| {
        let end = s.length.map_or_else(
            || layer.lane_sections.get(i + 1).map_or(length, |n| n.s),
            |len| s.s + len,
        );
        (s, end)
    })
}

// Compare the two outer edges as cubic functions of the same road station.
// Include both layer offsets, lane knots and all interior extrema.
fn validate_footprint(road: &RoadSpec, layer: &LaneLayer) -> Result<(), CoreError> {
    let mut knots = vec![road.length];
    for (sections, offsets) in [
        (&road.lane_sections, &road.lane_offsets),
        (&layer.lane_sections, &layer.lane_offsets),
    ] {
        knots.extend(offsets.iter().map(|p| p.s0));
        for s in sections {
            knots.push(s.s);
            for lane in s.left.iter().chain(&s.right) {
                knots.extend(lane.widths.iter().map(|p| s.s + p.s0));
            }
        }
    }
    knots.extend(spans(layer, road.length).map(|(_, end)| end));
    knots.sort_by(f64::total_cmp);
    knots.dedup();
    let edge = |s: &LaneSection, offsets: &[CubicPoly], left: bool, station: f64| {
        let mut out = curve::coefficients(offsets, station);
        if !left {
            out = out.map(|x| -x);
        }
        for lane in if left { &s.left } else { &s.right } {
            let width = curve::coefficients(&lane.widths, station - s.s);
            for (v, w) in out.iter_mut().zip(width) {
                *v += w
            }
        }
        out
    };
    for (section, end) in spans(layer, road.length) {
        let start = knots.partition_point(|s| *s < section.s);
        for k in knots[start..].windows(2).take_while(|pair| pair[0] < end) {
            let s0 = k[0];
            let base = &road.lane_sections[road.lane_sections.partition_point(|s| s.s <= s0) - 1];
            for left in [false, true] {
                let a = edge(base, &road.lane_offsets, left, s0);
                let b = edge(section, &layer.lane_offsets, left, s0);
                let [a, b, c, d] = std::array::from_fn(|i| a[i] - b[i]);
                if !nonnegative(
                    CubicPoly {
                        s0,
                        a: a + 1e-6,
                        b,
                        c,
                        d,
                    },
                    k[1],
                ) {
                    return Err(map_error(format!(
                        "temporary lanes extend outside road {} in [{s0}, {}] m",
                        road.id, k[1]
                    )));
                }
            }
        }
    }
    Ok(())
}

impl RoadLayout {
    /// Select the temporary carriageway wherever a work zone is present.
    /// The authored layout, both layers and all alternative links remain intact.
    /// An overlay must start and end at permanent section boundaries.
    pub fn with_temporary_lanes(&self) -> Result<Self, CoreError> {
        self.validate_parameters()?;
        let mut result = self.clone();
        let mut selected = std::collections::BTreeMap::new();
        for road in &mut result.roads {
            let mask = if let Some(layer) = road.temporary_lanes.take() {
                if self.junctions.iter().any(|j| {
                    j.blocked_entries
                        .iter()
                        .flatten()
                        .any(|k| k.road_id == road.id)
                }) {
                    return Err(map_error(format!(
                        "road {} needs new movement permissions for the temporary layer",
                        road.id
                    )));
                }
                select_sections(road, &layer)?
            } else {
                vec![false; road.lane_sections.len()]
            };
            selected.insert(road.id.clone(), mask);
        }
        for r in &mut result.roads {
            let mask = &selected[&r.id];
            let adjacent = |link: &Option<RoadLinkTarget>| {
                let Some(link) = link
                    .as_ref()
                    .filter(|l| l.element_type == LinkElementType::Road)
                else {
                    return false;
                };
                selected.get(&link.element_id).is_some_and(|other| {
                    if link.contact_point == Some(ContactPoint::Start) {
                        other[0]
                    } else {
                        other[other.len() - 1]
                    }
                })
            };
            for (idx, s) in r.lane_sections.iter_mut().enumerate() {
                let before = if idx == 0 {
                    adjacent(&r.predecessor)
                } else {
                    mask[idx - 1]
                };
                let after = mask
                    .get(idx + 1)
                    .copied()
                    .unwrap_or_else(|| adjacent(&r.successor));
                for l in s.left.iter_mut().chain(&mut s.right).chain(&mut s.center) {
                    for (links, temp) in [(&mut l.predecessors, before), (&mut l.successors, after)]
                    {
                        if temp {
                            links.permanent = std::mem::take(&mut links.temporary)
                        } else if !links.temporary.is_empty() {
                            return Err(map_error(format!(
                                "road {} lane {} links to a missing temporary section",
                                r.id, l.id
                            )));
                        }
                    }
                }
            }
        }
        result.validate_parameters()?;
        Ok(result)
    }
}

fn select_sections(r: &mut RoadSpec, layer: &LaneLayer) -> Result<Vec<bool>, CoreError> {
    let mut active = Vec::new();
    let mut offsets = Vec::new();
    let mut mask = Vec::new();
    let base = &r.lane_sections;
    let mut cursor = 0.;
    let mut overlay = spans(layer, r.length).peekable();
    while cursor < r.length {
        let idx = base.partition_point(|s| s.s < cursor);
        let (section, end, temp, polys) =
            if let Some(&(s, end)) = overlay.peek().filter(|(s, _)| s.s == cursor) {
                if mask.last() != Some(&true) && base.get(idx).is_none_or(|b| b.s != cursor) {
                    return Err(map_error(format!(
                        "temporary lanes on {} start inside a permanent section at {cursor}",
                        r.id
                    )));
                }
                overlay.next();
                (s, end, true, &layer.lane_offsets)
            } else {
                let Some(s) = base.get(idx).filter(|s| s.s == cursor) else {
                    return Err(map_error(format!(
                        "temporary lanes on {} end inside a permanent section at {cursor}",
                        r.id
                    )));
                };
                let end = base.get(idx + 1).map_or(r.length, |n| n.s);
                if overlay.peek().is_some_and(|(t, _)| t.s < end) {
                    return Err(map_error(format!(
                        "temporary lanes on {} start inside a permanent section",
                        r.id
                    )));
                }
                (s, end, false, &r.lane_offsets)
            };
        let mut part = section.clone();
        part.length = None;
        active.push(part);
        // Restart the offset polynomial on every layer switch, even if no
        // offset is defined there (the previous layer may end far off-axis).
        if mask.last() != Some(&temp) {
            let [a, b, c, d] = curve::coefficients(polys, cursor);
            offsets.push(CubicPoly {
                s0: cursor,
                a,
                b,
                c,
                d,
            });
        }
        offsets.extend(
            polys
                .iter()
                .filter(|p| {
                    p.s0 >= cursor && p.s0 < end && (p.s0 != cursor || mask.last() == Some(&temp))
                })
                .copied(),
        );
        mask.push(temp);
        cursor = end;
    }
    r.lane_sections = active;
    r.lane_offsets = offsets;
    Ok(mask)
}
