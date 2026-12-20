use super::*;
impl World {
    pub(super) fn plan_lane_changes(
        &self,
        dt: f64,
        signals: &JunctionSignalController,
        proposals: &BTreeMap<u64, crate::simulation::AgentAction>,
        near: &crate::simulation::spatial::Neighborhood,
    ) -> Result<LanePlan, CoreError> {
        let motor_model = self.traffic_model();
        let mut occupants = vec![Vec::new(); self.map.network.driving_lanes.len()];
        // An externally controlled pose has no current lane station.
        let mut by_lane: Vec<_> = self
            .road_users()
            .filter(|v| !self.ego.drives(v.id))
            .collect();
        by_lane.sort_by(|a, b| {
            a.lane_index
                .cmp(&b.lane_index)
                .then_with(|| b.s_along_lane.total_cmp(&a.s_along_lane))
                .then(a.id.cmp(&b.id))
        });
        for vehicle in &by_lane {
            occupy(&self.map.network, &mut occupants, vehicle);
        }
        let native = motor_model == TrafficModelPreset::MovaraNative;
        // Job slots follow the fixed lane order throughout perception and planning.
        let mut jobs = Vec::new();
        if native {
            jobs.reserve(by_lane.len());
            for (index, v) in by_lane.iter().enumerate() {
                if !v.is_cyclist() && v.accident.is_none() {
                    jobs.push(DriverJob {
                        index,
                        driver: self
                            .traffic
                            .native_drivers
                            .get(&v.id)
                            .cloned()
                            .unwrap_or_default(),
                        decision: None,
                    });
                }
            }
            update_independently(&mut jobs, |_: &mut (), job| {
                job.driver.observe_near(self, by_lane[job.index], near)
            })?;
        }
        let mut samples = jobs.iter();
        let mut scratch = LaneScratch::default();
        let mut planned = Vec::with_capacity(by_lane.len());
        let delays = by_lane
            .iter()
            .any(|v| v.review_due(self.scenario.event_time))
            .then(|| crate::simulation::routing::Delays::observe(&self.traffic.vehicles));
        for original in by_lane {
            let mut vehicle = original.clone();
            vehicle.lane_change_cooldown_s = (vehicle.lane_change_cooldown_s - dt).max(0.0);
            if let Some(next) = proposals.get(&vehicle.id).and_then(|a| a.next_lane_index) {
                vehicle.planned_successor = Some(next);
            }
            let alternative = delays
                .as_ref()
                .and_then(|d| self.review_trip(&mut vehicle, d));
            let route_selected = native
                && vehicle.planned_successor.is_some_and(|i| {
                    self.map.network.driving_lanes[vehicle.lane_index]
                        .successors
                        .contains(&i)
                });
            if vehicle.accident.is_some() {
                planned.push(vehicle);
                continue;
            }
            let driver = if native && !vehicle.is_cyclist() {
                samples.next().map(|j| &j.driver)
            } else {
                None
            };
            let lane = &self.map.network.driving_lanes[vehicle.lane_index];
            let can_change = driver.is_none()
                || (vehicle.lane_change.is_none()
                    && (lane.left_adjacent_lane.is_some() || lane.right_adjacent_lane.is_some()));
            let required = vehicle.planned_change(&self.map.network);
            let consider_change = if vehicle.trip.is_some() {
                required.is_some() || alternative.is_some()
            } else {
                vehicle.carla_tm_lane_changes() && !route_selected
            };
            if consider_change && can_change {
                let view = driver.as_ref().map(|d| d.frame.as_ref());
                let perceived = view.map(|f| scratch.project(f, self));
                self.plan_lane_change(
                    &mut vehicle,
                    perceived.unwrap_or(&occupants),
                    signals,
                    view,
                    dt,
                    required.or_else(|| alternative.as_ref().map(|(r, _)| r.lanes[0])),
                )?;
                // Drivers decide from delayed observations. Commit against
                // the live target lane in stable order so concurrent proposals
                // from opposite sides cannot claim the same gap.
                if native && let Some(change) = vehicle.lane_change {
                    let station = change.target_station(&self.map.network, vehicle.s_along_lane);
                    let horizon = change.signal_lead_s + change.duration_s;
                    let margin = self.config.vehicle_length
                        + driver_parameters(self.traffic_model_params(), vehicle.driver_profile)
                            .min_gap_m;
                    if occupants[change.target_lane].iter().any(|&(_, s, v)| {
                        let gap = s - station;
                        let projected = gap + (v - vehicle.speed) * horizon;
                        gap.abs() < margin || projected * gap.signum() < margin
                    }) {
                        vehicle.lane_change = None;
                    }
                }
                if vehicle.lane_change.is_some()
                    && let Some((route, gain)) = alternative
                {
                    vehicle.trip.as_mut().unwrap().propose_change(
                        route,
                        gain,
                        self.scenario.event_time,
                    );
                }
            } else {
                vehicle.lc2013 = Default::default();
            }
            if original.lane_change.is_none()
                && let Some(change) = vehicle.lane_change
            {
                occupants[change.target_lane].push((
                    vehicle.id,
                    change.target_station(&self.map.network, vehicle.s_along_lane),
                    vehicle.speed,
                ));
            }
            planned.push(vehicle);
        }
        if motor_model == TrafficModelPreset::CarlaTm {
            crate::simulation::carla_driver::plan(
                &self.map.network,
                &self.map.carla_tm_crossings,
                &mut planned,
                self.scenario.event_time,
                self.traffic.dawdle_seed,
            );
        }
        Ok(LanePlan {
            planned,
            occupants,
            jobs,
        })
    }
}
