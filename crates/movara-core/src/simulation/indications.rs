use super::*;

use crate::road_layout::parameter_error;
impl World {
    pub fn set_sign_calendar(&mut self, calendar: SignCalendar) -> Result<(), CoreError> {
        calendar.validate(&self.map.network)?;
        self.signals.sign_calendar = calendar;
        self.refresh_signs();
        Ok(())
    }
    pub fn sign_calendar(&self) -> &SignCalendar {
        &self.signals.sign_calendar
    }
    pub fn active_sign(&self, id: &str, bicycle: bool) -> Result<Option<TrafficSign>, CoreError> {
        let sign = self
            .map
            .network
            .view
            .signals
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| parameter_error("signal", format!("Unknown signal {id}")))?;
        Ok(sign.effective_sign(
            &self.environment.state,
            &self.signals.sign_calendar,
            self.scenario.event_time,
            bicycle,
        ))
    }
    pub fn posted_speed_limit(&self, lane: usize, s: f64, bicycle: bool) -> Result<f64, CoreError> {
        let strip = self
            .map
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
    all: std::sync::Arc<Vec<LaneSigns>>,
    bikes: Option<std::sync::Arc<Vec<LaneSigns>>>,
    state: Vec<(usize, [bool; 2])>,
}
impl SignVariants {
    pub(super) fn new(net: &RoadNetwork, cars: &mut std::sync::Arc<Vec<LaneSigns>>) -> Self {
        let state: Vec<_> = net
            .view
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
        cars: &mut std::sync::Arc<Vec<LaneSigns>>,
        env: &EnvironmentState,
        calendar: &SignCalendar,
        seconds: f64,
    ) {
        let mut changed = false;
        for (i, old) in &mut self.state {
            let s = &net.view.signals[*i];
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
        let mut enabled = vec![[true, true]; net.view.signals.len()];
        for &(i, on) in &self.state {
            enabled[i] = on;
        }
        let select = |key: usize| {
            let mut result = (*self.all).clone();
            LaneSigns::select(net, &mut result, |i| enabled[i][key]);
            std::sync::Arc::new(result)
        };
        *cars = select(0);
        self.bikes = self
            .state
            .iter()
            .any(|(_, v)| v[0] != v[1])
            .then(|| select(1));
    }
}
impl World {
    pub(super) fn refresh_signs(&mut self) {
        self.signals.sign_variants.refresh(
            &self.map.network,
            &mut self.signals.lane_signs,
            &self.environment.state,
            &self.signals.sign_calendar,
            self.scenario.event_time,
        );
    }
    pub(super) fn rules_for(&self, bicycle: bool) -> &[LaneSigns] {
        if bicycle && let Some(signs) = &self.signals.sign_variants.bikes {
            return signs;
        }
        &self.signals.lane_signs
    }
    pub(super) fn participant_yields(&self, id: u64, lane: usize, enter: f64, exit: f64) -> bool {
        let bike = self.signals.sign_variants.bikes.is_some()
            && self.vehicle_by_id(id).is_some_and(|v| v.is_cyclist());
        self.rules_for(bike)[lane].must_yield(enter, exit)
    }
}

/// A native motor vehicle's front bumper passed a signal stripe on its
/// executed path. Keep the decision even if the vehicle left the network
/// in the same step. Indication and lane refer to the stripe, not the exit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SignalPassage {
    pub vehicle: u64,
    pub lane_index: usize,
    pub color: crate::SignalColor,
    /// Distance from the start of this step to the stripe.
    pub travel_m: f64,
    pub end_speed_mps: f64,
    pub step: LongitudinalStep,
}

/// Indices refer to the compiled road network shared by the trial and view.
/// A missing entry means the lane or crossing has no signal assignment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SignalIndications {
    pub lanes: Vec<(usize, crate::SignalColor)>,
    pub crossings: Vec<(usize, crate::SignalColor)>,
    pub rules: Vec<(usize, Option<TrafficSign>, Option<TrafficSign>)>,
}
impl World {
    /// All stop-line passages in the last completed step, including green.
    pub fn signal_passages(&self) -> &[SignalPassage] {
        &self.traffic.signal_passages
    }

    pub fn signal_indications(&self) -> SignalIndications {
        let lanes = self
            .map
            .network
            .driving_lanes
            .iter()
            .filter_map(|l| {
                Some((
                    l.index,
                    self.signals
                        .controller
                        .lane_color(l.signal_junction_id?, l.signal_group?, l),
                ))
            })
            .collect();
        let crossings = self
            .map
            .network
            .view
            .crosswalks
            .iter()
            .enumerate()
            .filter_map(|(index, w)| {
                let id = w.signal_junction_id?;
                Some((
                    index,
                    self.signals.controller.walk_color(id, w.signal_group),
                ))
            })
            .collect();
        let rules = self
            .signals
            .sign_variants
            .state
            .iter()
            .map(|&(index, active)| {
                let sign = self.map.network.view.signals[index]
                    .conditional
                    .map(|r| r.sign);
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
