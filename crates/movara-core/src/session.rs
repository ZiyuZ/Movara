//! A revisioned road network session shared by in-process and remote clients.
use crate::{
    Command, CommandOutcome, CommandResult, CoreError, EntityId, StepResult, World, WorldSnapshot,
};

/// Steps advance the clock. Each successful step or mutation publishes one revision.
/// The host supplies the initial traffic for each new run, including resets.
pub struct Session {
    traffic: World,
    tick: u64,
    time: f64,
    version: u64,
}

impl Session {
    pub fn new(traffic: World) -> Self {
        Self {
            traffic,
            tick: 0,
            time: 0.0,
            version: 0,
        }
    }

    pub fn traffic(&self) -> &World {
        &self.traffic
    }

    pub fn sim_time(&self) -> f64 {
        self.time
    }

    pub fn ego_entity_id(&self) -> Option<EntityId> {
        self.traffic.ego_entity_id()
    }

    /// Release held controls on disconnect without changing the participant or ownership mode.
    pub fn release_input(&mut self) -> Result<bool, CoreError> {
        let Some(entity_id) = self.traffic.manual_participant() else {
            return Ok(false);
        };
        self.submit_command(Command::SetEgoControl {
            entity_id,
            control: Default::default(),
        })?;
        Ok(true)
    }

    pub fn snapshot(&self) -> WorldSnapshot {
        let traffic = &self.traffic;
        WorldSnapshot {
            event_statuses: traffic.event_statuses(),
            events: traffic.scenario_events().to_vec(),
            tick: self.tick,
            sim_time: self.time,
            state_version: self.version,
            signals: traffic.signal_snapshot(),
            junction_signals: traffic.junction_signals(),
            signal_controller: traffic.signal_controller_config(),
            entities: traffic.entity_snapshots(),
            impacts: traffic.impacts().to_vec(),
            active_contacts: traffic.ego_contacts().to_vec(),
            static_contact: traffic.static_contact(),
            walking_policy: traffic.walking_policy(),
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
        self.traffic.admit_at_time(time)?;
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

    pub fn submit_command(&mut self, command: Command) -> Result<CommandResult, CoreError> {
        if let Command::SetEgoControl { entity_id, .. }
        | Command::SetEgoDoor { entity_id, .. }
        | Command::SyncExternalPose { entity_id, .. }
        | Command::ClearContact { entity_id } = &command
            && Some(*entity_id) != self.ego_entity_id()
        {
            return Err(CoreError::InvalidStateTransition {
                entity_id: Some(*entity_id),
                reason: format!("entity {} is not the controlled participant", entity_id.0),
            });
        }
        let traffic = &mut self.traffic;
        let mut outcome = CommandOutcome::Applied;
        match command {
            Command::SetSignCalendar { calendar } => {
                traffic.set_sign_calendar(calendar)?;
                traffic.refresh_initial_traffic_speeds()?;
            }
            Command::SetWalkingPolicy { policy } => traffic.set_walking_policy(policy)?,
            Command::SetEnvironment { environment } => {
                traffic.set_environment(environment)?;
                traffic.refresh_initial_traffic_speeds()?;
            }
            Command::SetTrafficModel { preset, params } => {
                traffic.set_traffic_model_with_params(
                    preset,
                    params.unwrap_or_else(|| preset.default_params()),
                )?;
                traffic.refresh_initial_traffic_speeds()?;
            }
            Command::SetTrafficHeterogeneity { value } => {
                traffic.set_traffic_heterogeneity(value)?;
                traffic.refresh_initial_traffic_speeds()?;
            }
            Command::SetNativeDriverConfig { config } => {
                traffic.set_native_driver_config(None, config)?
            }
            Command::SetPedestrianModel { model } => traffic.set_pedestrian_model(model),
            Command::TriggerSuddenCross => {
                outcome = CommandOutcome::SuddenCross {
                    triggered: traffic.trigger_sudden_cross(),
                }
            }
            Command::TriggerPedestrianCross { pedestrian_id } => {
                outcome = CommandOutcome::SuddenCross {
                    triggered: traffic.trigger_crossing_for(Some(pedestrian_id)),
                }
            }
            Command::SpawnSizedHazard {
                kind,
                position,
                yaw,
                dimensions,
            } => {
                outcome = CommandOutcome::HazardSpawned {
                    id: traffic.spawn_sized_hazard(kind, position, yaw, dimensions)?,
                }
            }
            Command::SpawnHazard {
                kind,
                position,
                yaw,
            } => {
                outcome = CommandOutcome::HazardSpawned {
                    id: traffic.spawn_road_hazard(kind, position, yaw)?,
                }
            }
            Command::SpawnHazardAheadOfEgo { kind, distance_m } => {
                outcome = CommandOutcome::HazardSpawned {
                    id: traffic.spawn_hazard_ahead_of_ego(kind, distance_m)?,
                }
            }
            Command::ClearHazards => traffic.clear_road_hazards(),
            Command::SetEgoControlMode { entity_id, mode } => {
                traffic.set_ego_control_mode(entity_id, mode)?
            }
            Command::SetEgoControl { control, .. } => traffic.set_ego_control(control)?,
            Command::SetEgoDoor { door, open, .. } => traffic.set_ego_door(door, open)?,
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
            command @ (Command::RegisterScenarioEvents { .. }
            | Command::TriggerScenarioEventNow { .. }
            | Command::CancelScenarioEvent { .. }) => traffic.submit_scenario_command(command)?,
        }
        if !matches!(outcome, CommandOutcome::SuddenCross { triggered: false }) {
            self.version += 1;
        }
        Ok(CommandResult {
            effective_tick: self.tick,
            state_version: self.version,
            outcome,
        })
    }
}
