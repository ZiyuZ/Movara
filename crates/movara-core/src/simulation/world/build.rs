use super::*;
use crate::simulation::pedestrians::WalkerPlacement;
enum Placement {
    UniformCruise,
    Background,
    ClearJunctions,
}

impl World {
    pub fn new(network: RoadNetwork, config: WorldConfig, seed: u64) -> Result<Self, CoreError> {
        Self::from_compiled_map(Arc::new(CompiledMap::new(network)?), config, seed)
    }
    pub fn from_compiled_map(
        map: Arc<CompiledMap>,
        config: WorldConfig,
        seed: u64,
    ) -> Result<Self, CoreError> {
        let mut world = Self::seed_traffic(
            map,
            config,
            seed,
            Placement::Background,
            vec![],
            &Population::default(),
            &[],
        )?;
        world.refresh_initial_traffic_speeds()?;
        Ok(world)
    }

    /// Start at road-limited cruise even in dense traffic. Useful for
    /// comparing responses to identical, potentially infeasible initial states.
    pub fn new_at_cruise(
        network: RoadNetwork,
        config: WorldConfig,
        seed: u64,
    ) -> Result<Self, CoreError> {
        Self::seed_traffic(
            Arc::new(CompiledMap::new(network)?),
            config,
            seed,
            Placement::UniformCruise,
            vec![],
            &Population::default(),
            &[],
        )
    }

    /// Keep conflict zones clear at trial start. Vehicles enter connectors
    /// through the ordinary lane and signal rules after the first tick.
    pub fn new_with_clear_junctions(
        network: RoadNetwork,
        config: WorldConfig,
        seed: u64,
    ) -> Result<Self, CoreError> {
        Self::new_with_population(
            network,
            config,
            seed,
            vec![],
            &Population::default(),
            (vec![], 50),
        )
    }

    pub fn new_with_population(
        network: RoadNetwork,
        config: WorldConfig,
        seed: u64,
        classes: Vec<crate::simulation::models::DriverClass>,
        population: &Population,
        (flows, hz): (Vec<demand::Flow>, u32),
    ) -> Result<Self, CoreError> {
        Self::from_compiled_map_with_population(
            Arc::new(CompiledMap::new(network)?),
            config,
            seed,
            classes,
            population,
            (flows, hz),
        )
    }
    /// Seed agents and scheduled demand independently on shared immutable map data.
    pub fn from_compiled_map_with_population(
        map: Arc<CompiledMap>,
        config: WorldConfig,
        seed: u64,
        classes: Vec<crate::simulation::models::DriverClass>,
        population: &Population,
        (flows, hz): (Vec<demand::Flow>, u32),
    ) -> Result<Self, CoreError> {
        let mut world = Self::seed_traffic(
            map,
            config,
            seed,
            Placement::ClearJunctions,
            classes,
            population,
            &flows,
        )?;
        world.configure_demand(flows, hz)?;
        world.refresh_initial_traffic_speeds()?;
        Ok(world)
    }

    fn seed_traffic(
        map: Arc<CompiledMap>,
        config: WorldConfig,
        seed: u64,
        placement: Placement,
        classes: Vec<crate::simulation::models::DriverClass>,
        population: &Population,
        flows: &[demand::Flow],
    ) -> Result<Self, CoreError> {
        crate::simulation::models::validate_driver_classes(&classes)?;
        let driver_mix = crate::simulation::models::DriverMix { classes, seed };
        config.validate()?;

        let network = &map.network;
        let lane_permissions = &map.lane_permissions;
        let mut candidates: Vec<_> = map
            .candidates
            .iter()
            .copied()
            .filter(|&(_, index)| network.driving_lanes[index].length >= config.vehicle_length)
            .collect();
        let mut rng = DeterministicRng::from_seed_and_entity(seed, 0);

        let mut positions = Vec::new();
        let clearance = config
            .min_spawn_clearance_m
            .max(config.vehicle_length + FOLLOW_MARGIN_M);
        let half_length = config.vehicle_length * 0.5;
        // Seed different lanes before adding a second vehicle to any one lane.
        for priority in 0..=2 {
            let start = candidates.partition_point(|&(rank, _)| rank < priority);
            let end = candidates.partition_point(|&(rank, _)| rank <= priority);
            if start != end {
                let offset = (rng.next_u64() % (end - start) as u64) as usize;
                candidates[start..end].rotate_left(offset);
            }
        }
        // Keep the first insertion slot clear for authored entry streams.
        let entries: std::collections::BTreeSet<_> = flows.iter().map(|f| f.entry).collect();
        let due: std::collections::BTreeSet<_> = flows
            .iter()
            .filter(|f| f.start_s == 0)
            .map(|f| f.entry)
            .collect();
        // Stagger parallel entries without advancing the RNG used by drivers and routes.
        let mut approaches = std::collections::BTreeMap::new();
        let approach = |i: usize| {
            let key = &network.driving_lanes[i].key;
            (
                &key.road_id,
                key.section_index,
                key.lane_id.signum(),
                key.opposite,
            )
        };
        for &i in &map.motor_entries {
            *approaches.entry(approach(i)).or_insert(0) += 1;
        }
        for &(_, lane_index) in &candidates {
            // Never seed conflicting movements inside an unsignalized junction.
            // A four-way physical gridlock cannot safely be released by granting priority.
            if !matches!(placement, Placement::UniformCruise)
                && network.driving_lanes[lane_index].is_junction_lane
                && (matches!(placement, Placement::ClearJunctions)
                    || !map.conflict_graph.lane_conflicts(lane_index).is_empty())
            {
                continue;
            }
            let length = network.driving_lanes[lane_index].length;
            let s = (0.5 * clearance).min(0.5 * length);
            let s = if entries.contains(&lane_index) {
                s + clearance
            } else {
                s
            };
            if s < length {
                let mut stagger = (!matches!(placement, Placement::UniformCruise)
                    && network.is_motor_entry(lane_index)
                    && approaches
                        .get(&approach(lane_index))
                        .is_some_and(|&n| n > 1))
                .then(|| {
                    DeterministicRng::from_seed_and_entity(
                        seed ^ 0x7374_6172_7473,
                        lane_index as u64,
                    )
                });
                let room = (length - s - clearance).max(0.);
                let offset = stagger
                    .as_mut()
                    .map_or(0., |r| r.next_f64() * (clearance * 1.5).min(room * 0.4));
                positions.push((lane_index, s + offset, stagger));
            }
        }
        population.validate()?;

        let mut reserved = Vec::new();
        for (i, w) in population
            .walkers
            .iter()
            .enumerate()
            .filter(|(_, w)| w.schedule.is_none())
        {
            let person = w.start.place(network, &map.sidewalks, 0, i)?;
            if reserved
                .iter()
                .any(|other| person.overlaps_user(person.pose, other))
            {
                return Err(map_error("Pedestrian starting points overlap"));
            }
            reserved.push(person);
        }
        let mut vehicles = Vec::new();
        for (i, item) in population.vehicles.iter().enumerate() {
            let (lane, s) = item.start.motor_position(network)?;
            let mut car = spawn_vehicle(
                network,
                &map.curve_limits,
                &map.lane_signs,
                config,
                driver_mix.assign(i as u64 + 1, config.heterogeneity),
                lane,
                s,
            )?;
            car.headsign = item.headsign;
            if let Some(model) = item.model
                && !car.fit_body(
                    crate::FleetEntry::Model(model),
                    &network.driving_lanes[lane],
                )
            {
                return Err(map_error(
                    "Choose a lane wide and long enough for this vehicle",
                ));
            }
            if !lane_permissions.can_spawn(lane, s)
                || map.blocked_spawn(&car, config)
                || !spawn_is_clear(config, &car, vehicles.iter())
                || network.has_oncoming_traffic(lane, |opposite| {
                    vehicles.iter().any(|v| v.lane_index == opposite)
                })
                || reserved
                    .iter()
                    .any(|p| p.overlaps_vehicle(p.pose, &car, config))
            {
                return Err(map_error("Vehicle starting point is blocked"));
            }
            if let Some(stop) = &item.curb_stop {
                if item.speed_mps != 0.
                    || !(0.1..=86400.).contains(&stop.seconds)
                    || !map.has_curb(lane, s)
                {
                    return Err(map_error(
                        "Choose a stopped vehicle in a curb lane and a valid duration",
                    ));
                }
                match map.lane_signs[lane].curb_rule(s) {
                    Some(crate::TrafficSign::NoStopping) => {
                        return Err(map_error("No stopping at this location"));
                    }
                    Some(crate::TrafficSign::NoParking) if !stop.loading => {
                        return Err(map_error("Loading only at this location"));
                    }
                    _ => (),
                }
                car.curb_remaining = stop.seconds;
                if stop.loading {
                    car.loading_doors();
                }
                car.brake_light = true;
            }
            car.planned = Some(i);
            car.speed = item.speed_mps;
            vehicles.push(car);
        }
        let initial_target = if population.regulate {
            config
                .target_vehicle_count
                .saturating_sub(due.len())
                .max(vehicles.len())
        } else {
            config.target_vehicle_count.saturating_add(vehicles.len())
        };
        while vehicles.len() < initial_target && !positions.is_empty() {
            let mut next_positions = Vec::new();
            for (lane_index, s, mut stagger) in positions {
                if vehicles.len() == initial_target {
                    break;
                }
                let id = vehicles.len() as u64 + 1;
                let mut candidate = spawn_vehicle(
                    network,
                    &map.curve_limits,
                    &map.lane_signs,
                    config,
                    driver_mix.assign(id, config.heterogeneity),
                    lane_index,
                    s,
                )?;
                let lane = &network.driving_lanes[lane_index];
                candidate.assign_body(
                    config,
                    lane,
                    population.fleet.as_deref().unwrap_or_default(),
                );
                if lane_permissions.can_spawn(lane.index, s)
                    && !map.blocked_spawn(&candidate, config)
                    && (lane.speed_limit_at(s) == 0. || lane.can_traverse_from(s))
                    && !network.has_oncoming_traffic(lane.index, |opposite| {
                        vehicles.iter().any(|v: &Vehicle| v.lane_index == opposite)
                    })
                    && spawn_is_clear(config, &candidate, vehicles.iter())
                    && !map.blocks_crosswalk(&candidate, config)
                    && !reserved
                        .iter()
                        .any(|p| p.overlaps_vehicle(p.pose, &candidate, config))
                {
                    vehicles.push(candidate);
                }
                let gap = stagger
                    .as_mut()
                    .map_or(0., |r| r.next_f64() * 0.22 * clearance);
                let next = s + clearance + gap;
                if next > s && next <= network.driving_lanes[lane_index].length - half_length {
                    next_positions.push((lane_index, next, stagger));
                }
            }
            positions = next_positions;
        }
        let total_spawned = vehicles.len() as u64;
        let mut next_entity_id = total_spawned + 1;
        for person in &mut reserved {
            person.id = next_entity_id;
            next_entity_id += 1;
        }
        let scripted = reserved.len();
        let (kerbs, plazas) = map.sidewalks.split_at(network.view.sidewalks.len());
        let mut pedestrians = spawn_pedestrians(
            kerbs,
            &map,
            seed,
            &mut next_entity_id,
            config.target_pedestrian_count,
            if config.ambient_pedestrians {
                WalkerPlacement::Roaming
            } else {
                WalkerPlacement::Sidewalk
            },
            reserved,
        )?;
        if config.plaza_pedestrians > 0 && !plazas.is_empty() {
            // Unrouted plaza walkers turn around at each end. On a
            // passenger guide the same endpoints can be zebra landings,
            // so leave those guides to the scheduled arrivals/departures.
            let mut scheduled = vec![false; plazas.len()];
            for walk in population.walkers.iter().filter(|w| w.schedule.is_some()) {
                for point in std::iter::once(&walk.start).chain(walk.destination.as_ref()) {
                    if let Some(i) = point.sidewalk(network)?.checked_sub(kerbs.len()) {
                        scheduled[i] = true;
                    }
                }
            }
            let first = pedestrians.len();
            pedestrians = spawn_pedestrians(
                plazas,
                &map,
                seed ^ 0x706c617a61,
                &mut next_entity_id,
                Some(config.plaza_pedestrians),
                WalkerPlacement::Plaza {
                    scheduled: &scheduled,
                },
                pedestrians,
            )?;
            for p in &mut pedestrians[first..] {
                p.sidewalk_index += kerbs.len();
                p.behavior = PedestrianBehaviorState::SidewalkWalk {
                    waypoint_index: p.sidewalk_index,
                };
            }
        }
        let pace_scale =
            config.walking_policy.walk_speed_mps / crate::WalkingPolicy::default().walk_speed_mps;
        for (index, p) in pedestrians.iter_mut().enumerate() {
            p.walk.pace *= pace_scale;
            if index >= scripted {
                p.speed = p.walk.pace;
            }
        }
        let signals = JunctionSignalController::new_with_elevation(
            network.signalized_junctions.iter().map(|junction| {
                (
                    junction.junction_id,
                    junction.center.x,
                    junction.center.y,
                    junction.center.z,
                )
            }),
        );
        let cyclist_spawn_slots =
            cyclists::spawn_slots(network, seed, config.target_cyclist_count.is_some());
        let cyclist_target = config
            .target_cyclist_count
            .unwrap_or_else(|| cyclists::automatic_count(network, &cyclist_spawn_slots));
        let mut world = Self {
            config,
            next_entity_id,
            ego: EgoState::new(vehicles.first().map(|v| EntityId(v.id))),
            signals: SignalState {
                controller: signals,
                sign_calendar: SignCalendar::default(),
                lane_signs: map.lane_signs.clone(),
                sign_variants: map.sign_variants.clone(),
            },
            environment: EnvironmentRuntime {
                state: EnvironmentState::default(),
                surface_patches: Vec::new(),
                hazards: Vec::new(),
            },
            scenario: ScenarioState {
                event_engine: crate::EventEngine::new(seed),
                event_time: 0.0,
                scenario_events: Vec::new(),
            },
            contacts: ContactState {
                next_impact_id: 1,
                last_impacts: Vec::new(),
                static_stops: Default::default(),
                ego_contacts: Vec::new(),
                cleared_contact_ids: HashSet::new(),
            },
            pedestrians: PedestrianState {
                boarded: Default::default(),
                alighted: Default::default(),
                walkers: pedestrians,
                walk_streams: vec![],
            },
            demand: DemandState {
                streams: Vec::new(),
                regulate: population.regulate,
                demand_hz: 50,
            },
            traffic: TrafficState {
                fleet: population.fleet.as_deref().unwrap_or_default().into(),
                traffic_model_params: config.traffic_model.default_params(),
                rng,
                cyclist_rng: DeterministicRng::from_seed_and_entity(seed, u64::MAX - 2),
                driver_mix,
                dawdle_seed: DeterministicRng::from_seed_and_entity(seed, u64::MAX - 3).next_u64(),
                vehicles,
                cyclists: Vec::new(),
                cyclist_spawn_slots,
                cyclist_target,
                trip_events: Vec::new(),
                signal_passages: Vec::new(),
                native_drivers: Default::default(),
                entry_rng: DeterministicRng::from_seed_and_entity(seed, u64::MAX - 4),
                total_spawned,
                total_despawned: 0,
            },
            map,
        };
        let mut next_id = world.next_entity_id;
        let bikes = world.spawn_sidewalk_cyclists(&mut next_id)?;
        world.traffic.cyclists = world.replenish_cyclists(
            &mut next_id,
            &world.traffic.vehicles,
            bikes,
            &world.pedestrians.walkers,
        )?;
        // Initial density is distributed. Subsequent demand enters at open
        // boundaries, never at a blind point in the middle of a moving queue.
        world.traffic.cyclist_spawn_slots.retain(|&(i, s)| {
            let lane = &world.map.network.driving_lanes[i];
            lane.predecessors.is_empty() && s < 9.
        });
        world.next_entity_id = next_id;
        world.bind_population(population)?;
        Ok(world)
    }
}
