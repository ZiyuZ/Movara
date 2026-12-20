use super::*;
impl World {
    pub fn compiled_map(&self) -> &Arc<CompiledMap> {
        &self.map
    }
    pub fn network(&self) -> &RoadNetwork {
        &self.map.network
    }

    pub fn vehicles(&self) -> &[Vehicle] {
        &self.traffic.vehicles
    }

    pub fn cyclists(&self) -> &[Vehicle] {
        &self.traffic.cyclists
    }

    pub(in crate::simulation) fn road_users(&self) -> impl Iterator<Item = &Vehicle> {
        self.traffic.vehicles.iter().chain(&self.traffic.cyclists)
    }

    pub fn pedestrians(&self) -> &[Pedestrian] {
        &self.pedestrians.walkers
    }

    pub fn sidewalk_cyclists(&self) -> &[Pedestrian] {
        &self.pedestrians.sidewalk_cyclists
    }

    /// Entity state shared by local and remote road network sessions.
    pub fn entity_snapshots(&self) -> Vec<EntitySnapshot> {
        let ego = self.ego.entity_id;
        let mut entities: Vec<_> = self
            .road_users()
            .map(|vehicle| {
                let is_ego = ego == Some(EntityId(vehicle.id));
                let (length, width, height) = vehicle.dimensions(self.config);
                EntitySnapshot {
                    id: EntityId(vehicle.id),
                    kind: if is_ego {
                        EntityKind::EgoVehicle
                    } else {
                        vehicle.kind
                    },
                    control_mode: if is_ego {
                        self.ego.mode
                    } else {
                        ControlMode::CoreRuleCruise
                    },
                    motion_status: if let Some((contact_id, _)) = vehicle.accident {
                        MotionStatus::AccidentStopped { contact_id }
                    } else if let Some(contact) = &self.contacts.ego_contact
                        && contact.first == EntityId(vehicle.id)
                    {
                        MotionStatus::AccidentStopped {
                            contact_id: contact.id,
                        }
                    } else {
                        MotionStatus::Active
                    },
                    footprint: Footprint::Rectangle { length, width },
                    height,
                    pose: vehicle.pose,
                    linear_velocity: if is_ego && self.ego.external() {
                        self.ego.velocity
                    } else {
                        lane_velocity(vehicle.pose, vehicle.speed)
                    },
                    angular_velocity: if is_ego {
                        self.ego.angular_velocity
                    } else {
                        Vec3::ZERO
                    },
                    acceleration: vehicle.realized_acceleration,
                    speed: vehicle.speed,
                    steering_angle: if is_ego { self.ego.steering } else { 0.0 },
                    brake_light: vehicle.brake_light,
                    left_blinker: vehicle.left_blinker,
                    right_blinker: vehicle.right_blinker,
                    pedestrian_behavior: None,
                }
            })
            .collect();
        entities.extend(
            self.pedestrians
                .walkers
                .iter()
                .chain(&self.pedestrians.sidewalk_cyclists)
                .map(|pedestrian| EntitySnapshot {
                    id: EntityId(pedestrian.id),
                    kind: if pedestrian.is_sidewalk_cyclist() {
                        EntityKind::Cyclist
                    } else {
                        EntityKind::Pedestrian
                    },
                    control_mode: ControlMode::CoreRuleCruise,
                    motion_status: pedestrian
                        .accident
                        .map_or(MotionStatus::Active, |contact_id| {
                            MotionStatus::AccidentStopped { contact_id }
                        }),
                    footprint: pedestrian.footprint(),
                    height: pedestrian.height(),
                    pose: pedestrian.pose,
                    linear_velocity: walking_velocity(pedestrian.pose, pedestrian.speed),
                    angular_velocity: Vec3::ZERO,
                    acceleration: Vec3::ZERO,
                    speed: pedestrian.speed,
                    steering_angle: 0.0,
                    brake_light: false,
                    left_blinker: false,
                    right_blinker: false,
                    pedestrian_behavior: Some(pedestrian.behavior),
                }),
        );
        entities.sort_unstable_by_key(|entity| entity.id);
        entities
    }

    pub fn total_spawned(&self) -> u64 {
        self.traffic.total_spawned
    }

    pub fn total_despawned(&self) -> u64 {
        self.traffic.total_despawned
    }

    pub fn junction_signals(&self) -> Vec<JunctionSignalSnapshot> {
        self.signals.controller.snapshots()
    }

    pub fn signal_controller_config(&self) -> SignalControllerConfig {
        self.signals.controller.config()
    }

    pub fn signal_snapshot(&self) -> SignalSnapshot {
        self.signals.controller.snapshot()
    }

    pub fn ego_contact_active(&self) -> bool {
        self.contacts.ego_contact.is_some()
    }

    pub fn ego_contact_other_id(&self) -> Option<u64> {
        self.contacts.ego_contact.map(|contact| contact.second.0)
    }

    pub fn ego_contact_record(&self) -> Option<ActiveContact> {
        self.contacts.ego_contact
    }

    pub fn environment(&self) -> &EnvironmentState {
        &self.environment.state
    }

    pub fn effective_friction_at(&self, pos: Vec3) -> f64 {
        self.environment
            .state
            .effective_friction_at(pos, &self.environment.surface_patches)
    }

    pub fn hazards(&self) -> &[RoadHazard] {
        &self.environment.hazards
    }
}
