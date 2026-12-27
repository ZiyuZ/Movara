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
        timing.validate_coverage(&self.map.network, junction_id)?;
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
        self.spawn_sized_hazard(kind, position, yaw, kind.dimensions().into())
    }

    pub(crate) fn spawn_sized_hazard(
        &mut self,
        kind: HazardKind,
        position: Vec3,
        yaw: f64,
        dimensions: [f64; 3],
    ) -> Result<u64, CoreError> {
        if dimensions.iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Err(CoreError::InvalidParameter {
                field: "dimensions".into(),
                reason: "Expected positive finite hazard dimensions".into(),
            });
        }
        let id = self.next_entity_id;
        let mut hazard = RoadHazard::new(id, kind, position, yaw)?;
        [hazard.length, hazard.width, hazard.height] = dimensions;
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
            .ego_pose()
            .ok_or_else(|| ego_transition_error("no ego vehicle"))?;
        let position = RoadHazard::position_ahead(ego, distance_m)?;
        self.spawn_road_hazard(kind, position, ego.yaw)
    }

    pub fn clear_road_hazards(&mut self) {
        let hazards = std::mem::take(&mut self.environment.hazards);
        let removed = |id| hazards.iter().any(|h| h.id == id);
        self.contacts.cleared_contact_ids.retain(|&id| !removed(id));
        let mut released = Vec::new();
        self.contacts.ego_contacts.retain(|contact| {
            if removed(contact.second.0) {
                released.push(contact.id);
                false
            } else {
                true
            }
        });
        self.release_accidents(|id, other| other.is_some_and(removed) || released.contains(&id));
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
                if preset == TrafficModelPreset::CarlaTm
                    && let Some(trip) = &vehicle.trip
                {
                    vehicle
                        .carla_tm
                        .get_or_insert_default()
                        .set_route(&trip.remaining()[1..]);
                }
                vehicle.planned_successor = vehicle.trip.as_ref().and_then(|t| t.next());
                vehicle.perceived_accel_timer = 0.0;
            }
            self.config.traffic_model = preset;
        }
    }

    pub fn set_traffic_model(&mut self, preset: TrafficModelPreset) -> Result<(), CoreError> {
        self.set_traffic_model_with_params(preset, preset.default_params())
    }

    pub fn set_traffic_model_with_params(
        &mut self,
        preset: TrafficModelPreset,
        mut params: TrafficModelParams,
    ) -> Result<(), CoreError> {
        params.validate()?;
        if preset != self.traffic_model() {
            self.validate_demand_model(preset)?;
        }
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
