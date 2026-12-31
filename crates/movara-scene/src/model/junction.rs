use super::*;
use std::collections::BTreeSet;
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApproachControl {
    Stop,
    Yield,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApproachSign {
    pub road: String,
    #[serde(default)]
    pub visit: usize,
    /// Sign of the incoming lane ID in reference direction.
    pub side: i32,
    pub sign: ApproachControl,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JunctionControl {
    Uncontrolled,
    Approaches {
        signs: Vec<ApproachSign>,
    },
    Signals,
    AllStop,
    /// All incoming lanes of this source road give way to the other road.
    Yield {
        road: String,
    },
}

/// Distances in metres, shared by the arms of a generated junction.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JunctionGeometry {
    /// Second stop line on dedicated near-side left turns, measured from the cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub left_wait_m: Option<f64>,
    /// Draw the through divider around a centre island on this approach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub through_guide: Option<bool>,
    /// Fit raised planters in available corner space at this junction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub corner_plantings: Option<bool>,
    /// Keep-clear radius at the junction centre. Applies to the whole junction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub island_radius: Option<f64>,
    /// Extra clearance beyond the widest carriageway before angle correction.
    pub clearance: f64,
    /// From the junction boundary to the nearest crosswalk edge.
    pub crossing_offset: f64,
    /// From the upstream crosswalk edge (or junction boundary) to the stop line.
    pub stop_gap: f64,
}

impl Default for JunctionGeometry {
    fn default() -> Self {
        Self {
            left_wait_m: None,
            through_guide: None,
            corner_plantings: None,
            island_radius: None,
            clearance: 6.,
            crossing_offset: 0.5,
            stop_gap: 1.,
        }
    }
}

impl JunctionGeometry {
    pub(crate) fn validate(self) -> Result<(), CoreError> {
        if self.left_wait_m.is_some_and(|s| !(8.0..=25.).contains(&s)) {
            return Err(invalid("Use an 8–25 m left-turn waiting area"));
        }
        if !(2.0..=60.).contains(&self.clearance)
            || !(0.0..=20.).contains(&self.crossing_offset)
            || !(0.5..=20.).contains(&self.stop_gap)
        {
            return Err(invalid(
                "Use 2–60 m clearance, 0–20 m crosswalk offset and 0.5–20 m stop gap",
            ));
        }
        Ok(())
    }
}

/// Geometry of one incoming arm, addressed independently of compiled cuts.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApproachLayout {
    pub road: String,
    #[serde(default)]
    pub visit: usize,
    pub side: i32,
    pub geometry: JunctionGeometry,
    pub crossing: Option<f64>,
}
/// Additional movement between signed lanes on authored road axes.
/// Lane numbers follow each axis even when the compiled road has been split.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MovementRule {
    /// Passage along each source axis at this junction, in reference order.
    #[serde(default)]
    pub visits: [usize; 2],
    pub from: String,
    pub lane: i32,
    pub to: String,
    pub target: i32,
}

/// Cubic control distances from the source and destination along the lane tangents.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MovementCurve {
    pub link: MovementRule,
    pub handles: [f64; 2],
    /// Signed lateral displacement at the midpoint, positive to the left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub mid_offset: Option<f64>,
    /// Short broken centre marking within a broad cycle turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-export", ts(as = "Option<bool>", optional))]
    pub cycle_divider: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct JunctionSettings {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approaches: Vec<ApproachLayout>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<MovementCurve>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub links: BTreeSet<MovementRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<JunctionGeometry>,
    pub control: Option<JunctionControl>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub prohibited: BTreeSet<String>,
}
