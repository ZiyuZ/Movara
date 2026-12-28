use super::*;

impl Vehicle {
    // A repeating mix keeps rare service vehicles sparse even in small scenes.
    // No draws from the driver or route RNG. Reserve the first car for the tour.
    pub(in crate::simulation) fn assign_body(
        &mut self,
        config: WorldConfig,
        lane: &crate::DirectedLane,
        fleet: &[crate::FleetEntry],
    ) {
        use crate::VehicleBody::*;
        if !fleet.is_empty() {
            if !lane.is_junction_lane {
                self.fit_body(fleet[((self.id - 1) % fleet.len() as u64) as usize], lane);
            }
            return;
        }
        if !config.urban_fleet || lane.is_junction_lane {
            return;
        }
        let body = match self.id % 32 {
            4 | 15 | 30 => ElectricMotorcycle,
            6 | 16 | 26 => Motorcycle,
            17 => CityBus,
            5 | 19 => DeliveryVan,
            7 => GarbageTruck,
            9 | 24 => Pickup,
            2 | 11 | 22 | 29 => Taxi,
            13 | 27 => Estate,
            8 => Mixer,
            21 => Ambulance,
            _ => return,
        };
        self.fit_body(crate::FleetEntry::Body(body), lane);
    }

    pub(in crate::simulation) fn fit_body(
        &mut self,
        entry: crate::FleetEntry,
        lane: &crate::DirectedLane,
    ) -> bool {
        let (length, width, body, model) = match entry {
            crate::FleetEntry::Model(m) => {
                let (l, w, _, _) = m.dimensions();
                (l, w, m.body(), Some(m))
            }
            crate::FleetEntry::Body(b) => {
                let (l, w, _) = b.dimensions();
                (l, w, Some(b), None)
            }
        };
        if lane.length >= length * 2. && lane.widths.iter().all(|w| *w >= width + 0.35) {
            self.vehicle_body = body;
            self.vehicle_model = model;
            true
        } else {
            false
        }
    }
}

impl World {
    /// Re-evaluate speeds after initial configuration. Runtime edits never reset traffic.
    pub fn refresh_initial_traffic_speeds(&mut self) -> Result<(), CoreError> {
        if self.scenario.event_time > 0.0 {
            return Ok(());
        }
        let path_riders: Vec<_> = self.path_riders().collect();
        let synced = self.ego.mode == crate::ControlMode::ExternalPhysics;
        let mut order: Vec<_> = self
            .traffic
            .vehicles
            .iter()
            .enumerate()
            .filter(|(_, v)| !synced || !self.ego.drives(v.id))
            .map(|(index, car)| (index, car.lane_index, car.s_along_lane))
            .collect();
        // External physics updates the pose but not its stored lane station.
        // An off-road pose may have no usable lane projection.
        if synced && let Ok((lane, station, _)) = self.automatic_takeover_pose() {
            order.push((self.ego_index().unwrap(), lane, station));
        }
        order.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut ahead = vec![None; self.map.network.driving_lanes.len()];
        let mut initial = vec![Vec::new(); self.map.network.driving_lanes.len()];
        if self.traffic_model() == TrafficModelPreset::MovaraNative {
            for other in self
                .road_users()
                .filter(|v| !synced || !self.ego.drives(v.id))
            {
                occupy(&self.map.network, &mut initial, other);
            }
        }
        for (index, lane_index, station) in order {
            let car = &self.traffic.vehicles[index];
            let half = 0.5 * car.dimensions(self.config).0;
            if self.ego.drives(car.id) || car.planned.is_some() {
                ahead[lane_index] = Some((station - half, car.speed, self.apparent_decel(car)));
                continue;
            }
            let lane = &self.map.network.driving_lanes[lane_index];
            let params = driver_parameters(self.traffic.traffic_model_params, car.driver_profile);
            let friction = self.effective_friction_at(car.pose.position);
            let mut speed = self
                .motor_cruise(car)
                .min(self.signals.lane_signs[lane.index].speed(
                    lane,
                    station,
                    params.comfort_decel * friction,
                ))
                .min(curve_approach_speed(
                    lane,
                    &self.map.curve_limits[lane.index],
                    station,
                    0.0,
                ));
            if let Some((position, leader_speed, apparent_decel)) = ahead[lane.index] {
                speed = self.traffic_model().spawn_speed(
                    params,
                    speed,
                    Leader {
                        gap: position - station - half,
                        speed: leader_speed,
                        apparent_decel,
                    },
                    friction,
                );
            }
            if self.traffic_model() == TrafficModelPreset::MovaraNative {
                speed = self.native_entry_speed(
                    car,
                    speed,
                    &initial,
                    self.pedestrians.walkers.iter().chain(&path_riders),
                );
            }
            ensure_finite("initial_speed", speed)?;
            ahead[lane.index] = Some((station - half, speed, params.comfort_decel * friction));
            self.traffic.vehicles[index].speed = speed;
        }
        Ok(())
    }

    pub(super) fn motor_cruise(&self, vehicle: &Vehicle) -> f64 {
        let lane = &self.map.network.driving_lanes[vehicle.lane_index];
        let limit = self.signals.lane_signs[lane.index].limit_at(lane, vehicle.s_along_lane);
        if self.traffic_model() == TrafficModelPreset::CarlaTm {
            return vehicle
                .carla_tm_cruise(limit, self.traffic.traffic_model_params.speed_diff_pct);
        }
        limit.min(self.config.cruise_speed_mps * vehicle.driver_profile.speed_scale)
    }

    pub(in crate::simulation) fn fill_traffic_density(
        &mut self,
        target: usize,
    ) -> Result<(), CoreError> {
        let path_riders: Vec<_> = self.path_riders().collect();
        if self.traffic.vehicles.len() >= target {
            return Ok(());
        }
        let clearance = self
            .config
            .min_spawn_clearance_m
            .max(self.config.vehicle_length + FOLLOW_MARGIN_M);
        let margin = 0.5 * clearance;
        let mut added = Vec::new();
        let mut next_id = self.next_entity_id;
        let ego_external = self.ego.external_id();
        let eligible: Vec<_> = self
            .map
            .network
            .driving_lanes
            .iter()
            .filter(|lane| !lane.bicycle_only && !lane.is_junction_lane)
            .collect();
        for offset in [0.0, margin] {
            let mut positions: Vec<_> = eligible
                .iter()
                .map(|lane| (*lane, margin + offset))
                .collect();
            while !positions.is_empty() && self.traffic.vehicles.len() + added.len() < target {
                positions.retain_mut(|(lane, station)| {
                    let s = *station;
                    *station += clearance;
                    s <= lane.length - margin && *station > s
                });
                for &(lane, next_station) in &positions {
                    if self.traffic.vehicles.len() + added.len() == target {
                        break;
                    }
                    let s = next_station - clearance;
                    if !lane.can_traverse_from(s)
                        || !self.map.lane_permissions.can_spawn(lane.index, s)
                    {
                        continue;
                    }
                    if self
                        .map
                        .conflict_graph
                        .lane_conflicts(lane.index)
                        .iter()
                        .any(|zone| s + margin >= zone.my_s_enter && s - margin <= zone.my_s_exit)
                    {
                        continue;
                    }
                    let road_users = || self.road_users().chain(&added);
                    if self.map.network.has_oncoming_traffic(lane.index, |i| {
                        road_users().any(|v| Some(v.id) != ego_external && v.lane_index == i)
                    }) || road_users().any(|other| {
                        Some(other.id) != ego_external
                            && other
                                .occupied_station(&self.map.network, lane.index)
                                .is_some_and(|at| (s - at).abs() < clearance)
                    }) {
                        continue;
                    }
                    let mut candidate = spawn_vehicle(
                        &self.map.network,
                        &self.map.curve_limits,
                        &self.signals.lane_signs,
                        self.config,
                        self.traffic
                            .driver_mix
                            .assign(next_id, self.config.heterogeneity),
                        lane.index,
                        s,
                    )?;
                    candidate.assign_body(self.config, lane, &self.traffic.fleet);
                    if !spawn_is_clear(self.config, &candidate, road_users())
                        || self.map.blocks_crosswalk(&candidate, self.config)
                        || self.spawn_obstructed(
                            &candidate,
                            self.pedestrians.walkers.iter().chain(&path_riders),
                        )
                    {
                        continue;
                    }
                    // Merge newly inserted vehicles into the moving stream from rest.
                    candidate.speed = 0.0;
                    candidate.perceived_accel_timer = 0.0;
                    added.push(candidate);
                    next_id += 1;
                }
            }
        }
        self.traffic.total_spawned += added.len() as u64;
        self.next_entity_id = next_id;
        self.traffic.vehicles.extend(added);
        self.refresh_ego();
        Ok(())
    }

    pub(super) fn spawn_obstructed<'a>(
        &self,
        vehicle: &Vehicle,
        mut sidewalk_users: impl Iterator<Item = &'a Pedestrian>,
    ) -> bool {
        let (pose, shape, height) = body(vehicle, self.config);
        self.map.static_overlap(pose, shape, height).is_some()
            || self
                .environment
                .hazards
                .iter()
                .any(|hazard| hazard.overlaps(pose, shape, height))
            || sidewalk_users.any(|user| {
                !are_vertically_separated(
                    pose.position.z,
                    height,
                    user.pose.position.z,
                    user.height(),
                ) && footprints_overlap(shape, pose, user.footprint(), user.pose)
            })
    }

    /// Admit one car on a selected entry. For fixed demand start with
    /// target_vehicle_count = 0 and retry the same departure if blocked.
    /// Failed attempts consume neither an entity ID nor a random draw.
    pub fn try_enter_vehicle(&mut self, lane_index: usize) -> Result<Option<u64>, CoreError> {
        self.enter_model(lane_index, None)
    }

    pub(in crate::simulation) fn enter_model(
        &mut self,
        lane_index: usize,
        model: Option<crate::VehicleModel>,
    ) -> Result<Option<u64>, CoreError> {
        let path_riders: Vec<_> = self.path_riders().collect();
        if !self.map.network.is_motor_entry(lane_index) {
            return Err(parameter_error(
                "lane_index",
                "expected a motor vehicle entry",
            ));
        }
        let mut occupants = vec![Vec::new(); self.map.network.driving_lanes.len()];
        for car in self.road_users().filter(|v| !self.ego.drives(v.id)) {
            occupy(&self.map.network, &mut occupants, car);
        }
        let id = self.next_entity_id;
        let Some(car) = self.entry_candidate(
            lane_index,
            (id, model),
            &occupants,
            &self.traffic.vehicles,
            &self.traffic.cyclists,
            self.pedestrians.walkers.iter().chain(&path_riders),
        )?
        else {
            return Ok(None);
        };
        self.traffic.vehicles.push(car);
        self.refresh_ego();
        self.next_entity_id += 1;
        self.traffic.total_spawned += 1;
        Ok(Some(id))
    }

    pub(super) fn entry_candidate<'a>(
        &self,
        lane_index: usize,
        (id, model): (u64, Option<crate::VehicleModel>),
        occupants: &LaneOccupants,
        vehicles: &[Vehicle],
        cyclists: &[Vehicle],
        pedestrians: impl Iterator<Item = &'a Pedestrian> + Clone,
    ) -> Result<Option<Vehicle>, CoreError> {
        // Krauss insertion uses the same jam gap as following. Respect
        // additional clearance requested by the map or demand generator.
        let gap = if self.traffic_model() == TrafficModelPreset::Krauss {
            self.traffic_model_params().min_gap_m
        } else {
            FOLLOW_MARGIN_M
        };
        let clearance = self
            .config
            .min_spawn_clearance_m
            .max(model.map_or(self.config.vehicle_length, |m| m.dimensions().0) + gap);
        if occupants[lane_index].iter().any(|&(_, s, _)| s < clearance)
            || self
                .map
                .network
                .has_oncoming_traffic(lane_index, |other| !occupants[other].is_empty())
        {
            return Ok(None);
        }
        let mut candidate = spawn_vehicle(
            &self.map.network,
            &self.map.curve_limits,
            &self.signals.lane_signs,
            self.config,
            self.traffic
                .driver_mix
                .assign(id, self.config.heterogeneity),
            lane_index,
            0.0,
        )?;
        let lane = &self.map.network.driving_lanes[lane_index];
        if let Some(model) = model {
            if !candidate.fit_body(crate::FleetEntry::Model(model), lane) {
                return Err(parameter_error(
                    "model",
                    "Vehicle does not fit the entry lane",
                ));
            }
        } else {
            candidate.assign_body(self.config, lane, &self.traffic.fleet);
        }
        // An entry may begin inside a crossing. Two non-overlapping
        // cars inserted there can still block each other's exits.
        if self
            .map
            .conflict_graph
            .lane_conflicts(lane_index)
            .iter()
            .any(|zone| {
                zone.my_s_enter <= CONFLICT_STOP_MARGIN
                    && occupants[zone.other_lane].iter().any(|&(_, station, _)| {
                        station >= zone.other_s_enter - CONFLICT_STOP_MARGIN
                            && station <= zone.other_s_exit
                    })
            })
            || !spawn_is_clear(
                self.config,
                &candidate,
                vehicles.iter().chain(cyclists.iter()),
            )
            || self.spawn_obstructed(&candidate, pedestrians.clone())
        {
            return Ok(None);
        }
        if let Some(&(id, station, speed)) = occupants[lane_index]
            .iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            let front = vehicles
                .iter()
                .chain(cyclists.iter())
                .find(|v| v.id == id)
                .expect("occupied entry has a road user");
            candidate.speed = self.traffic_model().spawn_speed(
                driver_parameters(self.traffic_model_params(), candidate.driver_profile),
                candidate.speed,
                Leader {
                    gap: station
                        - 0.5
                            * (candidate.dimensions(self.config).0
                                + front.dimensions(self.config).0),
                    speed,
                    apparent_decel: self.apparent_decel(front),
                },
                self.effective_friction_at(candidate.pose.position),
            );
        }
        if self.traffic_model() == TrafficModelPreset::MovaraNative {
            candidate.speed =
                self.native_entry_speed(&candidate, candidate.speed, occupants, pedestrians);
        }
        Ok(Some(candidate))
    }

    pub(super) fn replenish_vehicles(
        &self,
        motion: &mut ProposedMotion,
        pedestrians: &[Pedestrian],
        entry_rng: &mut DeterministicRng,
        next_entity_id: &mut u64,
    ) -> Result<usize, CoreError> {
        let ProposedMotion {
            vehicles,
            cyclists,
            occupants,
            rng,
            ..
        } = motion;
        let native = self.traffic_model() == TrafficModelPreset::MovaraNative;
        let mut spawned_count = 0;
        let entries = &self.map.motor_entries;
        let active = if self.demand.regulate {
            vehicles.len()
        } else {
            vehicles
                .iter()
                .filter(|c| c.planned.is_none() && c.motor_trip().is_none())
                .count()
        };
        let missing = self.config.target_vehicle_count.saturating_sub(active);
        if !entries.is_empty() && missing > 0 {
            let draw = if native {
                entry_rng.next_u64()
            } else {
                rng.next_u64()
            };
            let start = (draw % entries.len() as u64) as usize;
            for &lane_index in entries[start..].iter().chain(&entries[..start]) {
                if spawned_count == missing {
                    break;
                }
                if self
                    .demand
                    .streams
                    .iter()
                    .any(|s| s.path()[0] == lane_index && s.due_at(self.scenario.event_time))
                {
                    continue;
                }
                if let Some(candidate) = self.entry_candidate(
                    lane_index,
                    (*next_entity_id, None),
                    occupants,
                    vehicles,
                    cyclists,
                    pedestrians.iter(),
                )? {
                    occupants[lane_index].push((*next_entity_id, 0.0, candidate.speed));
                    vehicles.push(candidate);
                    *next_entity_id += 1;
                    spawned_count += 1;
                }
            }
        }
        Ok(spawned_count)
    }
}

pub(in crate::simulation) fn spawn_is_clear<'a>(
    config: WorldConfig,
    vehicle: &Vehicle,
    mut others: impl Iterator<Item = &'a Vehicle>,
) -> bool {
    let expanded = |car: &Vehicle| {
        let (length, width, height) = car.dimensions(config);
        (
            Footprint::Rectangle {
                length: length + 0.6,
                width: width + 0.2,
            },
            height,
        )
    };
    let (footprint, height) = expanded(vehicle);
    others.all(|other| {
        let (other_shape, other_height) = expanded(other);
        are_vertically_separated(
            vehicle.pose.position.z,
            height,
            other.pose.position.z,
            other_height,
        ) || !footprints_overlap(footprint, vehicle.pose, other_shape, other.pose)
    })
}

pub(in crate::simulation) fn validate_heterogeneity(heterogeneity: f64) -> Result<(), CoreError> {
    ensure_finite("heterogeneity", heterogeneity)?;
    if !(0.0..=1.0).contains(&heterogeneity) {
        return Err(parameter_error("heterogeneity", "must be in [0, 1]"));
    }
    Ok(())
}

pub(in crate::simulation) fn spawn_vehicle(
    network: &RoadNetwork,
    curve_limits: &[Vec<f64>],
    lane_signs: &[crate::simulation::signs::LaneSigns],
    config: WorldConfig,
    (id, driver_profile): (u64, DriverProfile),
    lane_index: usize,
    s: f64,
) -> Result<Vehicle, CoreError> {
    let pose = network.sample_lane_pose(lane_index, s)?;

    let lane = &network.driving_lanes[lane_index];
    let speed = lane_signs[lane_index]
        .limit_at(lane, s)
        .min(config.cruise_speed_mps * driver_profile.speed_scale)
        .min(lane_signs[lane_index].speed(
            lane,
            s,
            config.traffic_model.default_params().comfort_decel,
        ))
        .min(curve_approach_speed(
            lane,
            &curve_limits[lane_index],
            s,
            0.0,
        ));
    Ok(Vehicle::at(id, pose, speed, lane_index, s, driver_profile))
}

impl Vehicle {
    pub(in crate::simulation) fn at(
        id: u64,
        pose: Pose3,
        speed: f64,
        lane_index: usize,
        s: f64,
        driver_profile: DriverProfile,
    ) -> Self {
        Self {
            vehicle_body: None,
            vehicle_model: None,
            headsign: None,
            doors: None,
            planned: None,
            curb_remaining: 0.,
            rider: None,
            id,
            kind: EntityKind::BackgroundVehicle,
            steering_angle: 0.,
            course: None,
            lane_index,
            s_along_lane: s,
            speed,
            pose,
            driver_profile,
            lane_change: None,
            lane_change_cooldown_s: 0.0,
            stopped_s: 0.0,
            queue_time_s: 0.,
            stop_hold: None,
            clearance_from: None,
            departure_delay_s: None,
            planned_successor: None,
            lateral: None,
            junction_grant: None,
            request_since: None,
            trip: None,
            approach: None,
            perceived_accel_timer: driver_profile.reaction_delay_s,
            held_accel: 0.0,
            positive_accel: 0.0,
            lc2013: Default::default(),
            brake_fraction: 0.0,
            accident: None,
            realized_acceleration: Vec3::ZERO,
            longitudinal_step: None,
            carla_tm: None,
            yielding_time: 0.0,
            brake_light: false,
            left_blinker: false,
            right_blinker: false,
        }
    }
}
