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
        self.traffic
            .vehicles
            .iter()
            .chain(self.traffic.cyclists.iter().filter(|b| !b.on_path()))
    }

    pub fn pedestrians(&self) -> &[Pedestrian] {
        &self.pedestrians.walkers
    }

    pub(super) fn scheduled_stop(&self, vehicle: &Vehicle) -> Option<Vec3> {
        if vehicle.curb_remaining > 0. {
            return Some(vehicle.pose.position);
        }
        let trip = vehicle.motor_trip()?;
        let stop = trip.calls[trip.served..]
            .iter()
            .find(|call| call.seconds > 0.)?;
        self.map
            .network
            .sample_lane_pose(stop.lane, stop.station)
            .ok()
            .map(|p| p.position)
    }

    /// Entity state shared by local and remote road network sessions.
    pub fn entity_snapshots(&self) -> Vec<EntitySnapshot> {
        let ego = self.ego.entity_id;
        let mut entities: Vec<_> = self
            .traffic
            .vehicles
            .iter()
            .chain(&self.traffic.cyclists)
            .map(|vehicle| {
                let is_ego = ego == Some(EntityId(vehicle.id));
                let service_headsign = if is_ego && self.ego.external() {
                    self.ego.outbound_headsign()
                } else {
                    None
                };
                let (length, width, height) = vehicle.dimensions(self.config);
                EntitySnapshot {
                    id: EntityId(vehicle.id),
                    vehicle_body: vehicle.vehicle_body,
                    vehicle_model: vehicle.vehicle_model,
                    headsign: vehicle.headsign,
                    service_headsign,
                    service_target: if is_ego && self.ego.external() {
                        self.ego.service_target
                    } else {
                        self.scheduled_stop(vehicle)
                    },
                    doors: vehicle.doors,
                    dropoff_bay: if is_ego && self.ego.external() {
                        self.pedestrians.walk_streams.iter().find_map(|stream| {
                            stream.open_bay(self.ego.service_target, vehicle, service_headsign)
                        })
                    } else {
                        None
                    },
                    pickup: None,
                    curb_fraction: None,
                    backpack: None,
                    alighted: self
                        .pedestrians
                        .alighted
                        .get(&vehicle.id)
                        .copied()
                        .map(EntityId),
                    boarded: self
                        .pedestrians
                        .boarded
                        .get(&vehicle.id)
                        .copied()
                        .map(EntityId),
                    rider: vehicle.rider.map(|r| r.snapshot),
                    kind: if is_ego && !vehicle.is_cyclist() {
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
                    } else if let Some(contact) = self.contacts.ego_contacts.first()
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
                        vehicle.road_velocity()
                    },
                    angular_velocity: if is_ego && self.ego.external() {
                        self.ego.angular_velocity
                    } else {
                        Vec3::new(0., 0., vehicle.yaw_rate(length))
                    },
                    acceleration: vehicle.realized_acceleration,
                    speed: vehicle.speed,
                    steering_angle: if is_ego && self.ego.external() {
                        self.ego.steering
                    } else {
                        vehicle.steering_angle
                    },
                    brake_light: vehicle.brake_light,
                    left_blinker: vehicle.left_blinker,
                    right_blinker: vehicle.right_blinker,
                    reverse_light: vehicle.speed < -0.01
                        || (is_ego
                            && self.ego.mode == ControlMode::ExternalControl
                            && self.ego.control.reverse),
                    pedestrian_behavior: vehicle.rider.and_then(|r| r.path).map(|p| p.behavior),
                }
            })
            .collect();
        entities.extend(self.pedestrians.walkers.iter().map(|pedestrian| {
            let motion = pedestrian.walk.motion;
            EntitySnapshot {
                id: EntityId(pedestrian.id),
                vehicle_body: None,
                vehicle_model: None,
                headsign: None,
                service_target: None,
                service_headsign: None,
                dropoff_bay: None,
                pickup: pedestrian.pickup(),
                curb_fraction: pedestrian.transfer_curb_fraction(),
                backpack: pedestrian.walk.backpack,
                boarded: None,
                alighted: None,
                doors: None,
                rider: None,
                kind: EntityKind::Pedestrian,
                control_mode: if self.ego.drives(pedestrian.id) {
                    self.ego.mode
                } else {
                    ControlMode::CoreRuleCruise
                },
                motion_status: pedestrian
                    .accident
                    .map_or(MotionStatus::Active, |contact_id| {
                        MotionStatus::AccidentStopped { contact_id }
                    }),
                footprint: pedestrian.footprint(),
                height: pedestrian.height(),
                pose: pedestrian.pose,
                linear_velocity: motion.map_or_else(
                    || walking_velocity(pedestrian.pose, pedestrian.speed),
                    |m| m.velocity,
                ),
                angular_velocity: if self.ego.drives(pedestrian.id) {
                    self.ego.angular_velocity
                } else {
                    motion.map_or(Vec3::ZERO, |m| Vec3::new(0., 0., m.yaw_rate))
                },
                acceleration: motion.map_or(Vec3::ZERO, |m| m.acceleration),
                speed: pedestrian.speed,
                steering_angle: if self.ego.drives(pedestrian.id) {
                    self.ego.steering
                } else {
                    0.
                },
                brake_light: false,
                left_blinker: false,
                right_blinker: false,
                reverse_light: false,
                pedestrian_behavior: (!self.ego.drives(pedestrian.id) || self.ego.on_sidewalk)
                    .then_some(pedestrian.behavior),
            }
        }));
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

    /// The current fixed obstacle, released as the ego moves clear.
    pub fn static_contact(&self) -> Option<crate::StaticContact> {
        self.ego.blocked
    }

    /// All latched ego contacts in increasing contact ID order.
    pub fn ego_contacts(&self) -> &[ActiveContact] {
        &self.contacts.ego_contacts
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
