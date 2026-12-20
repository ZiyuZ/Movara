use super::*;
impl World {
    pub fn set_signal_controller(
        &mut self,
        config: SignalControllerConfig,
    ) -> Result<(), CoreError> {
        self.signals.controller.set_signal_controller(config)
    }

    pub fn set_junction_signal(
        &mut self,
        junction_id: u64,
        timing: JunctionTiming,
        override_mode: JunctionSignalOverride,
    ) -> Result<(), CoreError> {
        self.signals
            .controller
            .set_junction_signal(junction_id, timing, override_mode)
    }

    pub fn advance_junction_signal_phase(&mut self, junction_id: u64) -> Result<(), CoreError> {
        self.signals
            .controller
            .advance_junction_signal_phase(junction_id)
    }

    pub fn set_signal_override(
        &mut self,
        group: SignalGroup,
        color: Option<crate::signal::SignalColor>,
    ) {
        self.signals.controller.set_group_override(group, color);
    }

    pub fn set_environment(&mut self, environment: EnvironmentState) -> Result<(), CoreError> {
        environment.validate()?;
        self.environment.state = environment;
        self.refresh_signs();
        Ok(())
    }

    pub fn set_surface_patches(&mut self, patches: Vec<SurfacePatch>) -> Result<(), CoreError> {
        for patch in &patches {
            patch.validate()?;
        }
        self.environment.surface_patches = patches;
        Ok(())
    }

    pub fn spawn_road_hazard(
        &mut self,
        kind: HazardKind,
        position: Vec3,
        yaw: f64,
    ) -> Result<u64, CoreError> {
        let id = self.next_entity_id;
        let hazard = RoadHazard::new(id, kind, position, yaw)?;
        self.environment.hazards.push(hazard);
        self.next_entity_id += 1;
        Ok(id)
    }

    pub fn spawn_hazard_ahead_of_ego(
        &mut self,
        kind: HazardKind,
        distance_m: f64,
    ) -> Result<u64, CoreError> {
        let ego = self
            .ego_vehicle()
            .ok_or_else(|| ego_transition_error("no ego vehicle"))?
            .pose;
        let position = RoadHazard::position_ahead(ego, distance_m)?;
        self.spawn_road_hazard(kind, position, ego.yaw)
    }

    pub fn clear_road_hazards(&mut self) {
        for hazard in &self.environment.hazards {
            self.contacts.cleared_contact_ids.remove(&hazard.id);
        }
        if self.contacts.ego_contact.is_some_and(|contact| {
            self.environment
                .hazards
                .iter()
                .any(|hazard| hazard.id == contact.second.0)
        }) {
            self.contacts.ego_contact = None;
        }
        for car in &mut self.traffic.vehicles {
            if car
                .accident
                .is_some_and(|(_, other)| self.environment.hazards.iter().any(|h| h.id == other))
            {
                car.accident = None;
            }
        }
        self.environment.hazards.clear();
    }

    fn switch_preset(&mut self, preset: TrafficModelPreset) {
        if self.config.traffic_model != preset {
            for driver in self.traffic.native_drivers.values_mut() {
                driver.reset();
            }
            for vehicle in &mut self.traffic.vehicles {
                vehicle.brake_fraction = 0.0;
                vehicle.carla_tm = None;
                vehicle.lc2013 = Default::default();
                if preset == TrafficModelPreset::CarlaTm {
                    vehicle.trip = None;
                }
                vehicle.planned_successor = vehicle.trip.as_ref().and_then(|t| t.next());
                vehicle.perceived_accel_timer = 0.0;
            }
            self.config.traffic_model = preset;
        }
    }

    pub fn set_traffic_model(&mut self, preset: TrafficModelPreset) {
        self.switch_preset(preset);
        self.traffic.traffic_model_params = TrafficModelParams {
            target_vehicle_count: self.traffic.traffic_model_params.target_vehicle_count,
            ..preset.default_params()
        };
    }

    pub fn set_traffic_model_with_params(
        &mut self,
        preset: TrafficModelPreset,
        mut params: TrafficModelParams,
    ) -> Result<(), CoreError> {
        params.validate()?;
        if let Some(target) = params.target_vehicle_count {
            if target > self.config.target_vehicle_count {
                self.fill_traffic_density(target)?;
            }
            self.config.target_vehicle_count = target;
        } else {
            params.target_vehicle_count = self.traffic.traffic_model_params.target_vehicle_count;
        }
        self.switch_preset(preset);
        self.traffic.traffic_model_params = params;
        Ok(())
    }

    pub fn target_vehicle_count(&self) -> usize {
        self.config.target_vehicle_count
    }

    pub fn set_traffic_params(&mut self, params: TrafficModelParams) -> Result<(), CoreError> {
        self.set_traffic_model_with_params(self.traffic_model(), params)
    }

    pub fn traffic_model_params(&self) -> TrafficModelParams {
        self.traffic.traffic_model_params
    }

    pub fn traffic_model(&self) -> TrafficModelPreset {
        self.config.traffic_model
    }

    pub fn traffic_heterogeneity(&self) -> f64 {
        self.config.heterogeneity
    }

    pub fn set_traffic_heterogeneity(&mut self, heterogeneity: f64) -> Result<(), CoreError> {
        validate_heterogeneity(heterogeneity)?;
        if heterogeneity != self.config.heterogeneity {
            self.config.heterogeneity = heterogeneity;
            for vehicle in &mut self.traffic.vehicles {
                vehicle.driver_profile =
                    self.traffic.driver_mix.assign(vehicle.id, heterogeneity).1;
                vehicle.perceived_accel_timer = vehicle.driver_profile.reaction_delay_s;
                vehicle.held_accel = 0.0;
            }
        }
        Ok(())
    }
}
