//! Fixed-time stages over approach heads, dedicated left heads and pedestrian axes.
use super::*;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalStage {
    pub green_s: f64,
    /// North, south, east and west. Includes shared turn lanes.
    pub through: [bool; 4],
    /// Dedicated left lanes in the same order.
    pub left: [bool; 4],
    /// North-south and east-west.
    pub walk: [bool; 2],
    /// Individual heads held red within a released approach group.
    #[serde(default)]
    pub held_lanes: Vec<crate::LaneKey>,
}

fn invalid(reason: impl Into<String>) -> CoreError {
    CoreError::InvalidParameter {
        field: "stages".into(),
        reason: reason.into(),
    }
}

impl SignalStage {
    fn validate(&self, index: usize, minimum: f64) -> Result<(), CoreError> {
        bounded("green_s", self.green_s, minimum, 90.)?;
        let error = |reason: &str| invalid(format!("stage {}: {reason}", index + 1));
        let motor = |axis: usize| (axis * 2..axis * 2 + 2).any(|i| self.through[i] || self.left[i]);
        if !motor(0) && !motor(1) && !self.walk.contains(&true) {
            return Err(error("empty release"));
        }
        if motor(0) && motor(1) {
            return Err(error("perpendicular approaches"));
        }
        for i in 0..4 {
            if self.left[i] && self.through[i ^ 1] {
                return Err(error("opposing through and protected left"));
            }
            if self.left[i] && self.walk.contains(&true) || self.through[i] && self.walk[1 - i / 2]
            {
                return Err(error("conflicting walk signal"));
            }
        }
        Ok(())
    }
}

impl JunctionTiming {
    pub(super) fn validate_program(&self) -> Result<(), CoreError> {
        if self.phasing_scheme != PhasingScheme::Custom {
            return if self.stages.is_empty() {
                Ok(())
            } else {
                Err(invalid("select custom phasing before adding stages"))
            };
        }
        if self.phase_order.is_some() || !(2..=8).contains(&self.stages.len()) {
            return Err(invalid(
                "provide 2 to 8 stages in order without phase_order",
            ));
        }
        for (index, stage) in self.stages.iter().enumerate() {
            stage.validate(index, self.min_green_s)?;
        }
        Ok(())
    }

    /// Check service coverage against the compiled lanes, including changes to turn restrictions.
    pub fn validate_coverage(&self, net: &crate::RoadNetwork, id: u64) -> Result<(), CoreError> {
        if self.phasing_scheme != PhasingScheme::Custom {
            return Ok(());
        }
        for (n, stage) in self.stages.iter().enumerate() {
            let mut seen = std::collections::HashSet::new();
            for key in &stage.held_lanes {
                let Some(lane) = net.driving_lanes.iter().find(|l| {
                    l.signal_junction_id == Some(id)
                        && &l.key == key
                        && l.signal_group.is_some()
                        && !l.bicycle_only
                }) else {
                    return Err(invalid(format!(
                        "stage {}: unknown signal lane {}:{}",
                        n + 1,
                        key.road_id,
                        key.lane_id
                    )));
                };
                let released = lane.approach_direction.is_some_and(|a| {
                    if lane.left_turn_only {
                        stage.left[a.index()]
                    } else {
                        stage.through[a.index()]
                    }
                });
                if !released || !seen.insert(key) {
                    return Err(invalid(format!("stage {}: invalid lane selection", n + 1)));
                }
            }
            if !stage.held_lanes.is_empty()
                && !stage.walk.contains(&true)
                && !net.driving_lanes.iter().any(|l| {
                    l.signal_junction_id == Some(id)
                        && !l.bicycle_only
                        && !seen.contains(&l.key)
                        && l.approach_direction.is_some_and(|a| {
                            if l.left_turn_only {
                                stage.left[a.index()]
                            } else {
                                stage.through[a.index()]
                            }
                        })
                })
            {
                return Err(invalid(format!("stage {}: empty release", n + 1)));
            }
        }
        for crossing in net
            .view
            .crosswalks
            .iter()
            .filter(|c| c.signal_junction_id == Some(id))
        {
            let axis = usize::from(crossing.signal_group == SignalGroup::EastWest);
            if !self.stages.iter().any(|s| s.walk[axis]) {
                return Err(invalid(if axis == 0 {
                    "missing north-south walk signal"
                } else {
                    "missing east-west walk signal"
                }));
            }
        }
        for lane in net
            .driving_lanes
            .iter()
            .filter(|l| l.signal_junction_id == Some(id) && l.signal_group.is_some())
        {
            let approach = lane
                .approach_direction
                .ok_or_else(|| invalid("unknown approach"))?;
            let served = self.stages.iter().any(|s| {
                let mask = if lane.left_turn_only {
                    s.left
                } else {
                    s.through
                };
                mask[approach.index()] && !s.held_lanes.contains(&lane.key)
            });
            if !served {
                return Err(invalid(format!(
                    "missing green for {approach:?} {} ({}:{})",
                    if lane.left_turn_only {
                        "left"
                    } else {
                        "through"
                    },
                    lane.key.road_id,
                    lane.key.lane_id
                )));
            }
        }
        Ok(())
    }

    pub(super) fn check_override(&self, mode: JunctionSignalOverride) -> Result<(), CoreError> {
        if self.phasing_scheme == PhasingScheme::Custom && mode.target().is_some() {
            return Err(invalid(
                "custom programs support automatic control or all red",
            ));
        }
        Ok(())
    }
}

impl JunctionState {
    pub(super) fn stage(&self) -> Option<&SignalStage> {
        self.timing.stages.get(self.stage_index)
    }
    pub(super) fn stage_color(&self, enabled: bool) -> SignalColor {
        match (enabled, self.phase) {
            (true, CustomGreen) => SignalColor::Green,
            (true, CustomYellow) => SignalColor::Yellow,
            _ => SignalColor::Red,
        }
    }
    pub(super) fn stage_lamps(&self, left: bool) -> [SignalColor; 4] {
        let Some(s) = self.stage() else {
            return [SignalColor::Red; 4];
        };
        let mask = if left { s.left } else { s.through };
        mask.map(|on| self.stage_color(on))
    }
}
