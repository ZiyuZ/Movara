//! Optional, non-blocking design review. No speed inference from posted limits.
use crate::{RoadProject, invalid};
use movara_core::{CoreError, LaneKey};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct TaperCheck {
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
    /// Screening against DB 4201/T 702-2024 C.2.8.2, table C.2.4. A missing
    /// minimum means the specified speed was not tabulated.
    pub fn check_wuhan_tapers(
        &self,
        road: &str,
        design_kmh: u16,
    ) -> Result<Vec<TaperCheck>, CoreError> {
        let r = self
            .layout()
            .roads
            .iter()
            .find(|r| r.id == road)
            .ok_or_else(|| invalid("Unknown road"))?;
        let minimum_m = match design_kmh {
            0 => return Err(invalid("Expected positive design speed in km/h")),
            1..=40 => Some(25.),
            60 => Some(60.),
            80 => Some(85.),
            100.. => Some(100.),
            _ => None,
        };
        let mut checks = Vec::new();
        for (section_index, s) in r.lane_sections.iter().enumerate() {
            for l in s.left.iter().chain(&s.right) {
                for t in &l.tapers {
                    let station_span_m = (t.tip - t.wide).abs();
                    checks.push(TaperCheck {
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
                        marking_extension_m: if design_kmh >= 60 { 40. } else { 20. },
                    });
                }
            }
        }
        Ok(checks)
    }
}
