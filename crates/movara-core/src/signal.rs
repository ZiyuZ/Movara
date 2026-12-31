//! Signal states shared by road networks and session snapshots.

mod program;
pub use program::SignalStage;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Signal phase group.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SignalGroup {
    NorthSouth,
    EastWest,
}

/// Signal lamp color.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SignalColor {
    Green,
    Yellow,
    Red,
}

/// Snapshot of signal colors at the current tick.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalSnapshot {
    pub north_south: SignalColor,
    pub east_west: SignalColor,
}

use std::collections::BTreeMap;

use crate::error::{CoreError, ensure_finite};

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalControlStrategy {
    #[default]
    FixedTime,
    Actuated,
    GreenWave,
    MaxPressure,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressionAxis {
    #[default]
    X,
    Y,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SignalControllerConfig {
    pub strategy: SignalControlStrategy,
    pub min_green_s: f64,
    pub max_green_s: f64,
    pub yellow_s: f64,
    pub all_red_s: f64,
    pub gap_out_s: f64,
    pub progression_speed_mps: f64,
    pub progression_axis: ProgressionAxis,
    pub rtor_speed_mps: f64,
    pub rtor_stop_speed_mps: f64,
    pub rtor_min_ped_gap_m: f64,
}

impl Default for SignalControllerConfig {
    fn default() -> Self {
        Self {
            strategy: SignalControlStrategy::FixedTime,
            min_green_s: 4.0,
            max_green_s: 30.0,
            yellow_s: 3.0,
            all_red_s: 1.0,
            gap_out_s: 2.0,
            progression_speed_mps: 13.89,
            progression_axis: ProgressionAxis::X,
            rtor_speed_mps: 4.5,
            rtor_stop_speed_mps: 2.0,
            rtor_min_ped_gap_m: 12.0,
        }
    }
}

fn bounded(field: &str, value: f64, min: f64, max: f64) -> Result<(), CoreError> {
    ensure_finite(field, value)?;
    if !(min..=max).contains(&value) {
        return Err(CoreError::InvalidParameter {
            field: field.to_owned(),
            reason: format!("must be in [{min}, {max}]"),
        });
    }
    Ok(())
}

impl SignalControllerConfig {
    pub fn validate(self) -> Result<(), CoreError> {
        bounded("min_green_s", self.min_green_s, 4.0, 90.0)?;
        bounded("max_green_s", self.max_green_s, self.min_green_s, 90.0)?;
        bounded("yellow_s", self.yellow_s, 1.0, 8.0)?;
        bounded("all_red_s", self.all_red_s, 0.0, 5.0)?;
        bounded(
            "gap_out_s",
            self.gap_out_s,
            f64::MIN_POSITIVE,
            self.max_green_s,
        )?;
        bounded(
            "progression_speed_mps",
            self.progression_speed_mps,
            1.0,
            90.0,
        )?;
        bounded("rtor_speed_mps", self.rtor_speed_mps, 1.5, 10.0)?;
        bounded("rtor_stop_speed_mps", self.rtor_stop_speed_mps, 0.3, 5.0)?;
        bounded("rtor_min_ped_gap_m", self.rtor_min_ped_gap_m, 4.0, 25.0)
    }

    fn adaptive(self) -> bool {
        matches!(
            self.strategy,
            SignalControlStrategy::Actuated | SignalControlStrategy::MaxPressure
        )
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhasingScheme {
    #[default]
    TwoPhase,
    ProtectedLeft,
    SplitApproach,
    Custom,
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ApproachDirection {
    North,
    South,
    East,
    West,
}

impl ApproachDirection {
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::North => 0,
            Self::South => 1,
            Self::East => 2,
            Self::West => 3,
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JunctionTiming {
    /// A visible two-digit display for scheduled signal stages.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(optional))]
    pub countdown: Option<bool>,
    pub min_green_s: f64,
    pub ns_green_s: f64,
    pub ew_green_s: f64,
    pub yellow_s: f64,
    pub all_red_s: f64,
    pub offset_s: f64,
    pub phasing_scheme: PhasingScheme,
    /// Each green occurs once. Yellow and clearance intervals are implicit.
    pub phase_order: Option<PhaseOrder>,
    #[cfg_attr(feature = "ts-export", ts(as = "Vec<SignalStage>"))]
    pub stages: Arc<[SignalStage]>,
    pub south_green_s: Option<f64>,
    pub west_green_s: Option<f64>,
    pub ns_left_green_s: f64,
    pub ew_left_green_s: f64,
    pub right_turn_on_red: bool,
}

impl Default for JunctionTiming {
    fn default() -> Self {
        Self {
            countdown: None,
            min_green_s: 4.0,
            ns_green_s: 14.0,
            ew_green_s: 14.0,
            yellow_s: 3.0,
            all_red_s: 1.0,
            offset_s: 0.0,
            phasing_scheme: PhasingScheme::TwoPhase,
            phase_order: None,
            stages: Arc::default(),
            south_green_s: None,
            west_green_s: None,
            ns_left_green_s: 8.0,
            ew_left_green_s: 8.0,
            right_turn_on_red: true,
        }
    }
}

impl JunctionTiming {
    pub fn validate(&self) -> Result<(), CoreError> {
        bounded("min_green_s", self.min_green_s, 4.0, 90.0)?;
        bounded("ns_green_s", self.ns_green_s, self.min_green_s, 90.0)?;
        bounded("ew_green_s", self.ew_green_s, self.min_green_s, 90.0)?;
        bounded("ns_left_green_s", self.ns_left_green_s, 3.0, 60.0)?;
        bounded("ew_left_green_s", self.ew_left_green_s, 3.0, 60.0)?;
        bounded("yellow_s", self.yellow_s, 1.0, 8.0)?;
        bounded("all_red_s", self.all_red_s, 0.0, 5.0)?;
        for (field, seconds) in [
            ("south_green_s", self.south_green_s),
            ("west_green_s", self.west_green_s),
        ] {
            if let Some(seconds) = seconds {
                bounded(field, seconds, self.min_green_s, 90.)?;
            }
        }
        self.validate_program()?;
        if let Some(order) = self.phase_order {
            let expected = self.phasing_scheme.default_order();
            if order.greens().len() != expected.greens().len()
                || expected
                    .greens()
                    .iter()
                    .any(|g| !order.greens().contains(g))
            {
                return Err(CoreError::InvalidParameter {
                    field: "phase_order".into(),
                    reason: "expected each green of the selected scheme exactly once".into(),
                });
            }
        }
        ensure_finite("offset_s", self.offset_s)?;
        Ok(())
    }

    /// A full fixed-time program in phase order, before the clock offset.
    /// Each snapshot starts at the beginning of an interval, including zero-length clearances.
    pub fn fixed_program(
        self,
        id: u64,
        center: crate::Vec3,
    ) -> Result<Vec<JunctionSignalSnapshot>, CoreError> {
        let mut controller =
            JunctionSignalController::new_with_elevation([(id, center.x, center.y, center.z)]);
        self.validate()?;
        let state = controller.junction_mut(id)?;
        state.timing = self.clone();
        state.enter(self.first_green());
        let mut program = Vec::with_capacity(self.interval_count());
        for _ in 0..self.interval_count() {
            let mut snapshot = controller.snapshots().remove(0);
            let state = controller.junction_mut(id)?;
            snapshot.remaining_s = Some(state.fixed_duration());
            program.push(snapshot);
            state.enter(self.next(state.phase));
        }
        Ok(program)
    }

    fn interval_count(&self) -> usize {
        if self.stages.is_empty() {
            self.phasing_scheme.default_order().greens().len() * 3
        } else {
            self.stages.len() * 3
        }
    }
    fn order(&self) -> PhaseOrder {
        self.phase_order
            .unwrap_or_else(|| self.phasing_scheme.default_order())
    }

    fn first_green(&self) -> JunctionPhase {
        if self.stages.is_empty() {
            self.order().greens()[0]
        } else {
            CustomGreen
        }
    }

    fn green_seconds(&self, index: usize) -> f64 {
        match index {
            0 | 4 => self.ns_green_s,
            1 => self.ns_left_green_s,
            2 | 6 => self.ew_green_s,
            3 => self.ew_left_green_s,
            5 => self.south_green_s.unwrap_or(self.ns_green_s),
            7 => self.west_green_s.unwrap_or(self.ew_green_s),
            _ => unreachable!(),
        }
    }

    fn cycle(&self) -> f64 {
        if self.stages.is_empty() {
            self.duration_before(None)
        } else {
            self.stage_start(self.stages.len())
        }
    }
    fn stage_start(&self, index: usize) -> f64 {
        self.stages
            .iter()
            .take(index)
            .map(|s| s.green_s + self.yellow_s + self.all_red_s)
            .sum()
    }
    fn phase_start(&self, phase: JunctionPhase) -> f64 {
        self.duration_before(Some(phase))
    }

    fn duration_before(&self, until: Option<JunctionPhase>) -> f64 {
        self.order()
            .greens()
            .iter()
            .take_while(|&&g| Some(g) != until)
            .map(|green| {
                self.green_seconds(green.green_index().unwrap()) + self.yellow_s + self.all_red_s
            })
            .sum()
    }

    fn next(&self, phase: JunctionPhase) -> JunctionPhase {
        match phase {
            CustomGreen => return CustomYellow,
            CustomYellow => return AllRedToCustom,
            AllRedToCustom => return CustomGreen,
            _ => {}
        }
        if let Some(index) = phase.green_index() {
            return STAGES[index][1];
        }
        let order = self.order();
        let greens = order.greens();
        let [green, _, _] = *STAGES.iter().find(|stage| stage.contains(&phase)).unwrap();
        let current = greens.iter().position(|&g| g == green);
        // A scheme change can retire the current green. Finish its clearance first.
        if phase.is_all_red() {
            return current.map_or(greens[0], |i| greens[i]);
        }
        let next = current.map_or(0, |i| (i + 1) % greens.len());
        STAGES[greens[next].green_index().unwrap()][2]
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PhaseOrder {
    Two([JunctionPhase; 2]),
    Four([JunctionPhase; 4]),
}
impl PhaseOrder {
    fn greens(&self) -> &[JunctionPhase] {
        match self {
            Self::Two(g) => g,
            Self::Four(g) => g,
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JunctionPhase {
    CustomGreen,
    CustomYellow,
    AllRedToCustom,
    NorthSouthGreen,
    NorthSouthYellow,
    AllRedToNorthSouthLeft,
    NorthSouthLeftGreen,
    NorthSouthLeftYellow,
    AllRedToEastWest,
    EastWestGreen,
    EastWestYellow,
    AllRedToEastWestLeft,
    EastWestLeftGreen,
    EastWestLeftYellow,
    AllRedToNorthSouth,
    AllRedToNorthApproach,
    NorthApproachGreen,
    NorthApproachYellow,
    AllRedToSouthApproach,
    SouthApproachGreen,
    SouthApproachYellow,
    AllRedToEastApproach,
    EastApproachGreen,
    EastApproachYellow,
    AllRedToWestApproach,
    WestApproachGreen,
    WestApproachYellow,
}

use JunctionPhase::*;

// Green, its yellow, and the clearance leading into that green. Row = demand index.
const STAGES: [[JunctionPhase; 3]; 8] = [
    [NorthSouthGreen, NorthSouthYellow, AllRedToNorthSouth],
    [
        NorthSouthLeftGreen,
        NorthSouthLeftYellow,
        AllRedToNorthSouthLeft,
    ],
    [EastWestGreen, EastWestYellow, AllRedToEastWest],
    [EastWestLeftGreen, EastWestLeftYellow, AllRedToEastWestLeft],
    [
        NorthApproachGreen,
        NorthApproachYellow,
        AllRedToNorthApproach,
    ],
    [
        SouthApproachGreen,
        SouthApproachYellow,
        AllRedToSouthApproach,
    ],
    [EastApproachGreen, EastApproachYellow, AllRedToEastApproach],
    [WestApproachGreen, WestApproachYellow, AllRedToWestApproach],
];
impl PhasingScheme {
    fn default_order(self) -> PhaseOrder {
        match self {
            Self::Custom => unreachable!("custom stages carry their own order"),
            Self::TwoPhase => PhaseOrder::Two([NorthSouthGreen, EastWestGreen]),
            Self::ProtectedLeft => PhaseOrder::Four([
                NorthSouthGreen,
                NorthSouthLeftGreen,
                EastWestGreen,
                EastWestLeftGreen,
            ]),
            Self::SplitApproach => PhaseOrder::Four([
                NorthApproachGreen,
                SouthApproachGreen,
                EastApproachGreen,
                WestApproachGreen,
            ]),
        }
    }
}

impl JunctionPhase {
    fn is_green(self) -> bool {
        self == CustomGreen || self.green_index().is_some()
    }
    fn green_index(self) -> Option<usize> {
        STAGES.iter().position(|stage| stage[0] == self)
    }

    fn is_all_red(self) -> bool {
        matches!(
            self,
            AllRedToCustom
                | AllRedToNorthSouthLeft
                | AllRedToEastWest
                | AllRedToEastWestLeft
                | AllRedToNorthSouth
                | AllRedToNorthApproach
                | AllRedToSouthApproach
                | AllRedToEastApproach
                | AllRedToWestApproach
        )
    }

    fn colors(self) -> SignalSnapshot {
        use SignalColor::*;
        let (north_south, east_west) = match self {
            NorthSouthGreen => (Green, Red),
            NorthSouthYellow => (Yellow, Red),
            EastWestGreen => (Red, Green),
            EastWestYellow => (Red, Yellow),
            _ => (Red, Red),
        };
        SignalSnapshot {
            north_south,
            east_west,
        }
    }

    fn left_colors(self) -> (SignalColor, SignalColor) {
        use SignalColor::*;
        match self {
            NorthSouthLeftGreen => (Green, Red),
            NorthSouthLeftYellow => (Yellow, Red),
            EastWestLeftGreen => (Red, Green),
            EastWestLeftYellow => (Red, Yellow),
            _ => (Red, Red),
        }
    }

    fn approach_colors(self) -> [SignalColor; 4] {
        use SignalColor::*;
        match self {
            NorthSouthGreen => [Green, Green, Red, Red],
            NorthSouthYellow => [Yellow, Yellow, Red, Red],
            EastWestGreen => [Red, Red, Green, Green],
            EastWestYellow => [Red, Red, Yellow, Yellow],
            NorthApproachGreen => [Green, Red, Red, Red],
            NorthApproachYellow => [Yellow, Red, Red, Red],
            SouthApproachGreen => [Red, Green, Red, Red],
            SouthApproachYellow => [Red, Yellow, Red, Red],
            EastApproachGreen => [Red, Red, Green, Red],
            EastApproachYellow => [Red, Red, Yellow, Red],
            WestApproachGreen => [Red, Red, Red, Green],
            WestApproachYellow => [Red, Red, Red, Yellow],
            _ => [Red, Red, Red, Red],
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JunctionSignalOverride {
    #[default]
    Auto,
    HoldNorthSouthGreen,
    HoldNorthSouthLeftGreen,
    HoldEastWestGreen,
    HoldEastWestLeftGreen,
    HoldNorthApproachGreen,
    HoldSouthApproachGreen,
    HoldEastApproachGreen,
    HoldWestApproachGreen,
    HoldAllRed,
}

impl JunctionSignalOverride {
    fn target(self) -> Option<JunctionPhase> {
        match self {
            Self::HoldNorthSouthGreen => Some(NorthSouthGreen),
            Self::HoldNorthSouthLeftGreen => Some(NorthSouthLeftGreen),
            Self::HoldEastWestGreen => Some(EastWestGreen),
            Self::HoldEastWestLeftGreen => Some(EastWestLeftGreen),
            Self::HoldNorthApproachGreen => Some(NorthApproachGreen),
            Self::HoldSouthApproachGreen => Some(SouthApproachGreen),
            Self::HoldEastApproachGreen => Some(EastApproachGreen),
            Self::HoldWestApproachGreen => Some(WestApproachGreen),
            _ => None,
        }
    }
}

/// Observations ordered north/south, then east/west, plus optional per-approach counts.
#[derive(Debug, Default, Clone, Copy)]
pub struct JunctionDemand {
    pub queued: [u32; 2],
    pub approaching: [bool; 2],
    pub downstream: [f64; 2],
    pub left_queued: [u32; 2],
    pub left_approaching: [bool; 2],
    pub left_downstream: [f64; 2],
    pub approach_queued: [u32; 4],
    pub approach_approaching: [bool; 4],
    pub approach_downstream: [f64; 4],
}

impl JunctionDemand {
    pub(crate) fn observe_approach(&mut self, group: SignalGroup, distance: f64, speed: f64) {
        if (0.0..=35.0).contains(&distance) {
            let direction = usize::from(group == SignalGroup::EastWest);
            self.approaching[direction] = true;
            if speed < 1.5 {
                self.queued[direction] += 1;
            }
        }
    }

    pub(crate) fn observe_left_approach(&mut self, group: SignalGroup, distance: f64, speed: f64) {
        if (0.0..=35.0).contains(&distance) {
            let direction = usize::from(group == SignalGroup::EastWest);
            self.left_approaching[direction] = true;
            if speed < 1.5 {
                self.left_queued[direction] += 1;
            }
        }
    }

    pub(crate) fn observe_approach_direction(
        &mut self,
        approach: ApproachDirection,
        distance: f64,
        speed: f64,
    ) {
        if (0.0..=35.0).contains(&distance) {
            let index = approach.index();
            self.approach_approaching[index] = true;
            if speed < 1.5 {
                self.approach_queued[index] += 1;
            }
        }
    }
}

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionSignalSnapshot {
    pub junction_id: u64,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub z: f64,
    pub phasing_scheme: PhasingScheme,
    pub north_south: SignalColor,
    pub east_west: SignalColor,
    pub walk_north_south: SignalColor,
    pub walk_east_west: SignalColor,
    pub north_south_left: SignalColor,
    pub east_west_left: SignalColor,
    pub north_approach: SignalColor,
    pub south_approach: SignalColor,
    pub east_approach: SignalColor,
    pub west_approach: SignalColor,
    pub phase: JunctionPhase,
    pub stage_index: Option<usize>,
    pub approach_left: [SignalColor; 4],
    /// Seconds until the scheduled transition. Held phases have no countdown.
    pub remaining_s: Option<f64>,
    pub timing: JunctionTiming,
    pub override_mode: JunctionSignalOverride,
    pub ns_queue: u32,
    pub ew_queue: u32,
    pub ns_left_queue: usize,
    pub ew_left_queue: usize,
    /// Cumulative vehicle-seconds of queueing since simulation start.
    pub ns_wait_s: f64,
    pub ew_wait_s: f64,
}

#[derive(Debug, Clone)]
struct JunctionState {
    x: f64,
    y: f64,
    z: f64,
    timing: JunctionTiming,
    custom_timing: Option<JunctionTiming>,
    phase: JunctionPhase,
    stage_index: usize,
    elapsed: f64,
    clearance: f64,
    gap: f64,
    demand: JunctionDemand,
    wait: [f64; 2],
    override_mode: JunctionSignalOverride,
    align: bool,
    intervened: bool,
}

impl JunctionState {
    fn fixed_duration(&self) -> f64 {
        if self.phase == CustomGreen {
            return self.timing.stages[self.stage_index].green_s;
        }
        match self.phase.green_index() {
            Some(i) => self.timing.green_seconds(i),
            None if self.phase.is_all_red() => self.timing.all_red_s,
            None => self.timing.yellow_s,
        }
    }

    fn enter(&mut self, phase: JunctionPhase) {
        if phase == AllRedToCustom {
            self.stage_index = (self.stage_index + 1) % self.timing.stages.len();
        }
        self.phase = phase;
        self.elapsed = 0.0;
        self.gap = 0.0;
        self.clearance = self.fixed_duration();
    }

    fn held(&self) -> bool {
        self.override_mode.target() == Some(self.phase)
            || (self.override_mode == JunctionSignalOverride::HoldAllRed
                && self.phase.is_all_red()
                && self.elapsed >= self.clearance)
    }

    fn apply_hold(&mut self) {
        if self.override_mode != JunctionSignalOverride::Auto
            && self.phase.is_green()
            && !self.held()
        {
            self.enter(self.timing.next(self.phase));
        }
    }

    fn duration(&self, config: SignalControllerConfig) -> f64 {
        let Some(index) = self.phase.green_index() else {
            return self.clearance;
        };
        self.green_duration(config, index, self.elapsed, self.gap)
    }

    fn active_indices(&self) -> &'static [usize] {
        match self.timing.phasing_scheme {
            PhasingScheme::Custom => &[],
            PhasingScheme::TwoPhase => &[0, 2],
            PhasingScheme::ProtectedLeft => &[0, 1, 2, 3],
            PhasingScheme::SplitApproach => &[4, 5, 6, 7],
        }
    }

    fn other_queued(&self, index: usize) -> u32 {
        self.active_indices()
            .iter()
            .copied()
            .filter(|&other| other != index)
            .map(|other| self.queued_for(other))
            .sum()
    }

    fn max_other_pressure(&self, index: usize) -> f64 {
        self.active_indices()
            .iter()
            .copied()
            .filter(|&other| other != index)
            .map(|other| self.pressure(other))
            .reduce(f64::max)
            .unwrap_or(f64::NEG_INFINITY)
    }

    fn green_duration(
        &self,
        config: SignalControllerConfig,
        index: usize,
        elapsed: f64,
        gap: f64,
    ) -> f64 {
        let minimum = config
            .min_green_s
            .max(self.timing.min_green_s)
            .min(config.max_green_s);
        match config.strategy {
            SignalControlStrategy::Actuated
                if !self.has_flow(index) && self.other_queued(index) > 0 =>
            {
                config
                    .max_green_s
                    .min(minimum.max(elapsed + (config.gap_out_s - gap).max(0.0)))
            }
            SignalControlStrategy::MaxPressure
                if self.max_other_pressure(index) > self.pressure(index) =>
            {
                minimum
            }
            _ if config.adaptive() => config.max_green_s,
            _ => self.timing.green_seconds(index),
        }
    }

    fn queued_for(&self, index: usize) -> u32 {
        if index >= 4 {
            return self.demand.approach_queued[index - 4];
        }
        let dir = index / 2;
        if self.timing.phasing_scheme == PhasingScheme::TwoPhase && (index == 0 || index == 2) {
            self.demand.queued[dir] + self.demand.left_queued[dir]
        } else if index.is_multiple_of(2) {
            self.demand.queued[dir]
        } else {
            self.demand.left_queued[dir]
        }
    }

    fn has_flow(&self, index: usize) -> bool {
        if index >= 4 {
            let slot = index - 4;
            return self.demand.approach_approaching[slot] || self.demand.approach_queued[slot] > 0;
        }
        let dir = index / 2;
        if self.timing.phasing_scheme == PhasingScheme::TwoPhase && (index == 0 || index == 2) {
            self.demand.approaching[dir]
                || self.demand.left_approaching[dir]
                || self.demand.queued[dir] > 0
                || self.demand.left_queued[dir] > 0
        } else if index.is_multiple_of(2) {
            self.demand.approaching[dir] || self.demand.queued[dir] > 0
        } else {
            self.demand.left_approaching[dir] || self.demand.left_queued[dir] > 0
        }
    }

    fn pressure(&self, index: usize) -> f64 {
        if index >= 4 {
            let slot = index - 4;
            return f64::from(self.demand.approach_queued[slot])
                - self.demand.approach_downstream[slot];
        }
        let dir = index / 2;
        let downstream = if index.is_multiple_of(2) {
            self.demand.downstream[dir]
        } else {
            self.demand.left_downstream[dir]
        };
        f64::from(self.queued_for(index)) - downstream
    }

    fn initialize_offset(&mut self) {
        self.stage_index = 0;
        self.enter(self.timing.first_green());
        let mut elapsed = (-self.timing.offset_s).rem_euclid(self.timing.cycle());
        while elapsed + 1e-10 >= self.fixed_duration() {
            elapsed = (elapsed - self.fixed_duration()).max(0.);
            self.enter(self.timing.next(self.phase));
        }
        self.elapsed = elapsed;
        self.align = false;
    }

    fn step(&mut self, config: SignalControllerConfig, start: f64, mut dt: f64) {
        let cycle = self.timing.cycle();
        let mut clock = start.rem_euclid(cycle);
        let mut completed = 0;
        let cycle_phases = self.timing.interval_count();
        while !self.held() {
            let remaining = (self.duration(config) - self.elapsed).max(0.0);
            let advance = remaining.min(dt);
            self.elapsed += advance;
            if let Some(index) = self.phase.green_index() {
                self.gap = if self.has_flow(index) {
                    0.0
                } else {
                    self.gap + advance
                };
            }
            // A picosecond of residual time must not keep the old lamp for another tick.
            if remaining - advance > 1e-10 || self.held() {
                break;
            }
            dt -= advance;
            clock = (clock + advance).rem_euclid(cycle);
            let next = self.timing.next(self.phase);
            if next.is_green() {
                if let Some(target) = self.override_mode.target() {
                    self.enter(target);
                    break;
                }
                if self.align && (!config.adaptive() || next == CustomGreen) {
                    let phase_start = if next == CustomGreen {
                        self.timing.stage_start(self.stage_index)
                    } else {
                        self.timing.phase_start(next)
                    };
                    let delay = (self.timing.offset_s.rem_euclid(cycle) + phase_start - clock)
                        .rem_euclid(cycle);
                    self.align = false;
                    if delay > 1e-9 && cycle - delay > 1e-9 {
                        self.clearance += delay;
                        continue;
                    }
                }
            }
            self.enter(next);
            // With a constant observation, full cycles repeat after the initial partial cycle.
            if completed == cycle_phases && self.stage().is_some() {
                dt %= cycle;
            } else if completed == cycle_phases {
                let active = self.active_indices();
                let period = active
                    .iter()
                    .map(|&idx| self.green_duration(config, idx, 0.0, 0.0))
                    .sum::<f64>()
                    + active.len() as f64 * (self.timing.yellow_s + self.timing.all_red_s);
                if period > 0.0 {
                    dt %= period;
                }
            }
            completed += 1;
        }
    }
}

/// Independent junction phase machines and shared scheduling configuration.
#[derive(Debug, Clone)]
pub struct JunctionSignalController {
    config: SignalControllerConfig,
    defaults: JunctionTiming,
    junctions: BTreeMap<u64, JunctionState>,
    group_overrides: [Option<SignalColor>; 2],
    time: f64,
}

impl JunctionSignalController {
    pub fn new(junctions: impl IntoIterator<Item = (u64, f64, f64)>) -> Self {
        Self::new_with_elevation(junctions.into_iter().map(|(id, x, y)| (id, x, y, 0.0)))
    }

    pub fn new_with_elevation(junctions: impl IntoIterator<Item = (u64, f64, f64, f64)>) -> Self {
        Self {
            config: SignalControllerConfig::default(),
            defaults: JunctionTiming::default(),
            junctions: junctions
                .into_iter()
                .map(|(id, x, y, z)| {
                    (
                        id,
                        JunctionState {
                            x,
                            y,
                            z,
                            timing: JunctionTiming::default(),
                            custom_timing: None,
                            phase: NorthSouthGreen,
                            stage_index: 0,
                            elapsed: 0.0,
                            clearance: 0.0,
                            gap: 0.0,
                            demand: JunctionDemand::default(),
                            wait: [0.0; 2],
                            override_mode: JunctionSignalOverride::Auto,
                            align: false,
                            intervened: false,
                        },
                    )
                })
                .collect(),
            group_overrides: [None; 2],
            time: 0.0,
        }
    }

    pub fn config(&self) -> SignalControllerConfig {
        self.config
    }

    pub fn set_signal_controller(
        &mut self,
        config: SignalControllerConfig,
    ) -> Result<(), CoreError> {
        config.validate()?;
        let previous = self.config;
        self.config = config;
        self.defaults.yellow_s = config.yellow_s;
        self.defaults.all_red_s = config.all_red_s;
        let axis = |state: &JunctionState| match config.progression_axis {
            ProgressionAxis::X => state.x,
            ProgressionAxis::Y => state.y,
        };
        let origin = self
            .junctions
            .values()
            .map(axis)
            .reduce(f64::min)
            .unwrap_or(0.0);
        for state in self.junctions.values_mut() {
            let old = state.timing.clone();
            state.timing = state
                .custom_timing
                .as_ref()
                .unwrap_or(&self.defaults)
                .clone();
            if config.strategy == SignalControlStrategy::GreenWave {
                state.timing.offset_s += (axis(state) - origin) / config.progression_speed_mps;
            }
            if state.override_mode == JunctionSignalOverride::Auto
                && (!config.adaptive() || state.stage().is_some())
            {
                if self.time == 0.0 && !state.intervened {
                    state.initialize_offset();
                } else {
                    state.align |= old.offset_s != state.timing.offset_s
                        || old.phasing_scheme != state.timing.phasing_scheme
                        || old.phase_order != state.timing.phase_order
                        || (config.strategy == SignalControlStrategy::GreenWave
                            && (old != state.timing || previous.strategy != config.strategy));
                }
            } else if config.adaptive() {
                state.align = false;
            }
        }
        Ok(())
    }

    fn junction_mut(&mut self, junction_id: u64) -> Result<&mut JunctionState, CoreError> {
        self.junctions
            .get_mut(&junction_id)
            .ok_or_else(|| CoreError::InvalidParameter {
                field: "junction_id".to_owned(),
                reason: format!("unknown signalized junction {junction_id}"),
            })
    }

    pub fn set_junction_signal(
        &mut self,
        junction_id: u64,
        timing: JunctionTiming,
        override_mode: JunctionSignalOverride,
    ) -> Result<(), CoreError> {
        timing.validate()?;
        let initial = self.time == 0.0;
        let config = self.config;
        let defaults = self.defaults.clone();
        let projection = |state: &JunctionState| match config.progression_axis {
            ProgressionAxis::X => state.x,
            ProgressionAxis::Y => state.y,
        };
        let origin = self
            .junctions
            .values()
            .map(projection)
            .reduce(f64::min)
            .unwrap_or(0.0);
        let state = self.junction_mut(junction_id)?;
        let was_held = state.held();
        timing.check_override(override_mode)?;
        let changed = timing.stages != state.timing.stages;
        if changed && (!initial || state.intervened) {
            return Err(CoreError::InvalidParameter {
                field: "stages".into(),
                reason: "start a new session to replace a running custom program".into(),
            });
        }
        let old_override = state.override_mode;
        let old = state.timing.clone();
        // A snapshot carries the effective offset. Preserve its underlying manual offset
        // when the caller round-trips that value while changing the override or timings.
        let wave_offset = if config.strategy == SignalControlStrategy::GreenWave {
            (projection(state) - origin) / config.progression_speed_mps
        } else {
            0.0
        };
        let mut manual = timing;
        if manual.offset_s == old.offset_s {
            manual.offset_s = state.custom_timing.as_ref().unwrap_or(&defaults).offset_s;
        }
        state.custom_timing = Some(manual.clone());
        state.timing = manual;
        state.timing.offset_s += wave_offset;
        state.override_mode = override_mode;
        if changed {
            state.initialize_offset();
        }
        state.intervened |= override_mode != JunctionSignalOverride::Auto;
        if was_held && override_mode == JunctionSignalOverride::Auto && state.phase.is_green() {
            state.enter(state.phase);
        }
        if override_mode == JunctionSignalOverride::Auto
            && (!config.adaptive() || state.stage().is_some())
        {
            if initial && !state.intervened {
                state.initialize_offset();
            } else {
                state.align |= old.offset_s != state.timing.offset_s
                    || old.phasing_scheme != state.timing.phasing_scheme
                    || old.phase_order != state.timing.phase_order
                    || (config.strategy == SignalControlStrategy::GreenWave
                        && (old != state.timing || old_override != override_mode));
            }
        }
        state.apply_hold();
        Ok(())
    }

    pub fn advance_junction_signal_phase(&mut self, junction_id: u64) -> Result<(), CoreError> {
        let state = self.junction_mut(junction_id)?;
        if state.phase.is_green() {
            state.override_mode = JunctionSignalOverride::Auto;
            state.intervened = true;
            state.enter(state.timing.next(state.phase));
        }
        Ok(())
    }

    pub(crate) fn set_event_override(
        &mut self,
        id: u64,
        mode: JunctionSignalOverride,
    ) -> Result<(), CoreError> {
        let green_wave = self.config.strategy == SignalControlStrategy::GreenWave;
        let state = self.junction_mut(id)?;
        let was_held = state.held();
        state.timing.check_override(mode)?;
        let previous = state.override_mode;
        state.override_mode = mode;
        state.intervened |= mode != JunctionSignalOverride::Auto;
        if mode == JunctionSignalOverride::Auto {
            if was_held && state.phase.is_green() {
                state.enter(state.phase);
            }
            state.align |= green_wave && previous != mode;
        }
        state.apply_hold();
        Ok(())
    }

    pub fn advance(
        &mut self,
        dt: f64,
        demand: &BTreeMap<u64, JunctionDemand>,
    ) -> Result<(), CoreError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(CoreError::InvalidDt { dt });
        }
        let time = ensure_finite("signal_time", self.time + dt)?;
        for (&id, state) in &mut self.junctions {
            state.demand = demand.get(&id).copied().unwrap_or_default();
            for (index, wait) in state.wait.iter_mut().enumerate() {
                let queued = state.demand.queued[index] + state.demand.left_queued[index];
                *wait = (*wait + f64::from(queued) * dt).min(f64::MAX);
            }
            if let Some(index) = state.phase.green_index()
                && state.has_flow(index)
            {
                state.gap = 0.0;
            }
            state.step(self.config, self.time, dt);
        }
        self.time = time;
        Ok(())
    }

    pub fn set_group_override(&mut self, group: SignalGroup, color: Option<SignalColor>) {
        self.group_overrides[usize::from(group == SignalGroup::EastWest)] = color;
    }

    pub(crate) fn group_override(&self, group: SignalGroup) -> Option<SignalColor> {
        self.group_overrides[usize::from(group == SignalGroup::EastWest)]
    }

    fn colors(&self, state: Option<&JunctionState>) -> SignalSnapshot {
        if let Some(state) = state.filter(|s| s.stage().is_some()) {
            let [n, s, e, w] = state.stage_lamps(false);
            return SignalSnapshot {
                north_south: if n == s { n } else { SignalColor::Red },
                east_west: if e == w { e } else { SignalColor::Red },
            };
        }
        let mut colors =
            state.map_or_else(|| AllRedToNorthSouth.colors(), |state| state.phase.colors());
        colors.north_south = self.group_overrides[0].unwrap_or(colors.north_south);
        colors.east_west = self.group_overrides[1].unwrap_or(colors.east_west);
        colors
    }

    pub fn snapshot(&self) -> SignalSnapshot {
        self.colors(self.junctions.values().next())
    }

    pub fn color(&self, junction_id: u64, group: SignalGroup) -> SignalColor {
        let colors = self.colors(self.junctions.get(&junction_id));
        match group {
            SignalGroup::NorthSouth => colors.north_south,
            SignalGroup::EastWest => colors.east_west,
        }
    }

    /// Both landings share the parallel through movement. A protected left
    /// phase, yellow or clearance never admits a new pedestrian.
    pub(crate) fn walk_color(&self, id: u64, group: SignalGroup) -> SignalColor {
        let green = match self.junctions.get(&id) {
            Some(state) if state.stage().is_some() => {
                state.phase == CustomGreen
                    && state.stage().is_some_and(|stage| {
                        stage.walk[usize::from(group == SignalGroup::EastWest)]
                    })
            }
            Some(state) if state.timing.phasing_scheme == PhasingScheme::SplitApproach => {
                let colors = state.phase.approach_colors();
                let axis = if group == SignalGroup::NorthSouth {
                    0
                } else {
                    2
                };
                colors[axis..axis + 2].contains(&SignalColor::Green)
            }
            _ => self.color(id, group) == SignalColor::Green,
        };
        if green {
            SignalColor::Green
        } else {
            SignalColor::Red
        }
    }

    // Permission to enter the waiting area does not change the visible left arrow.
    pub(crate) fn entry_color(
        &self,
        id: u64,
        group: SignalGroup,
        lane: &crate::DirectedLane,
    ) -> SignalColor {
        let color = self.lane_color(id, group, lane);
        if lane.left_wait_entry
            && color == SignalColor::Red
            && let Some(state) = self.junctions.get(&id)
            && state.timing.phasing_scheme == PhasingScheme::Custom
            && state.override_mode == JunctionSignalOverride::Auto
            && self.group_override(group).is_none()
            && let Some(a) = lane.approach_direction
            && let Some(stage) = state.stage()
            && !stage.held_lanes.contains(&lane.key)
            && state.timing.stages[(state.stage_index + 1) % state.timing.stages.len()].left
                [a.index()]
        {
            return state.stage_lamps(false)[a.index()];
        }
        color
    }

    pub(crate) fn lane_color(
        &self,
        junction_id: u64,
        group: SignalGroup,
        lane: &crate::DirectedLane,
    ) -> SignalColor {
        let approach = lane.approach_direction;
        let left_turn_only = lane.left_turn_only;
        if let Some(state) = self.junctions.get(&junction_id) {
            match state.timing.phasing_scheme {
                PhasingScheme::Custom => {
                    if state
                        .stage()
                        .is_some_and(|s| s.held_lanes.contains(&lane.key))
                    {
                        return SignalColor::Red;
                    }
                    return approach.map_or(SignalColor::Red, |a| {
                        state.stage_lamps(left_turn_only)[a.index()]
                    });
                }
                PhasingScheme::TwoPhase => {}
                PhasingScheme::ProtectedLeft if left_turn_only => {
                    let (ns_left, ew_left) = state.phase.left_colors();
                    return match group {
                        SignalGroup::NorthSouth => ns_left,
                        SignalGroup::EastWest => ew_left,
                    };
                }
                PhasingScheme::ProtectedLeft => {}
                PhasingScheme::SplitApproach => {
                    if let Some(approach) = approach {
                        return state.phase.approach_colors()[approach.index()];
                    }
                }
            }
        }
        self.color(junction_id, group)
    }

    pub(crate) fn phasing_scheme(&self, junction_id: u64) -> PhasingScheme {
        self.junctions
            .get(&junction_id)
            .map_or(PhasingScheme::TwoPhase, |state| state.timing.phasing_scheme)
    }

    pub(crate) fn allows_right_turn_on_red(
        &self,
        junction_id: u64,
        lane: &crate::DirectedLane,
    ) -> bool {
        self.junctions.get(&junction_id).is_none_or(|state| {
            state.timing.right_turn_on_red
                && state.stage().is_none_or(|stage| {
                    state.phase == CustomGreen
                        && !stage.held_lanes.contains(&lane.key)
                        && (stage.through.contains(&true) || stage.left.contains(&true))
                })
        })
    }

    /// Only a scheduled green with a real countdown is predictable.
    /// Actuated phases can change after the last sensor sample.
    pub(crate) fn displayed_green_s(&self, lane: &crate::DirectedLane) -> Option<f64> {
        let id = lane.signal_junction_id?;
        let group = lane.signal_group?;
        let state = self.junctions.get(&id)?;
        if state.timing.countdown != Some(true)
            || !matches!(
                self.config.strategy,
                SignalControlStrategy::FixedTime | SignalControlStrategy::GreenWave
            )
            || !matches!(
                state.timing.phasing_scheme,
                PhasingScheme::TwoPhase | PhasingScheme::ProtectedLeft | PhasingScheme::Custom
            )
            || state.override_mode != JunctionSignalOverride::Auto
            || self.group_override(group).is_some()
            || self.entry_color(id, group, lane) != SignalColor::Green
        {
            return None;
        }
        self.remaining_s(id).filter(|&t| t <= 99.)
    }

    pub(crate) fn remaining_s(&self, junction_id: u64) -> Option<f64> {
        let state = self.junctions.get(&junction_id)?;
        (!state.held()).then(|| (state.duration(self.config) - state.elapsed).max(0.0))
    }

    pub fn snapshots(&self) -> Vec<JunctionSignalSnapshot> {
        self.junctions
            .iter()
            .map(|(&junction_id, state)| {
                let colors = self.colors(Some(state));
                let (north_south_left, east_west_left) = state.phase.left_colors();
                let mut approach = if state.stage().is_some() {
                    state.stage_lamps(false)
                } else {
                    state.phase.approach_colors()
                };
                if state.timing.phasing_scheme == PhasingScheme::TwoPhase {
                    if let Some(ns) = self.group_overrides[0] {
                        approach[0] = ns;
                        approach[1] = ns;
                    }
                    if let Some(ew) = self.group_overrides[1] {
                        approach[2] = ew;
                        approach[3] = ew;
                    }
                }
                let (ns_queue, ew_queue) = match state.timing.phasing_scheme {
                    PhasingScheme::TwoPhase => (
                        state.demand.queued[0] + state.demand.left_queued[0],
                        state.demand.queued[1] + state.demand.left_queued[1],
                    ),
                    PhasingScheme::Custom
                    | PhasingScheme::ProtectedLeft
                    | PhasingScheme::SplitApproach => {
                        (state.demand.queued[0], state.demand.queued[1])
                    }
                };
                JunctionSignalSnapshot {
                    junction_id,
                    x: state.x,
                    y: state.y,
                    z: state.z,
                    phasing_scheme: state.timing.phasing_scheme,
                    north_south: colors.north_south,
                    east_west: colors.east_west,
                    walk_north_south: self.walk_color(junction_id, SignalGroup::NorthSouth),
                    walk_east_west: self.walk_color(junction_id, SignalGroup::EastWest),
                    north_south_left,
                    east_west_left,
                    north_approach: approach[0],
                    south_approach: approach[1],
                    east_approach: approach[2],
                    west_approach: approach[3],
                    phase: state.phase,
                    remaining_s: self.remaining_s(junction_id),
                    timing: state.timing.clone(),
                    stage_index: state.stage().map(|_| state.stage_index),
                    approach_left: match state.timing.phasing_scheme {
                        PhasingScheme::Custom => state.stage_lamps(true),
                        PhasingScheme::ProtectedLeft => [
                            north_south_left,
                            north_south_left,
                            east_west_left,
                            east_west_left,
                        ],
                        _ => approach,
                    },
                    override_mode: state.override_mode,
                    ns_queue,
                    ew_queue,
                    ns_left_queue: state.demand.left_queued[0] as usize,
                    ew_left_queue: state.demand.left_queued[1] as usize,
                    ns_wait_s: state.wait[0],
                    ew_wait_s: state.wait[1],
                }
            })
            .collect()
    }
}
