//! Optional, non-blocking design review. No speed inference from posted limits.
use crate::{RoadProject, invalid};
use movara_core::{CoreError, LaneKey};
use serde::Serialize;

/// Design standard used for the optional taper review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TaperProfile {
    #[serde(rename = "wuhan-2024")]
    Wuhan2024,
}

impl TaperProfile {
    pub fn reference(self) -> &'static str {
        match self {
            Self::Wuhan2024 => "DB 4201/T 702-2024 C.2.8.2",
        }
    }

    fn limits(self, design_kmh: u16) -> Result<(Option<f64>, f64), CoreError> {
        if design_kmh == 0 {
            return Err(invalid("Expected positive design speed in km/h"));
        }
        match self {
            Self::Wuhan2024 => {
                // Table C.2.4 has no minimum for some design speeds.
                let minimum = match design_kmh {
                    1..=40 => Some(25.),
                    60 => Some(60.),
                    80 => Some(85.),
                    100.. => Some(100.),
                    _ => None,
                };
                Ok((minimum, if design_kmh >= 60 { 40. } else { 20. }))
            }
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct TaperReview {
    pub lane: LaneKey,
    pub wide: f64,
    pub tip: f64,
    /// Measured on the authoring reference line, not the painted edge.
    pub station_span_m: f64,
    pub minimum_m: Option<f64>,
    pub shortfall_m: Option<f64>,
    pub marking_extension_m: f64,
}
impl RoadProject {
    /// Review authored tapers against an explicit design standard and speed.
    pub fn review_tapers(
        &self,
        road: &str,
        profile: TaperProfile,
        design_kmh: u16,
    ) -> Result<Vec<TaperReview>, CoreError> {
        let r = self
            .layout()
            .roads
            .iter()
            .find(|r| r.id == road)
            .ok_or_else(|| invalid("Unknown road"))?;
        let (minimum_m, marking_extension_m) = profile.limits(design_kmh)?;
        let mut checks = Vec::new();
        for (section_index, s) in r.lane_sections.iter().enumerate() {
            for l in s.left.iter().chain(&s.right) {
                for t in &l.tapers {
                    let station_span_m = (t.tip - t.wide).abs();
                    checks.push(TaperReview {
                        lane: LaneKey {
                            opposite: false,
                            road_id: r.id.clone(),
                            section_index,
                            lane_id: l.id,
                        },
                        wide: t.wide,
                        tip: t.tip,
                        station_span_m,
                        minimum_m,
                        shortfall_m: minimum_m.map(|m| (m - station_span_m).max(0.)),
                        marking_extension_m,
                    });
                }
            }
        }
        Ok(checks)
    }
}
