use movara_core::LaneKey;
#[derive(Clone, Debug, PartialEq)]
pub struct RoadSpan {
    pub road: String,
    pub first_section: usize,
    pub start: f64,
    pub end: f64,
    /// A generated corner belongs to its first road at one endpoint.
    pub bend: bool,
    pub(crate) reversed: bool,
    pub(crate) approaches: [Option<movara_core::road_layout::ApproachKey>; 2],
    // (compiled, authored) driving lane counts at a narrowed curb.
    pub(crate) curbs: [Option<(i32, i32)>; 2],
}

impl RoadSpan {
    pub(crate) fn straight(road: String, start: f64, end: f64) -> Self {
        Self {
            road,
            first_section: 0,
            start,
            end,
            bend: false,
            reversed: false,
            approaches: [None, None],
            curbs: [None; 2],
        }
    }
    /// A corner shares the owner's endpoint and curb identities. The other
    /// end of that owner may touch a junction, which the corner never does.
    pub(crate) fn corner(&self, reversed: bool) -> Self {
        let station = if reversed { self.start } else { self.end };
        Self {
            road: self.road.clone(),
            first_section: self.first_section,
            start: station,
            end: station,
            bend: true,
            reversed,
            curbs: self.curbs,
            approaches: [None, None],
        }
    }

    pub fn station(&self, local: f64) -> f64 {
        if self.bend {
            self.start
        } else {
            self.start + local
        }
    }
    pub(crate) fn origin(&self, key: &LaneKey, mark: bool) -> LaneKey {
        let mut id = if self.reversed {
            -key.lane_id
        } else {
            key.lane_id
        };
        if let Some((active, original)) = self.curbs[usize::from(id > 0)] {
            // The sidewalk and the curb marking belong to different lanes.
            let rank = active + i32::from(!mark);
            if id.unsigned_abs() == rank as u32 {
                id = id.signum() * (original + i32::from(!mark));
            }
        }
        LaneKey {
            opposite: key.opposite,
            road_id: self.road.clone(),
            section_index: self.first_section + key.section_index,
            lane_id: id,
        }
    }
}
