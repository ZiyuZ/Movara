use super::*;

#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum TurnSignal {
    #[default]
    Off,
    Left,
    Right,
    Hazard,
}

impl Vehicle {
    pub(in crate::simulation) fn signal(&mut self, signal: TurnSignal) {
        self.left_blinker = matches!(signal, TurnSignal::Left | TurnSignal::Hazard);
        self.right_blinker = matches!(signal, TurnSignal::Right | TurnSignal::Hazard);
    }
}

/// Held until replaced. Positive steering turns left. A walker uses steer as yaw
/// rate and throttle as pace (0.5 walking, 1 running), with reverse for backsteps.
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EgoControl {
    pub throttle: f64,
    pub brake: f64,
    pub steer: f64,
    pub reverse: bool,
    #[serde(default)]
    pub turn_signal: TurnSignal,
}

#[derive(Clone, Debug)]
struct BusCall {
    bay: Pose3,
    next_headsign: Option<crate::Headsign>,
}

#[derive(Clone, Default, Debug)]
struct BusItinerary {
    calls: std::sync::Arc<[BusCall]>,
    next: usize,
    serving: bool,
}

impl BusItinerary {
    fn from_vehicle(map: &RoadNetwork, car: &Vehicle) -> Self {
        if car.vehicle_model != Some(crate::VehicleModel::HigerA10) {
            return Self::default();
        }
        let Some(trip) = car.motor_trip() else {
            return Self::default();
        };
        let current = (car.curb_remaining > 0.).then_some(BusCall {
            bay: car.pose,
            next_headsign: None,
        });
        let future = trip.calls[trip.served..]
            .iter()
            .filter(|call| call.seconds > 0.)
            .filter_map(|call| {
                Some(BusCall {
                    bay: map.sample_lane_pose(call.lane, call.station).ok()?,
                    next_headsign: call.next_headsign,
                })
            });
        Self {
            calls: current.into_iter().chain(future).collect(),
            serving: car.curb_remaining > 0.,
            next: 0,
        }
    }

    fn open_at(&mut self, car: &mut Vehicle) -> Option<Vec3> {
        // A manual driver can skip an intermediate stop. Only advance
        // at a real, aligned bay, not next to a parallel bus platform.
        let (i, call) = self
            .calls
            .iter()
            .enumerate()
            .skip(self.next)
            .find(|(_, c)| crate::simulation::pedestrians::pickup::at_bay(c.bay, car.pose))?;
        if let Some(text) = call.next_headsign {
            car.headsign = Some(text);
        }
        self.next = i;
        self.serving = true;
        Some(call.bay.position)
    }
}

#[derive(Clone, Debug)]
pub(in crate::simulation) struct EgoState {
    pub(in crate::simulation) entity_id: Option<EntityId>,
    pub(in crate::simulation) mode: ControlMode,
    pub(super) control: EgoControl,
    pub(in crate::simulation) sweep: Option<(Pose3, Vec3)>,
    pub(super) return_to: Option<EntityId>,
    pub(super) service_target: Option<Vec3>,
    // Manual driving suspends the automatic route. Keep it off the vehicle:
    // the normal motion commit assumes the lane always belongs to the path.
    pub(super) itinerary: Option<Arc<MotorTrip>>,
    bus: BusItinerary,
    pub(super) on_sidewalk: bool,
    synced: bool,
    pub(super) velocity: Vec3,
    pub(super) angular_velocity: Vec3,
    pub(super) steering: f64,
    pub(super) blocked: Option<crate::StaticContact>,
}
impl EgoState {
    pub(super) fn finish_bus_call(&mut self) {
        if self.bus.serving {
            self.bus.serving = false;
            self.bus.next += 1;
            self.service_target = self.bus.calls.get(self.bus.next).map(|c| c.bay.position);
        }
    }

    pub(super) fn outbound_headsign(&self) -> Option<crate::Headsign> {
        self.bus.calls.get(self.bus.next)?.next_headsign
    }
    pub(in crate::simulation) fn finish_step(&mut self, locked: bool) {
        self.sweep = None;
        if locked && self.mode == ControlMode::ExternalControl {
            self.blocked = None;
            self.velocity = Vec3::ZERO;
            self.angular_velocity = Vec3::ZERO;
        }
    }
    pub(super) fn new(entity_id: Option<EntityId>) -> Self {
        Self {
            entity_id,
            mode: ControlMode::CoreRuleCruise,
            control: EgoControl::default(),
            sweep: None,
            return_to: None,
            service_target: None,
            itinerary: None,
            bus: BusItinerary::default(),
            on_sidewalk: false,
            synced: false,
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            steering: 0.,
            blocked: None,
        }
    }
    pub(in crate::simulation) fn external(&self) -> bool {
        self.mode != ControlMode::CoreRuleCruise
    }
    pub(in crate::simulation) fn external_id(&self) -> Option<u64> {
        self.entity_id.filter(|_| self.external()).map(|id| id.0)
    }
    pub(in crate::simulation) fn drives(&self, id: u64) -> bool {
        self.external_id() == Some(id)
    }
}
impl World {
    pub fn ego_entity_id(&self) -> Option<EntityId> {
        self.ego.entity_id
    }
    pub(crate) fn manual_participant(&self) -> Option<EntityId> {
        self.ego
            .entity_id
            .filter(|_| self.ego.mode == ControlMode::ExternalControl)
    }

    pub(in crate::simulation) fn ego_pose(&self) -> Option<Pose3> {
        let id = self.ego.entity_id?.0;
        self.vehicle_by_id(id).map(|v| v.pose).or_else(|| {
            self.pedestrians
                .walkers
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.pose)
        })
    }
    pub(in crate::simulation) fn ego_index(&self) -> Option<usize> {
        let id = self.ego.entity_id?;
        self.traffic
            .vehicles
            .binary_search_by_key(&id.0, |v| v.id)
            .ok()
    }
    pub(in crate::simulation) fn ego_vehicle(&self) -> Option<&Vehicle> {
        self.ego_index().map(|i| &self.traffic.vehicles[i])
    }
    pub(in crate::simulation) fn external_ego(&self) -> Option<&Vehicle> {
        self.vehicle_by_id(self.ego.external_id()?)
    }
    pub(in crate::simulation) fn refresh_ego(&mut self) {
        if !self.ego.external() && self.ego_index().is_none() {
            self.ego = EgoState::new(self.traffic.vehicles.first().map(|v| EntityId(v.id)));
            self.contacts.cleared_contact_ids.clear();
            self.contacts.ego_contacts.clear();
        }
    }
    pub fn set_ego_control(&mut self, control: EgoControl) -> Result<(), CoreError> {
        for (field, value, min) in [
            ("throttle", control.throttle, 0.),
            ("brake", control.brake, 0.),
            ("steer", control.steer, -1.),
        ] {
            if !(min..=1.).contains(&value) {
                return Err(crate::road_layout::parameter_error(
                    field,
                    format!("expected a finite value in [{min}, 1]"),
                ));
            }
        }
        if self.ego.mode != ControlMode::ExternalControl {
            return Err(ego_transition_error("ExternalControl required"));
        }
        if self.ego_index().is_none() {
            let walking = self
                .pedestrians
                .walkers
                .iter()
                .any(|p| self.ego.drives(p.id));
            if control.turn_signal != TurnSignal::Off || (!walking && control.reverse) {
                return Err(ego_transition_error(
                    "unsupported control for this participant",
                ));
            }
        }
        self.ego.control = control;
        if let Some(index) = self.ego_index()
            && self.contacts.ego_contacts.is_empty()
        {
            let car = &mut self.traffic.vehicles[index];
            if car.accident.is_none() {
                car.signal(control.turn_signal);
            }
        }
        Ok(())
    }

    pub fn set_ego_door(&mut self, door: crate::VehicleDoor, open: bool) -> Result<(), CoreError> {
        if self.ego.mode != ControlMode::ExternalControl {
            return Err(ego_transition_error("ExternalControl required"));
        }
        let index = self
            .ego_index()
            .ok_or_else(|| ego_transition_error("No controlled car"))?;
        let vehicle = &mut self.traffic.vehicles[index];
        if !vehicle
            .vehicle_model
            .is_some_and(|model| model.has_door(door))
        {
            return Err(ego_transition_error("This vehicle has no such door"));
        }
        if open && vehicle.speed.abs() > 0.01 {
            return Err(ego_transition_error("Stop before opening the door"));
        }
        if open && let Some(target) = self.ego.bus.open_at(vehicle) {
            self.ego.service_target = Some(target);
        }
        if open || vehicle.doors.is_some() {
            vehicle.doors.get_or_insert_default().request(door, open);
        }
        Ok(())
    }

    /// A session has one controlled participant. Hand back before switching.
    pub fn set_ego_control_mode(
        &mut self,
        entity_id: EntityId,
        mode: ControlMode,
    ) -> Result<(), CoreError> {
        let switching = self.ego.entity_id != Some(entity_id);
        if switching && self.ego.external() {
            return Err(ego_transition_error(
                "release the current ego before selecting another vehicle",
            ));
        }
        if !switching && mode == self.ego.mode {
            return Ok(());
        }
        let Ok(index) = self
            .traffic
            .vehicles
            .binary_search_by_key(&entity_id.0, |v| v.id)
        else {
            return self.active_control_mode(entity_id, mode);
        };
        if !self.contacts.ego_contacts.is_empty() || self.traffic.vehicles[index].accident.is_some()
        {
            return Err(ego_transition_error(
                "clear the active contact before takeover",
            ));
        }
        let enabled = mode != ControlMode::CoreRuleCruise;
        if mode != ControlMode::ExternalControl && self.traffic.vehicles[index].doors.is_some() {
            return Err(ego_transition_error("Close the doors before handing back"));
        }
        // Changing external controllers must not lose the original itinerary.
        let itinerary = if self.ego.drives(entity_id.0) {
            self.ego.itinerary.clone()
        } else {
            self.traffic.vehicles[index].trip.clone()
        };
        let bus = if !enabled {
            BusItinerary::default()
        } else if self.ego.drives(entity_id.0) {
            self.ego.bus.clone()
        } else {
            BusItinerary::from_vehicle(self.network(), &self.traffic.vehicles[index])
        };
        let service_target = if enabled {
            if self.ego.drives(entity_id.0) {
                self.ego.service_target
            } else {
                self.scheduled_stop(&self.traffic.vehicles[index])
            }
        } else {
            None
        };
        if enabled {
            self.traffic.vehicles[index].curb_remaining = 0.;
            if let Some(doors) = &mut self.traffic.vehicles[index].doors {
                doors.requested.fill(false);
            }
        }
        if !enabled
            && self.ego.mode == ControlMode::ExternalControl
            && self.traffic.vehicles[index].speed < 0.
        {
            return Err(ego_transition_error(
                "stop reversing before returning to cruise",
            ));
        }
        let takeover = (self.ego.external() && !enabled)
            .then(|| self.automatic_takeover_pose())
            .transpose()?;
        if switching {
            self.contacts.cleared_contact_ids.clear();
        }
        if let Some((lane, s, pose)) = takeover {
            let ego = &mut self.traffic.vehicles[index];
            let body_yaw = ego.pose.yaw;
            let rejoin = lateral::Excursion::rejoin(
                lane,
                s,
                self.map.network.driving_lanes[lane].length - s,
                ego.travel_pose(),
                pose,
            )?;
            if lane != ego.lane_index {
                ego.approach = self
                    .map
                    .network
                    .junction_entry(ego.approach, ego.lane_index, lane);
            }
            ego.lane_index = lane;
            ego.lateral = rejoin;
            ego.pose = pose;
            if let Some(path) = ego.lateral {
                path.apply(&mut ego.pose, s);
            }
            ego.course = Some(ego.pose.yaw);
            ego.pose.yaw = body_yaw;
            ego.s_along_lane = s;
            // The native driver approaches the posted limit with its brakes.
            // Do not silently cut the manual velocity on the handback tick.
            if self.config.traffic_model != crate::TrafficModelPreset::MovaraNative {
                ego.speed = ego.speed.min(
                    self.signals.lane_signs[lane]
                        .limit_at(&self.map.network.driving_lanes[lane], s),
                );
            }
            ego.held_accel = 0.0;
            ego.perceived_accel_timer = 0.0;
            ego.yielding_time = 0.0;
            ego.stopped_s = 0.0;
            ego.queue_time_s = 0.0;
            ego.stop_hold = None;
            ego.departure_delay_s = None;
            ego.planned_successor = None;
        }
        let resume = takeover
            .and_then(|_| self.resume_trip(&self.traffic.vehicles[index], itinerary.as_deref()?));
        let ego = &mut self.traffic.vehicles[index];
        if enabled {
            ego.trip = None;
            ego.lateral = None;
            ego.planned_successor = None;
            ego.junction_grant = None;
            ego.request_since = None;
            ego.lane_change = None;
            ego.left_blinker = false;
            ego.right_blinker = false;
        }
        if self.ego.mode != mode {
            // An internal controller change invalidates observations and
            // decisions, not the state of the chassis. External physics
            // supplies velocity only and owns its own actuator state.
            if self.config.traffic_model != crate::TrafficModelPreset::MovaraNative
                || [self.ego.mode, mode].contains(&ControlMode::ExternalPhysics)
            {
                ego.brake_fraction = 0.0;
                ego.brake_light = false;
                ego.positive_accel = 0.0;
                ego.realized_acceleration = Vec3::ZERO;
            }
            if let Some(driver) = self.traffic.native_drivers.get_mut(&ego.id) {
                driver.reset();
            }
            ego.carla_tm = None;
            ego.lc2013 = Default::default();
            ego.longitudinal_step = None;
        }
        if let Some(trip) = resume {
            ego.planned_successor = trip.next();
            if self.config.traffic_model == crate::TrafficModelPreset::CarlaTm {
                ego.carla_tm
                    .get_or_insert_default()
                    .set_route(&trip.remaining()[1..]);
            }
            ego.trip = Some(Arc::new(trip));
        }
        self.ego = EgoState::new(Some(entity_id));
        if enabled {
            self.ego.itinerary = itinerary;
        }
        self.ego.mode = mode;
        self.ego.service_target = service_target;
        self.ego.bus = bus;
        self.ego.velocity = ego.road_velocity();
        self.ego.angular_velocity.z = ego.yaw_rate(ego.dimensions(self.config).0);
        self.ego.steering = ego.steering_angle;
        Ok(())
    }

    /// Sync ego vehicle 3D pose and linear velocity from external physics.
    pub fn sync_ego_pose(&mut self, pose: Pose3, linear_velocity: Vec3) -> Result<(), CoreError> {
        if self.ego.mode != ControlMode::ExternalPhysics {
            return Err(ego_transition_error("ego external physics is disabled"));
        }
        let i = self
            .ego_index()
            .ok_or_else(|| ego_transition_error("no ego vehicle"))?;
        let ego = &mut self.traffic.vehicles[i];
        pose.validate_finite("pose")?;
        linear_velocity.validate_finite("linear_velocity")?;
        let speed = ensure_finite("speed", linear_velocity.x.hypot(linear_velocity.y))?;
        let previous = self
            .ego
            .sweep
            .map_or(if self.ego.synced { ego.pose } else { pose }, |v| v.0);
        self.ego.sweep = Some((previous, linear_velocity));
        self.ego.synced = true;
        ego.pose = pose;
        ego.course = None;
        ego.speed = speed;
        self.ego.velocity = linear_velocity;
        Ok(())
    }

    /// Release all ego locks. A still overlapping pair must first separate.
    pub fn clear_ego_contact(&mut self) -> Result<(), CoreError> {
        let contacts = std::mem::take(&mut self.contacts.ego_contacts);
        if contacts.is_empty() {
            return Err(ego_transition_error("no active ego contact"));
        }
        self.contacts
            .cleared_contact_ids
            .extend(contacts.iter().map(|c| c.second.0));
        self.release_accidents(|id, _| contacts.binary_search_by_key(&id, |c| c.id).is_ok());
        Ok(())
    }

    pub(super) fn release_accidents(
        &mut self,
        released: impl Fn(crate::ContactId, Option<u64>) -> bool,
    ) {
        for car in self
            .traffic
            .vehicles
            .iter_mut()
            .chain(&mut self.traffic.cyclists)
        {
            if car
                .accident
                .is_some_and(|(id, other)| released(id, Some(other)))
            {
                car.accident = None;
                car.signal(if self.ego.drives(car.id) {
                    self.ego.control.turn_signal
                } else {
                    TurnSignal::Off
                });
                car.brake_light = false;
            }
        }
        for p in self.pedestrians.walkers.iter_mut() {
            if p.accident.is_some_and(|id| released(id, None)) {
                p.accident = None;
            }
        }
    }
}

pub(in crate::simulation) fn ego_transition_error(reason: &str) -> CoreError {
    CoreError::InvalidStateTransition {
        entity_id: None,
        reason: reason.to_owned(),
    }
}
