//! Lane links follow increasing road s. The target layer is independent of
//! the layer containing the link and of the lane's travel direction.
mod boundaries;
mod selection;
mod slice;

use super::*;
use selection::{Mask, select_sections};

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
            for side in [&section.left, &section.right] {
                for (rank, lane) in side.iter().enumerate() {
                    if let Some(t) = lane.taper
                        && (rank == 0
                            || temp
                            || sections.len() != 1
                            || !t.wide.is_finite()
                            || !t.tip.is_finite()
                            || t.wide.min(t.tip) != 0.
                            || (t.wide.max(t.tip) - length).abs() > 1e-7
                            || (t.mode == TaperMode::Inner) != (lane.lane_type == "taper")
                            || (t.mode == TaperMode::Outer)
                                != (side[rank - 1].lane_type == "taper")
                            || lane.width_at(id, t.tip)? > 1e-7
                            || lane.width_at(id, t.wide)? <= 0.)
                    {
                        return Err(map_error(format!(
                            "invalid lane transition on road {id} lane {}",
                            lane.id
                        )));
                    }
                }
            }
            for lane in section
                .left
                .iter()
                .chain(&section.right)
                .chain(&section.center)
            {
                if !lane.properties.valid(length, lane.id == 0, temp) {
                    return Err(map_error(format!(
                        "invalid lane properties on road {id} section {i} lane {}",
                        lane.id
                    )));
                }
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
                let (margin, station) =
                    minimum(CubicPoly { s0, a, b, c, d }, k[1]).ok_or_else(|| {
                        map_error(format!(
                            "Non-finite lane edge on road {} at s={s0}",
                            road.id
                        ))
                    })?;
                if margin < -1e-6 - 1e-9 {
                    let side = if left { "left" } else { "right" };
                    return Err(map_error(format!(
                        "temporary lanes extend outside road {} by {:.6} m on the {side} at s={station} m in [{s0}, {}] m",
                        road.id, -margin, k[1]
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
    /// Each lane group selects its own layer. When an untouched group spans
    /// a boundary, retain its exact lateral profiles on both sides.
    pub fn with_temporary_lanes(&self) -> Result<Self, CoreError> {
        self.validate_geometry()?;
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
                vec![Mask::default(); road.lane_sections.len()]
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
                    return Mask::default();
                };
                selected
                    .get(&link.element_id)
                    .map_or_else(Mask::default, |other| {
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
                        temp.select_links(links, &r.id, l.id)?;
                    }
                }
            }
        }
        for road in &mut result.roads {
            selection::transitions(road, &selected[&road.id])?;
        }
        result.validate_geometry()?;
        Ok(result)
    }
}
