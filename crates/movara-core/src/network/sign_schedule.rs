//! A trial supplies the time origin and any ambiguous source schedules.
//! Regulatory state depends on simulation time, never the host wall clock.
use super::{CoreError, RoadNetwork, SignalMarker3D, TrafficSign};
use crate::EnvironmentState;
use crate::Precipitation;
use crate::road_layout::{SignRule, SignUser, parameter_error};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignWindow {
    /// ISO weekday of the start, Monday=1. An empty list selects every day.
    #[serde(default)]
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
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

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SignCalendar {
    /// Seconds since Monday at 00:00 at the start of the simulation.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub week_start_s: f64,
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
    pub fog_below_m: f64,
    /// Windows are keyed by source signal ID. No timezone conversion.
    #[cfg_attr(feature = "ts-export", ts(optional = nullable))]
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
                .view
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

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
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
    pub(crate) fn compile(sign: TrafficSign, rules: &[SignRule]) -> Option<Self> {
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
