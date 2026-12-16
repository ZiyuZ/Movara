//! OpenDRIVE state shared by in-process clients and the TCP server.
use crate::traffic_model::TrafficModelParams;
use crate::{
    Command, CommandResult, ControlMode, CoreError, EntityId, EnvironmentState, HazardKind,
    NativeConfig, OpenWorldTraffic, PedestrianModel, StepResult, TrafficModelPreset, Vec3,
    WorldSnapshot,
};

/// Steps advance the clock. Each successful step or mutation publishes one revision.
/// The host supplies the initial traffic for each new run, including resets.
pub struct OpenDriveSession {
    traffic: OpenWorldTraffic,
    tick: u64,
    time: f64,
    version: u64,
}

impl OpenDriveSession {
    pub fn new(traffic: OpenWorldTraffic) -> Self {
        Self {
            traffic,
            tick: 0,
            time: 0.0,
            version: 0,
        }
    }

    pub fn traffic(&self) -> &OpenWorldTraffic {
        &self.traffic
    }

    pub fn sim_time(&self) -> f64 {
        self.time
    }

    pub fn ego_entity_id(&self) -> Option<EntityId> {
        self.traffic.vehicles().first().map(|ego| EntityId(ego.id))
    }

    pub fn snapshot(&self) -> WorldSnapshot {
        let traffic = &self.traffic;
        WorldSnapshot {
            events: traffic.scenario_events().to_vec(),
            tick: self.tick,
            sim_time: self.time,
            state_version: self.version,
            signals: traffic.signal_snapshot(),
            junction_signals: traffic.junction_signals(),
            signal_controller: traffic.signal_controller_config(),
            entities: traffic.entity_snapshots(),
            active_contacts: traffic.ego_contact_record().into_iter().collect(),
            environment: *traffic.environment(),
            hazards: traffic.hazards().to_vec(),
        }
    }

    pub fn step(&mut self, dt: f64) -> Result<StepResult, CoreError> {
        let time = self.time + dt;
        if !time.is_finite() {
            return Err(CoreError::InvalidParameter {
                field: "sim_time".to_owned(),
                reason: "must be finite".to_owned(),
            });
        }
        self.traffic.step(dt)?;
        self.tick += 1;
        self.version += 1;
        self.time = time;
        Ok(StepResult {
            from_tick: self.tick - 1,
            to_tick: self.tick,
            dt,
            sim_time: self.time,
            state_version: self.version,
            events: self.traffic.scenario_events().to_vec(),
        })
    }

    fn publish(&mut self) -> CommandResult {
        self.version += 1;
        CommandResult {
            effective_tick: self.tick,
            state_version: self.version,
        }
    }

    pub fn set_sign_calendar(
        &mut self,
        calendar: crate::road_network::SignCalendar,
    ) -> Result<CommandResult, CoreError> {
        self.traffic.set_sign_calendar(calendar)?;
        self.traffic.refresh_initial_traffic_speeds()?;
        Ok(self.publish())
    }

    pub fn set_environment(
        &mut self,
        environment: EnvironmentState,
    ) -> Result<CommandResult, CoreError> {
        self.traffic.set_environment(environment)?;
        self.traffic.refresh_initial_traffic_speeds()?;
        Ok(self.publish())
    }

    pub fn set_traffic_model(
        &mut self,
        preset: TrafficModelPreset,
        params: Option<TrafficModelParams>,
    ) -> Result<CommandResult, CoreError> {
        self.traffic.set_traffic_model_with_params(
            preset,
            params.unwrap_or_else(|| preset.default_params()),
        )?;
        self.traffic.refresh_initial_traffic_speeds()?;
        Ok(self.publish())
    }

    pub fn set_traffic_heterogeneity(&mut self, value: f64) -> Result<CommandResult, CoreError> {
        self.traffic.set_traffic_heterogeneity(value)?;
        self.traffic.refresh_initial_traffic_speeds()?;
        Ok(self.publish())
    }

    pub fn set_native_config(&mut self, config: NativeConfig) -> Result<CommandResult, CoreError> {
        self.traffic.set_native_config(None, config)?;
        Ok(self.publish())
    }

    pub fn set_pedestrian_model(&mut self, model: PedestrianModel) -> CommandResult {
        self.traffic.set_pedestrian_model(model);
        self.publish()
    }

    pub fn trigger_sudden_cross(&mut self) -> bool {
        let triggered = self.traffic.trigger_sudden_cross();
        if triggered {
            self.publish();
        }
        triggered
    }

    pub fn spawn_road_hazard(
        &mut self,
        kind: HazardKind,
        position: Vec3,
        yaw: f64,
    ) -> Result<u64, CoreError> {
        let id = self.traffic.spawn_road_hazard(kind, position, yaw)?;
        self.publish();
        Ok(id)
    }

    pub fn spawn_hazard_ahead_of_ego(
        &mut self,
        kind: HazardKind,
        distance_m: f64,
    ) -> Result<u64, CoreError> {
        let id = self.traffic.spawn_hazard_ahead_of_ego(kind, distance_m)?;
        self.publish();
        Ok(id)
    }

    pub fn clear_road_hazards(&mut self) -> CommandResult {
        self.traffic.clear_road_hazards();
        self.publish()
    }

    pub fn submit_command(&mut self, command: Command) -> Result<CommandResult, CoreError> {
        if let Command::SetEgoControlMode { entity_id, .. }
        | Command::SyncExternalPose { entity_id, .. }
        | Command::ClearContact { entity_id } = &command
            && Some(*entity_id) != self.ego_entity_id()
        {
            return Err(CoreError::InvalidStateTransition {
                entity_id: Some(*entity_id),
                reason: format!("entity {} is not the OpenDRIVE ego vehicle", entity_id.0),
            });
        }
        let traffic = &mut self.traffic;
        match command {
            Command::SetEgoControlMode {
                mode: ControlMode::ExternalControl,
                entity_id,
            } => {
                return Err(CoreError::InvalidStateTransition {
                    entity_id: Some(entity_id),
                    reason: "ExternalControl is not supported in OpenDRIVE traffic mode".into(),
                });
            }
            Command::SetEgoControlMode { mode, .. } => {
                traffic.set_ego_external_physics(mode == ControlMode::ExternalPhysics)?
            }
            Command::SyncExternalPose {
                pose,
                linear_velocity,
                ..
            } => traffic.sync_ego_pose(pose, linear_velocity)?,
            Command::ClearContact { .. } => traffic.clear_ego_contact()?,
            Command::SetSignalOverride { group, color } => {
                traffic.set_signal_override(group, color)
            }
            Command::SetSignalController { config } => traffic.set_signal_controller(config)?,
            Command::SetJunctionSignal {
                junction_id,
                timing,
                override_mode,
            } => traffic.set_junction_signal(junction_id, timing, override_mode)?,
            Command::AdvanceJunctionSignalPhase { junction_id } => {
                traffic.advance_junction_signal_phase(junction_id)?
            }
            command if command.is_scenario_event_command() => {
                traffic.submit_scenario_command(command)?
            }
            _ => {
                return Err(CoreError::InvalidParameter {
                    field: "command".into(),
                    reason: "command not applicable in OpenDRIVE traffic mode".into(),
                });
            }
        }
        Ok(self.publish())
    }
}
