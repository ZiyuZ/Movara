//! A trial supplies the time origin and any ambiguous source schedules.
//! Regulatory state depends on simulation time, never the host wall clock.
use super::{
    CoreError, EnvironmentState, OpenWorldTraffic, RoadNetwork, SignalMarker3D, TrafficSign,
};
use crate::Precipitation;
use crate::road_layout::{SignRule, SignUser, parameter_error};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignWindow {
    /// ISO weekday of the start, Monday=1. An empty list selects every day.
    #[serde(default)]
    pub days: Vec<u8>,
    pub start_s: u32,
    pub end_s: u32,
}
impl SignWindow {
    fn contains(&self, seconds: f64) -> bool {
        let day = (seconds / 86400.).floor() as u8;
        let now = seconds % 86400.;
        let after = now >= self.start_s as f64;
        let before = now < (self.end_s as f64);
        let started = if self.start_s < self.end_s {
            if !(after && before) {
                return false;
            }
            day
        } else if after {
            day
        } else if before {
            (day + 6) % 7
        } else {
            return false;
        };
        self.days.is_empty() || self.days.contains(&(started + 1))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SignCalendar {
    /// Seconds since Monday at 00:00 at the start of the simulation.
    pub week_start_s: f64,
    pub fog_below_m: f64,
    /// Windows are keyed by source signal ID. No timezone conversion.
    pub windows: BTreeMap<String, Vec<SignWindow>>,
}

impl Default for SignCalendar {
    fn default() -> Self {
        Self {
            week_start_s: 0.,
            fog_below_m: 100.,
            windows: BTreeMap::new(),
        }
    }
}

impl SignCalendar {
    pub fn validate(&self, net: &RoadNetwork) -> Result<(), CoreError> {
        if !(0.0..604800.).contains(&self.week_start_s)
            || !self.fog_below_m.is_finite()
            || self.fog_below_m <= 0.
        {
            return Err(parameter_error(
                "sign_calendar",
                "Expected seconds in [0,604800) and a positive fog visibility threshold",
            ));
        }
        for (id, windows) in &self.windows {
            if !net
                .signals
                .iter()
                .any(|s| s.id == *id && s.conditional.as_ref().is_some_and(|c| c.timed))
            {
                return Err(parameter_error(
                    "sign_calendar",
                    format!("Signal {id} has no supported time-qualified sign"),
                ));
            }
            if windows.is_empty()
                || windows.iter().any(|w| {
                    w.start_s >= 86400
                        || w.end_s > 86400
                        || w.start_s == w.end_s
                        || w.days.iter().any(|d| !(1..=7).contains(d))
                })
            {
                return Err(parameter_error(
                    "sign_calendar",
                    format!("Invalid time window for signal {id}"),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConditionalSign {
    pub sign: TrafficSign,
    pub cars: bool,
    pub bicycles: bool,
    pub rain: bool,
    pub snow: bool,
    pub fog: bool,
    pub timed: bool,
}

impl ConditionalSign {
    pub(super) fn compile(sign: TrafficSign, rules: &[SignRule]) -> Option<Self> {
        let mut c = Self {
            sign,
            cars: true,
            bicycles: true,
            rain: false,
            snow: false,
            fog: false,
            timed: false,
        };
        let user = |list: &[SignUser], kind: &str| {
            list.iter()
                .any(|u| matches!(u,SignUser::Vehicle(v) if v==kind || v=="landVehicle"))
        };
        let mut restricted = false;
        let mut exempt = [false; 2];
        for rule in rules {
            match rule {
                SignRule::Environment { class: Some(kind) } => match kind.as_str() {
                    "rain" => c.rain = true,
                    "snow" => c.snow = true,
                    "fog" => c.fog = true,
                    _ => return None,
                },
                SignRule::Time { .. } => c.timed = true,
                SignRule::Prohibits { users } if !users.is_empty() => {
                    if !restricted {
                        c.cars = false;
                        c.bicycles = false;
                        restricted = true;
                    }
                    c.cars |= user(users, "car");
                    c.bicycles |= user(users, "bicycle");
                }
                SignRule::Allows { users } if !users.is_empty() => {
                    exempt[0] |= user(users, "car");
                    exempt[1] |= user(users, "bicycle");
                }
                _ => return None,
            }
        }
        c.cars &= !exempt[0];
        c.bicycles &= !exempt[1];
        Some(c)
    }
}

impl SignalMarker3D {
    /// Resolve applicability for motor traffic and road-going bicycles.
    pub fn effective_sign(
        &self,
        env: &EnvironmentState,
        calendar: &SignCalendar,
        elapsed_s: f64,
        bicycle: bool,
    ) -> Option<TrafficSign> {
        let Some(c) = self.conditional else {
            return self.sign;
        };
        if !(if bicycle { c.bicycles } else { c.cars }) {
            return None;
        }
        if c.timed {
            let now = (calendar.week_start_s + elapsed_s).rem_euclid(604800.);
            if !calendar
                .windows
                .get(&self.id)
                .is_some_and(|w| w.iter().any(|v| v.contains(now)))
            {
                return None;
            }
        }
        let rain = matches!(env.precipitation,Precipitation::Rain{intensity} if intensity>0.);
        let snow = matches!(env.precipitation,Precipitation::Snow{intensity} if intensity>0.);
        if !(c.rain || c.snow || c.fog)
            || (c.rain && rain)
            || (c.snow && snow)
            || (c.fog && env.fog_visibility_m < calendar.fog_below_m)
        {
            Some(c.sign)
        } else {
            None
        }
    }
}

impl OpenWorldTraffic {
    pub fn set_sign_calendar(&mut self, calendar: SignCalendar) -> Result<(), CoreError> {
        calendar.validate(&self.network)?;
        self.sign_calendar = calendar;
        self.refresh_signs();
        Ok(())
    }
    pub fn sign_calendar(&self) -> &SignCalendar {
        &self.sign_calendar
    }
    pub fn active_sign(&self, id: &str, bicycle: bool) -> Result<Option<TrafficSign>, CoreError> {
        let sign = self
            .network
            .signals
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| parameter_error("signal", format!("Unknown signal {id}")))?;
        Ok(sign.effective_sign(
            &self.environment,
            &self.sign_calendar,
            self.event_time,
            bicycle,
        ))
    }
    pub fn posted_speed_limit(&self, lane: usize, s: f64, bicycle: bool) -> Result<f64, CoreError> {
        let strip = self
            .network
            .driving_lanes
            .get(lane)
            .ok_or_else(|| parameter_error("lane", "Unknown lane"))?;
        if !(0.0..=strip.length).contains(&s) {
            return Err(parameter_error("s", "Station outside lane"));
        }
        Ok(self.rules_for(bicycle)[lane].limit_at(strip, s))
    }
}

use super::signs::LaneSigns;

/// The common case stores a single set of lane signs. On conditional maps,
/// reuse the geometric placements and rebuild inheritance only at a change.
#[derive(Clone, Debug, Default)]
pub(super) struct SignVariants {
    all: Vec<LaneSigns>,
    bikes: Option<Vec<LaneSigns>>,
    state: Vec<(usize, [bool; 2])>,
}
impl SignVariants {
    pub(super) fn new(net: &RoadNetwork, cars: &mut Vec<LaneSigns>) -> Self {
        let state: Vec<_> = net
            .signals
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.conditional.map(|_| (i, [true, true])))
            .collect();
        if state.is_empty() {
            return Self::default();
        }
        let mut out = Self {
            all: cars.clone(),
            bikes: None,
            state,
        };
        out.refresh(
            net,
            cars,
            &EnvironmentState::default(),
            &SignCalendar::default(),
            0.,
        );
        out
    }
    fn refresh(
        &mut self,
        net: &RoadNetwork,
        cars: &mut Vec<LaneSigns>,
        env: &EnvironmentState,
        calendar: &SignCalendar,
        seconds: f64,
    ) {
        let mut changed = false;
        for (i, old) in &mut self.state {
            let s = &net.signals[*i];
            let current =
                [false, true].map(|bike| s.effective_sign(env, calendar, seconds, bike).is_some());
            if *old != current {
                *old = current;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        let mut enabled = vec![[true, true]; net.signals.len()];
        for &(i, on) in &self.state {
            enabled[i] = on;
        }
        let select = |key: usize| {
            let mut result = self.all.clone();
            LaneSigns::select(net, &mut result, |i| enabled[i][key]);
            result
        };
        *cars = select(0);
        self.bikes = self
            .state
            .iter()
            .any(|(_, v)| v[0] != v[1])
            .then(|| select(1));
    }
}
impl OpenWorldTraffic {
    pub(super) fn refresh_signs(&mut self) {
        self.sign_variants.refresh(
            &self.network,
            &mut self.lane_signs,
            &self.environment,
            &self.sign_calendar,
            self.event_time,
        );
    }
    pub(super) fn rules_for(&self, bicycle: bool) -> &[LaneSigns] {
        if bicycle && let Some(signs) = &self.sign_variants.bikes {
            return signs;
        }
        &self.lane_signs
    }
    pub(super) fn participant_yields(&self, id: u64, lane: usize, enter: f64, exit: f64) -> bool {
        let bike = self.sign_variants.bikes.is_some()
            && self.vehicle_by_id(id).is_some_and(|v| v.is_cyclist());
        self.rules_for(bike)[lane].must_yield(enter, exit)
    }
}

/// Indices refer to the compiled road network shared by the trial and view.
/// A missing entry means the lane or crossing has no signal assignment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SignalIndications {
    pub lanes: Vec<(usize, crate::SignalColor)>,
    pub crossings: Vec<(usize, crate::SignalColor)>,
    pub rules: Vec<(usize, Option<TrafficSign>, Option<TrafficSign>)>,
}
impl OpenWorldTraffic {
    pub fn signal_indications(&self) -> SignalIndications {
        let lanes = self
            .network
            .driving_lanes
            .iter()
            .filter_map(|l| {
                Some((
                    l.index,
                    self.signals.lane_color(
                        l.signal_junction_id?,
                        l.signal_group?,
                        l.approach_direction,
                        l.left_turn_only,
                    ),
                ))
            })
            .collect();
        let crossings = self
            .network
            .crosswalks
            .iter()
            .enumerate()
            .filter_map(|(index, w)| {
                let id = w.signal_junction_id?;
                Some((index, self.signals.color(id, w.signal_group)))
            })
            .collect();
        let rules = self
            .sign_variants
            .state
            .iter()
            .map(|&(index, active)| {
                let sign = self.network.signals[index].conditional.map(|r| r.sign);
                (
                    index,
                    sign.filter(|_| active[0]),
                    sign.filter(|_| active[1]),
                )
            })
            .collect();
        SignalIndications {
            lanes,
            crossings,
            rules,
        }
    }
}
