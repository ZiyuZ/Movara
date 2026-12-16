//! Lane properties in increasing lane section station, independent of travel direction.
use super::*;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LaneProperties {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<LaneMaterial>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub heights: Vec<LaneHeight>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub access: Vec<LaneAccess>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<LaneRule>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneMaterial {
    pub s_offset: f64,
    pub surface: Option<String>,
    pub friction: f64,
    pub roughness: Option<f64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneHeight {
    pub s_offset: f64,
    pub inner: f64,
    pub outer: f64,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneRule {
    pub s_offset: f64,
    pub value: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneAccess {
    pub s_offset: f64,
    pub allow: bool,
    pub participants: Vec<String>,
}
impl LaneAccess {
    fn permits(&self, participant: &str) -> bool {
        self.allow
            == self
                .participants
                .iter()
                .any(|v| v == participant && v != "none")
    }
}

impl LaneProperties {
    pub fn is_empty(&self) -> bool {
        self.access.is_empty()
            && self.materials.is_empty()
            && self.heights.is_empty()
            && self.rules.is_empty()
    }
    pub fn material_at(&self, ds: f64) -> Option<&LaneMaterial> {
        self.materials.iter().rev().find(|v| v.s_offset <= ds)
    }
    pub fn height_at(&self, ds: f64) -> Option<LaneHeight> {
        self.height_and_rate(ds, ds).map(|v| v.0)
    }

    // Interpolate curb ramps along the road, then between the two lane edges.
    // A section end can be an explicit height knot.
    pub(super) fn height_and_rate(&self, ds: f64, side: f64) -> Option<(LaneHeight, f64)> {
        let i = self.heights.partition_point(|v| v.s_offset <= side);
        let a = self.heights.get(i.checked_sub(1)?)?;
        let mut height = LaneHeight { s_offset: ds, ..*a };
        let Some(b) = self.heights.get(i) else {
            return Some((height, 0.));
        };
        let span = b.s_offset - a.s_offset;
        let inner = (b.inner - a.inner) / span;
        let outer = (b.outer - a.outer) / span;
        height.inner += inner * (ds - a.s_offset);
        height.outer += outer * (ds - a.s_offset);
        Some((height, 0.5 * (inner + outer)))
    }
    /// Check every restriction from the first station through the last, including both ends.
    pub fn permits(&self, participant: &str, start: f64, end: f64) -> bool {
        let lo = start.min(end);
        let hi = start.max(end);
        for rule in self.access.iter().rev().filter(|r| r.s_offset <= hi) {
            if !rule.permits(participant) {
                return false;
            }
            if rule.s_offset <= lo {
                break;
            }
        }
        true
    }
    pub(super) fn valid(&self, length: f64, center: bool, temporary: bool) -> bool {
        let station = |v: f64| v < length;
        let participant = |v: &String| {
            matches!(
                v.as_str(),
                "simulator"
                    | "autonomousTraffic"
                    | "pedestrian"
                    | "passengerCar"
                    | "bus"
                    | "delivery"
                    | "emergency"
                    | "taxi"
                    | "throughTraffic"
                    | "truck"
                    | "bicycle"
                    | "motorcycle"
                    | "none"
                    | "trucks"
                    | "HOV"
            )
        };
        (!center || self.is_empty())
            && (!temporary || (self.heights.is_empty() && self.materials.is_empty()))
            && ordered(self.access.iter().map(|v| v.s_offset))
            && ordered(self.heights.iter().map(|v| v.s_offset))
            && ordered(self.materials.iter().map(|v| v.s_offset))
            && ordered(self.rules.iter().map(|v| v.s_offset))
            && self
                .heights
                .iter()
                .all(|v| v.s_offset <= length + 1e-7 && v.inner.is_finite() && v.outer.is_finite())
            && self.materials.iter().all(|v| {
                station(v.s_offset)
                    && v.friction.is_finite()
                    && v.friction >= 0.
                    && v.roughness.is_none_or(|r| r.is_finite() && r >= 0.)
            })
            && self.rules.iter().all(|v| station(v.s_offset))
            && self.access.iter().all(|v| {
                station(v.s_offset)
                    && !v.participants.is_empty()
                    && v.participants.iter().all(participant)
            })
    }

    /// Keep the value active at the cut, then rebase all changes inside the new section.
    pub fn clip(&mut self, start: f64, end: f64) {
        fn steps<T>(values: &mut Vec<T>, start: f64, end: f64, at: impl Fn(&mut T) -> &mut f64) {
            let mut covered = false;
            for v in values.iter_mut().rev() {
                let s = at(v);
                if *s <= start && !covered {
                    covered = true;
                    *s = start;
                }
            }
            values.retain_mut(|v| {
                let s = at(v);
                let keep = *s >= start && *s < end;
                *s -= start;
                keep
            });
        }
        let first = self.height_at(start);
        let last = self
            .height_at(end)
            .filter(|_| self.heights.last().is_some_and(|v| v.s_offset >= end));
        self.heights
            .retain(|v| v.s_offset > start && v.s_offset < end);
        if let Some(h) = first {
            self.heights.insert(0, h);
        }
        if let Some(h) = last {
            self.heights.push(h);
        }
        for h in &mut self.heights {
            h.s_offset -= start;
        }
        steps(&mut self.materials, start, end, |v| &mut v.s_offset);
        steps(&mut self.access, start, end, |v| &mut v.s_offset);
        steps(&mut self.rules, start, end, |v| &mut v.s_offset);
    }
}
