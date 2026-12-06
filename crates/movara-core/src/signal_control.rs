use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, ensure_finite};
use crate::signal::{SignalColor, SignalGroup, SignalSnapshot};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalControlStrategy {
    #[default]
    FixedTime,
    Actuated,
    GreenWave,
    MaxPressure,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressionAxis {
    #[default]
    X,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SignalControllerConfig {
    pub strategy: SignalControlStrategy,
    pub min_green_s: f64,
    pub max_green_s: f64,
    pub yellow_s: f64,
    pub all_red_s: f64,
    pub gap_out_s: f64,
    pub progression_speed_mps: f64,
    pub progression_axis: ProgressionAxis,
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
        )
    }

    fn adaptive(self) -> bool {
        matches!(
            self.strategy,
            SignalControlStrategy::Actuated | SignalControlStrategy::MaxPressure
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JunctionTiming {
    pub ns_green_s: f64,
    pub ew_green_s: f64,
    pub yellow_s: f64,
    pub all_red_s: f64,
    pub offset_s: f64,
}

impl Default for JunctionTiming {
    fn default() -> Self {
        Self {
            ns_green_s: 14.0,
            ew_green_s: 14.0,
            yellow_s: 3.0,
            all_red_s: 1.0,
            offset_s: 0.0,
        }
    }
}

impl JunctionTiming {
    pub fn validate(self) -> Result<(), CoreError> {
        bounded("ns_green_s", self.ns_green_s, 4.0, 90.0)?;
        bounded("ew_green_s", self.ew_green_s, 4.0, 90.0)?;
        bounded("yellow_s", self.yellow_s, 1.0, 8.0)?;
        bounded("all_red_s", self.all_red_s, 0.0, 5.0)?;
        ensure_finite("offset_s", self.offset_s)?;
        Ok(())
    }

    fn cycle(self) -> f64 {
        self.ns_green_s + self.ew_green_s + 2.0 * (self.yellow_s + self.all_red_s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JunctionPhase {
    NorthSouthGreen,
    NorthSouthYellow,
    AllRedToEastWest,
    EastWestGreen,
    EastWestYellow,
    AllRedToNorthSouth,
}

use JunctionPhase::*;

impl JunctionPhase {
    fn next(self) -> Self {
        match self {
            NorthSouthGreen => NorthSouthYellow,
            NorthSouthYellow => AllRedToEastWest,
            AllRedToEastWest => EastWestGreen,
            EastWestGreen => EastWestYellow,
            EastWestYellow => AllRedToNorthSouth,
            AllRedToNorthSouth => NorthSouthGreen,
        }
    }

    fn green_index(self) -> Option<usize> {
        match self {
            NorthSouthGreen => Some(0),
            EastWestGreen => Some(1),
            _ => None,
        }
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
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JunctionSignalOverride {
    #[default]
    Auto,
    HoldNorthSouthGreen,
    HoldEastWestGreen,
    HoldAllRed,
}

impl JunctionSignalOverride {
    fn target(self) -> Option<JunctionPhase> {
        match self {
            Self::HoldNorthSouthGreen => Some(NorthSouthGreen),
            Self::HoldEastWestGreen => Some(EastWestGreen),
            _ => None,
        }
    }
}

/// Observations ordered north/south, then east/west.
#[derive(Debug, Default, Clone, Copy)]
pub struct JunctionDemand {
    pub queued: [u32; 2],
    pub approaching: [bool; 2],
    pub downstream: [f64; 2],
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JunctionSignalSnapshot {
    pub junction_id: u64,
    pub x: f64,
    pub y: f64,
    pub north_south: SignalColor,
    pub east_west: SignalColor,
    pub phase: JunctionPhase,
    /// Seconds until the scheduled transition. Held phases have no countdown.
    pub remaining_s: Option<f64>,
    pub timing: JunctionTiming,
    pub override_mode: JunctionSignalOverride,
    pub ns_queue: u32,
    pub ew_queue: u32,
    /// Cumulative vehicle-seconds of queueing since simulation start.
    pub ns_wait_s: f64,
    pub ew_wait_s: f64,
}

#[derive(Debug, Clone)]
struct JunctionState {
    x: f64,
    y: f64,
    timing: JunctionTiming,
    custom_timing: Option<JunctionTiming>,
    phase: JunctionPhase,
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
        match self.phase {
            NorthSouthGreen => self.timing.ns_green_s,
            EastWestGreen => self.timing.ew_green_s,
            NorthSouthYellow | EastWestYellow => self.timing.yellow_s,
            _ => self.timing.all_red_s,
        }
    }

    fn enter(&mut self, phase: JunctionPhase) {
        self.phase = phase;
        self.elapsed = 0.0;
        self.gap = 0.0;
        self.clearance = self.fixed_duration();
    }

    fn held(&self) -> bool {
        self.override_mode.target() == Some(self.phase)
            || (self.override_mode == JunctionSignalOverride::HoldAllRed
                && matches!(self.phase, AllRedToEastWest | AllRedToNorthSouth)
                && self.elapsed >= self.clearance)
    }

    fn apply_hold(&mut self) {
        if self.override_mode != JunctionSignalOverride::Auto
            && self.phase.green_index().is_some()
            && !self.held()
        {
            self.enter(self.phase.next());
        }
    }

    fn duration(&self, config: SignalControllerConfig) -> f64 {
        let Some(index) = self.phase.green_index() else {
            return self.clearance;
        };
        self.green_duration(config, index, self.elapsed, self.gap)
    }

    fn green_duration(
        &self,
        config: SignalControllerConfig,
        index: usize,
        elapsed: f64,
        gap: f64,
    ) -> f64 {
        let other = 1 - index;
        match config.strategy {
            SignalControlStrategy::Actuated
                if !self.has_flow(index) && self.demand.queued[other] > 0 =>
            {
                config.max_green_s.min(
                    config
                        .min_green_s
                        .max(elapsed + (config.gap_out_s - gap).max(0.0)),
                )
            }
            SignalControlStrategy::MaxPressure if self.pressure(other) > self.pressure(index) => {
                config.min_green_s
            }
            _ if config.adaptive() => config.max_green_s,
            _ if index == 0 => self.timing.ns_green_s,
            _ => self.timing.ew_green_s,
        }
    }

    fn has_flow(&self, index: usize) -> bool {
        self.demand.approaching[index] || self.demand.queued[index] > 0
    }

    fn pressure(&self, index: usize) -> f64 {
        f64::from(self.demand.queued[index]) - self.demand.downstream[index]
    }

    fn initialize_offset(&mut self) {
        self.enter(NorthSouthGreen);
        let mut elapsed = (-self.timing.offset_s).rem_euclid(self.timing.cycle());
        while elapsed >= self.fixed_duration() {
            elapsed -= self.fixed_duration();
            self.enter(self.phase.next());
        }
        self.elapsed = elapsed;
        self.align = false;
    }

    fn step(&mut self, config: SignalControllerConfig, start: f64, mut dt: f64) {
        let cycle = self.timing.cycle();
        let mut clock = start.rem_euclid(cycle);
        let mut completed = 0;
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
            if advance < remaining || self.held() {
                break;
            }
            dt -= advance;
            clock = (clock + advance).rem_euclid(cycle);
            let next = self.phase.next();
            if next.green_index().is_some() {
                if let Some(target) = self.override_mode.target() {
                    self.enter(target);
                    break;
                }
                if self.align && !config.adaptive() {
                    let phase_start = if next == NorthSouthGreen {
                        0.0
                    } else {
                        self.timing.ns_green_s + self.timing.yellow_s + self.timing.all_red_s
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
            if completed == 6 {
                let period = self.green_duration(config, 0, 0.0, 0.0)
                    + self.green_duration(config, 1, 0.0, 0.0)
                    + 2.0 * (self.timing.yellow_s + self.timing.all_red_s);
                dt %= period;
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
    legacy_colors: [Option<SignalColor>; 2],
    time: f64,
}

impl JunctionSignalController {
    pub fn new(junctions: impl IntoIterator<Item = (u64, f64, f64)>) -> Self {
        Self {
            config: SignalControllerConfig::default(),
            defaults: JunctionTiming::default(),
            junctions: junctions
                .into_iter()
                .map(|(id, x, y)| {
                    (
                        id,
                        JunctionState {
                            x,
                            y,
                            timing: JunctionTiming::default(),
                            custom_timing: None,
                            phase: NorthSouthGreen,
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
            legacy_colors: [None; 2],
            time: 0.0,
        }
    }

    pub(crate) fn with_defaults(mut self, timing: JunctionTiming) -> Self {
        self.defaults = timing;
        self.config.yellow_s = timing.yellow_s;
        self.config.all_red_s = timing.all_red_s;
        for state in self.junctions.values_mut() {
            state.timing = timing;
        }
        self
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
            let old = state.timing;
            state.timing = state.custom_timing.unwrap_or(self.defaults);
            if config.strategy == SignalControlStrategy::GreenWave {
                state.timing.offset_s += (axis(state) - origin) / config.progression_speed_mps;
            }
            if state.override_mode == JunctionSignalOverride::Auto && !config.adaptive() {
                if self.time == 0.0 && !state.intervened {
                    state.initialize_offset();
                } else {
                    state.align |= old.offset_s != state.timing.offset_s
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
        let defaults = self.defaults;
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
        let old_override = state.override_mode;
        let old = state.timing;
        // A snapshot carries the effective offset. Preserve its underlying manual offset
        // when the caller round-trips that value while changing the override or timings.
        let wave_offset = if config.strategy == SignalControlStrategy::GreenWave {
            (projection(state) - origin) / config.progression_speed_mps
        } else {
            0.0
        };
        let mut manual = timing;
        if timing.offset_s == old.offset_s {
            manual.offset_s = state.custom_timing.unwrap_or(defaults).offset_s;
        }
        state.custom_timing = Some(manual);
        state.timing = manual;
        state.timing.offset_s += wave_offset;
        state.override_mode = override_mode;
        state.intervened |= override_mode != JunctionSignalOverride::Auto;
        if was_held
            && override_mode == JunctionSignalOverride::Auto
            && state.phase.green_index().is_some()
        {
            state.enter(state.phase);
        }
        if override_mode == JunctionSignalOverride::Auto && !config.adaptive() {
            if initial && !state.intervened {
                state.initialize_offset();
            } else {
                state.align |= old.offset_s != state.timing.offset_s
                    || (config.strategy == SignalControlStrategy::GreenWave
                        && (old != state.timing || old_override != override_mode));
            }
        }
        state.apply_hold();
        Ok(())
    }

    pub fn advance_junction_signal_phase(&mut self, junction_id: u64) -> Result<(), CoreError> {
        let state = self.junction_mut(junction_id)?;
        if state.phase.green_index().is_some() {
            state.override_mode = JunctionSignalOverride::Auto;
            state.intervened = true;
            state.enter(state.phase.next());
        }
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
                *wait = (*wait + f64::from(state.demand.queued[index]) * dt).min(f64::MAX);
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

    pub fn set_override(&mut self, group: SignalGroup, color: Option<SignalColor>) {
        self.legacy_colors[usize::from(group == SignalGroup::EastWest)] = color;
    }

    pub(crate) fn legacy_override(&self, group: SignalGroup) -> Option<SignalColor> {
        self.legacy_colors[usize::from(group == SignalGroup::EastWest)]
    }

    fn colors(&self, state: Option<&JunctionState>) -> SignalSnapshot {
        let mut colors =
            state.map_or_else(|| AllRedToNorthSouth.colors(), |state| state.phase.colors());
        colors.north_south = self.legacy_colors[0].unwrap_or(colors.north_south);
        colors.east_west = self.legacy_colors[1].unwrap_or(colors.east_west);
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

    pub(crate) fn remaining_s(&self, junction_id: u64) -> Option<f64> {
        let state = self.junctions.get(&junction_id)?;
        (!state.held()).then(|| (state.duration(self.config) - state.elapsed).max(0.0))
    }

    pub fn snapshots(&self) -> Vec<JunctionSignalSnapshot> {
        self.junctions
            .iter()
            .map(|(&junction_id, state)| {
                let colors = self.colors(Some(state));
                JunctionSignalSnapshot {
                    junction_id,
                    x: state.x,
                    y: state.y,
                    north_south: colors.north_south,
                    east_west: colors.east_west,
                    phase: state.phase,
                    remaining_s: self.remaining_s(junction_id),
                    timing: state.timing,
                    override_mode: state.override_mode,
                    ns_queue: state.demand.queued[0],
                    ew_queue: state.demand.queued[1],
                    ns_wait_s: state.wait[0],
                    ew_wait_s: state.wait[1],
                }
            })
            .collect()
    }
}
