use super::*;
impl World {
    /// Plan from the current world and publish only after all fallible stages succeed.
    pub(in crate::simulation) fn step_traffic(
        &mut self,
        dt: f64,
        intents: &BTreeMap<EntityId, crate::events::VehicleIntent>,
        proposals: &BTreeMap<u64, crate::simulation::AgentAction>,
    ) -> Result<TrafficStepStats, CoreError> {
        crate::math::validate_dt(dt)?;
        let signals = self.advance_traffic_signals(dt)?;
        let near = crate::simulation::spatial::Neighborhood::new(self);
        let walkers = || self.move_walkers(&signals, dt, &near);
        let lanes = || self.plan_lane_changes(dt, &signals, proposals, &near);
        #[cfg(not(target_arch = "wasm32"))]
        let (pedestrians, plan) = if self.traffic.vehicles.len() >= 16 {
            rayon::join(walkers, lanes)
        } else {
            (walkers(), lanes())
        };
        #[cfg(target_arch = "wasm32")]
        let (pedestrians, plan) = (walkers(), lanes());
        let mut pedestrians = pedestrians?;
        let sidewalk_cyclists = self.advance_sidewalk_cyclists(&pedestrians, dt)?;
        let pedestrian_count = pedestrians.len();
        pedestrians.extend(sidewalk_cyclists);
        let plan = plan?;
        let mut motion =
            self.propose_road_motion(dt, plan, &signals, &pedestrians, intents, proposals)?;
        for p in pedestrians.drain(pedestrian_count..) {
            if !self.ego.drives(p.id) {
                let mut b = self.vehicle_by_id(p.id).expect("path rider").clone();
                b.follow_path(&p);
                motion.cyclists.push(b);
            }
        }
        motion.cyclists.sort_unstable_by_key(|b| b.id);
        let (ego, samples) = self.drive_ego(
            &mut motion.vehicles,
            &mut motion.cyclists,
            &mut pedestrians,
            dt,
        )?;
        let contacts = self.settle_motion(dt, &mut motion, &mut pedestrians, samples)?;
        if self.pedestrian_model() == crate::simulation::PedestrianModel::MovaraNative {
            for (previous, person) in self.pedestrians.walkers.iter().zip(&mut pedestrians) {
                if !self.ego.drives(person.id) {
                    person.record_walk_motion(previous, dt);
                }
            }
        }
        for car in &mut motion.vehicles {
            car.commit_trip(self, &mut motion.trip_events)?;
        }
        let mut entry_rng = self.traffic.entry_rng;
        let mut next_entity_id = self.next_entity_id;
        let spawned_count = self.replenish_vehicles(
            &mut motion,
            &pedestrians,
            &mut entry_rng,
            &mut next_entity_id,
        )?;
        let ProposedMotion {
            mut vehicles,
            cyclists,
            mut drivers,
            rng,
            cyclist_rng,
            despawned_count,
            ..
        } = motion;
        let cyclists =
            self.replenish_cyclists(&mut next_entity_id, &vehicles, cyclists, &pedestrians)?;

        self.update_ego_contact(&vehicles, &cyclists, &pedestrians, &contacts.impacts);
        // Publish warning lights on the impact tick itself, including external contacts.
        for car in &mut vehicles {
            if car.accident.is_some()
                || (ego.drives(car.id) && !self.contacts.ego_contacts.is_empty())
            {
                car.signal(crate::TurnSignal::Hazard);
                car.brake_light = true;
            }
        }
        drivers.retain(|id, _| vehicles.binary_search_by_key(id, |v| v.id).is_ok());
        self.traffic.native_drivers = drivers;
        self.ego = ego;
        self.ego.finish_step(!self.contacts.ego_contacts.is_empty());
        self.contacts.last_impacts = contacts.impacts;
        self.contacts.static_stops = contacts.static_stops;
        self.traffic.trip_events = motion.trip_events;
        self.traffic.entry_rng = entry_rng;
        self.signals.controller = signals;
        self.traffic.rng = rng;
        self.traffic.cyclist_rng = cyclist_rng;
        self.next_entity_id = next_entity_id;
        self.traffic.total_spawned += spawned_count as u64;
        self.traffic.total_despawned += despawned_count as u64;
        self.traffic.vehicles = vehicles;
        self.refresh_ego();
        self.traffic.cyclists = cyclists;
        self.pedestrians.walkers = pedestrians;
        self.complete_pickups();
        Ok(TrafficStepStats {
            active_count: self.traffic.vehicles.len(),
            spawned_count,
            despawned_count,
        })
    }

    pub(super) fn advance_traffic_signals(
        &self,
        dt: f64,
    ) -> Result<JunctionSignalController, CoreError> {
        let mut signals = self.signals.controller.clone();
        let mut demand = BTreeMap::<_, JunctionDemand>::new();
        for vehicle in self.road_users().filter(|v| !self.ego.drives(v.id)) {
            let lane = &self.map.network.driving_lanes[vehicle.lane_index];
            if let Some((id, group)) = lane.signal_junction_id.zip(lane.signal_group) {
                let distance = self.signal_stop(lane, vehicle.dimensions(self.config).0)
                    - vehicle.s_along_lane;
                let distance = if distance.abs() < 1e-6 { 0.0 } else { distance };
                let entry = demand.entry(id).or_default();
                if lane.left_turn_only {
                    entry.observe_left_approach(group, distance, vehicle.speed);
                } else {
                    entry.observe_approach(group, distance, vehicle.speed);
                }
                if let Some(approach) = lane.approach_direction {
                    entry.observe_approach_direction(approach, distance, vehicle.speed);
                }
            }
            if vehicle.s_along_lane <= 35.0 && vehicle.speed < 1.5 {
                for &(id, direction) in &self.map.downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::TwoPhase {
                        demand.entry(id).or_default().downstream[direction] += 1.0;
                    }
                }
                for &(id, direction) in &self.map.through_downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::ProtectedLeft {
                        demand.entry(id).or_default().downstream[direction] += 1.0;
                    }
                }
                for &(id, direction) in &self.map.left_downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::ProtectedLeft {
                        demand.entry(id).or_default().left_downstream[direction] += 1.0;
                    }
                }
                for &(id, slot) in &self.map.approach_downstream_signals[vehicle.lane_index] {
                    if signals.phasing_scheme(id) == PhasingScheme::SplitApproach {
                        demand.entry(id).or_default().approach_downstream[slot] += 1.0;
                    }
                }
            }
        }
        signals.advance(dt, &demand)?;
        Ok(signals)
    }

    /// A native vehicle that reaches an exit may have made contact earlier in this step.
    pub(super) fn settle_motion(
        &self,
        dt: f64,
        motion: &mut ProposedMotion,
        pedestrians: &mut [Pedestrian],
        samples: Vec<crate::contact::PoseSample>,
    ) -> Result<crate::simulation::impacts::ResolvedContacts, CoreError> {
        if self.traffic_model() != TrafficModelPreset::MovaraNative && samples.is_empty() {
            return Ok(Default::default());
        }
        let ProposedMotion {
            vehicles,
            cyclists,
            paths,
            drivers,
            leaving,
            trip_events,
            occupants,
            despawned_count,
            ..
        } = motion;
        let contacts = self.resolve_impacts(vehicles, cyclists, pedestrians, paths, dt, samples)?;
        for vehicle in vehicles.iter_mut() {
            let length = vehicle.dimensions(self.config).0;
            if let Some(step) = vehicle
                .longitudinal_step
                .as_mut()
                .and_then(|step| step.native_driver.as_mut())
                && let Some(path) = paths.get(&vehicle.id)
            {
                drivers
                    .get_mut(&vehicle.id)
                    .expect("active native driver")
                    .finish(step);
                let mut left = step.travel_m;
                for &(lane, start, end) in &path.segments {
                    let lane = &self.map.network.driving_lanes[lane];
                    // A missed clearance target alone is not a crossing.
                    let line = self.signal_line(lane, length);
                    if red_or_yellow(lane, &self.signals.controller)
                        && start <= line
                        && line < end.min(start + left)
                    {
                        step.crossed_stop_line = true;
                        step.crossing_travel_m
                            .get_or_insert(step.travel_m - left + line - start);
                    }
                    left -= (end - start).max(0.0);
                    if left <= 0.0 {
                        break;
                    }
                }
            }
        }
        leaving.retain(|id| !contacts.static_stops.contains_key(id));
        if !leaving.is_empty() {
            for car in vehicles
                .iter()
                .filter(|v| leaving.contains(&v.id) && v.accident.is_none())
            {
                self.record_exit(car, dt, trip_events)?;
            }
        }
        let before = vehicles.len();
        vehicles.retain(|car| !leaving.contains(&car.id) || car.accident.is_some());
        *despawned_count += before - vehicles.len();
        if !contacts.impacts.is_empty() || !contacts.static_stops.is_empty() || !leaving.is_empty()
        {
            occupants.iter_mut().for_each(Vec::clear);
            for v in vehicles.iter().filter(|v| !self.ego.drives(v.id)).chain(
                cyclists
                    .iter()
                    .filter(|b| !b.on_path() && !self.ego.drives(b.id)),
            ) {
                occupy(&self.map.network, occupants, v);
            }
        }
        Ok(contacts)
    }

    pub(super) fn update_ego_contact(
        &mut self,
        vehicles: &[Vehicle],
        cyclists: &[Vehicle],
        pedestrians: &[Pedestrian],
        impacts: &[crate::simulation::ContactImpact],
    ) {
        self.contacts.next_impact_id += impacts.len() as u64;
        let mut still_overlapping = HashSet::new();
        let Some(EntityId(ego_id)) = self.ego.entity_id else {
            return;
        };
        let ego = vehicles
            .iter()
            .chain(cyclists)
            .find(|v| v.id == ego_id)
            .map(|v| body(v, self.config))
            .or_else(|| {
                pedestrians
                    .iter()
                    .find(|p| p.id == ego_id)
                    .map(|p| (p.pose, p.footprint(), p.height()))
            });
        if let Some((ego_pose, car_shape, car_height)) = ego {
            // The sweep assigns increasing IDs even to simultaneous hits.
            for hit in impacts
                .iter()
                .filter(|h| h.first == ego_id || h.second == ego_id)
            {
                let other = if hit.first == ego_id {
                    hit.second
                } else {
                    hit.first
                };
                let a = hit.first_position;
                let b = hit.second_position;
                self.contacts.ego_contacts.push(ActiveContact {
                    id: hit.id,
                    first: EntityId(ego_id),
                    second: EntityId(other),
                    contact_point: Some(Vec3::new(
                        a.x.midpoint(b.x),
                        a.y.midpoint(b.y),
                        a.z.midpoint(b.z),
                    )),
                });
            }
            let overlapping = |pose: Pose3, footprint, other_height| {
                !are_vertically_separated(
                    ego_pose.position.z,
                    car_height,
                    pose.position.z,
                    other_height,
                ) && footprints_overlap(car_shape, ego_pose, footprint, pose)
            };
            let cars = vehicles
                .iter()
                .chain(cyclists)
                .filter(|v| v.id != ego_id)
                .filter(|other| {
                    let (pose, shape, height) = body(other, self.config);
                    overlapping(pose, shape, height)
                })
                .map(|other| (other.id, other.pose.position, true));
            let pedestrians = pedestrians
                .iter()
                .filter(|other| {
                    other.id != ego_id && overlapping(other.pose, other.footprint(), other.height())
                })
                .map(|other| (other.id, other.pose.position, true));
            let hazards = self
                .environment
                .hazards
                .iter()
                .filter(|hazard| hazard.overlaps(ego_pose, car_shape, car_height))
                .map(|hazard| {
                    (
                        hazard.id,
                        hazard.pose.position,
                        self.ego.mode == crate::ControlMode::ExternalControl
                            || (self.ego.external() && hazard.kind.locks_external_ego()),
                    )
                });
            for (other_id, point, can_trigger) in cars.chain(pedestrians).chain(hazards) {
                if self.contacts.cleared_contact_ids.contains(&other_id) {
                    still_overlapping.insert(other_id);
                } else if can_trigger
                    && !self
                        .contacts
                        .ego_contacts
                        .iter()
                        .any(|c| c.second.0 == other_id)
                {
                    let a = ego_pose.position;
                    let id = ContactId(self.contacts.next_impact_id);
                    self.contacts.next_impact_id += 1;
                    self.contacts.ego_contacts.push(ActiveContact {
                        id,
                        first: EntityId(ego_id),
                        second: EntityId(other_id),
                        contact_point: Some(Vec3::new(
                            a.x.midpoint(point.x),
                            a.y.midpoint(point.y),
                            a.z.midpoint(point.z),
                        )),
                    });
                }
            }
        }
        self.contacts.cleared_contact_ids = still_overlapping;
    }
}
