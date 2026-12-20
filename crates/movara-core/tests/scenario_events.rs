use movara_core::contact::footprints_overlap;
use movara_core::*;

fn rule(id: &str, trigger: Trigger, role: TargetRole, action: EventAction) -> ScenarioEvent {
    ScenarioEvent {
        id: id.to_owned(),
        trigger,
        edge: TriggerEdge::Rising,
        max_fires: Some(1),
        cooldown_s: 0.0,
        target: TargetSelector {
            role,
            filter: TargetFilter::default(),
            resolution: TargetResolution::ExistingOnly,
        },
        action,
    }
}

fn weather(target: EnvironmentState, transition_s: f64) -> EventAction {
    EventAction::WeatherTransition {
        target,
        transition_s,
        surface_patch: None,
    }
}

fn fired(events: &[DomainEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            DomainEvent::ScenarioEventTriggered { event_id, .. } => Some(event_id.as_str()),
            _ => None,
        })
        .collect()
}

fn done(events: &[DomainEvent], id: &str) -> bool {
    events.iter().any(
        |event| matches!(event, DomainEvent::ScenarioEventCompleted { event_id } if event_id == id),
    )
}

fn open_world(signal: bool, seed: u64) -> World {
    marked_world(signal, seed, "")
}

fn marked_world(signal: bool, seed: u64, marking: &str) -> World {
    let signal = if signal {
        r#"<signals><signal id="1" dynamic="yes" s="178" t="0" zOffset="0" orientation="+" type="1000001"/></signals>"#
    } else {
        ""
    };
    let xml = format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="12" length="180" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="180"><line/></geometry></planView>
        <lanes><laneSection s="0">
            <left><lane id="1" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane></left>
            <right>
                <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/>{marking}</lane>
                <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
                <lane id="-3" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane>
            </right>
        </laneSection></lanes>{signal}</road></OpenDRIVE>"#
    );
    let mut net = RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 2.0).unwrap();
    net.entry_lanes
        .retain(|index| net.driving_lanes[*index].key.lane_id == -2);
    let cfg = WorldConfig {
        target_vehicle_count: 1,
        heterogeneity: 0.0,
        ..Default::default()
    };
    World::new(net, cfg, seed).unwrap()
}

fn register(traffic: &mut World, events: Vec<ScenarioEvent>) {
    traffic
        .submit_scenario_command(Command::RegisterScenarioEvents { events })
        .unwrap();
}

fn separated(traffic: &World) {
    let entities = traffic.entity_snapshots();
    for (i, a) in entities.iter().enumerate() {
        for b in &entities[i + 1..] {
            assert!(
                !footprints_overlap(a.footprint, a.pose, b.footprint, b.pose),
                "{a:?} / {b:?}"
            );
        }
    }
}

#[test]
fn enter_zone_checks_height_and_blends_weather_with_a_local_surface_patch() {
    let mut world = open_world(false, 42);
    world
        .set_ego_control_mode(
            world.ego_entity_id().unwrap(),
            movara_core::ControlMode::ExternalPhysics,
        )
        .unwrap();
    world
        .sync_ego_pose(
            Pose3 {
                position: Vec3::new(20.0, 0.0, 6.0),
                ..Default::default()
            },
            Vec3::ZERO,
        )
        .unwrap();
    let mut sim = Session::new(world);
    let ego = sim.ego_entity_id().unwrap();
    let target = EnvironmentState {
        fog_visibility_m: 30.0,
        ..EnvironmentState::default()
    };
    let patch = SurfacePatch {
        center: Vec3::new(20.0, 0.0, 0.0),
        shape: SurfacePatchShape::Circle { radius: 4.0 },
        z_min: -0.2,
        z_max: 0.2,
        friction_scale: 0.25,
    };
    let event = rule(
        "fog",
        Trigger::EnterZone {
            subject: TargetRole::Ego,
            shape: ZoneShape::OrientedRectangle {
                center: Vec2::new(20.0, 0.0),
                half_extents: Vec2::new(4.0, 2.0),
                yaw: 0.25,
            },
            z_range: Some((-0.5, 0.5)),
        },
        TargetRole::WorldLocation,
        EventAction::WeatherTransition {
            target,
            transition_s: 1.0,
            surface_patch: Some(patch),
        },
    );
    sim.submit_command(Command::RegisterScenarioEvents {
        events: vec![event],
    })
    .unwrap();
    assert!(fired(&sim.step(0.25).unwrap().events).is_empty());
    assert_eq!(sim.traffic().environment().fog_visibility_m, 2000.0);
    sim.submit_command(Command::SyncExternalPose {
        entity_id: ego,
        pose: Pose3::planar(20.0, 0.0, 0.0),
        linear_velocity: Vec3::ZERO,
    })
    .unwrap();
    let first = sim.step(0.25).unwrap();
    assert_eq!(fired(&first.events), ["fog"]);
    assert_eq!(sim.snapshot().events, first.events);
    assert!((sim.traffic().environment().fog_visibility_m - 1507.5).abs() < 1e-8);
    assert!(
        sim.traffic().effective_friction_at(patch.center)
            < sim
                .traffic()
                .effective_friction_at(Vec3::new(20.0, 0.0, 6.0))
    );
    let mut completed = false;
    for _ in 0..3 {
        completed |= done(&sim.step(0.25).unwrap().events, "fog");
    }
    assert!(completed);
    assert_eq!(*sim.traffic().environment(), target);
}

#[test]
fn chain_composition_edges_cooldown_and_cancellation_follow_logical_time() {
    let mut sim = Session::new(open_world(false, 42));
    let clear = EnvironmentState::default();
    let condition = Trigger::AllOf(vec![
        Trigger::AnyOf(vec![Trigger::Manual, Trigger::AtTime { time_s: 0.1 }]),
        Trigger::Not(Box::new(Trigger::Manual)),
    ]);
    let rising = rule(
        "rising",
        condition.clone(),
        TargetRole::WorldLocation,
        weather(clear, 0.0),
    );
    let mut level = rule(
        "level",
        condition,
        TargetRole::WorldLocation,
        weather(clear, 0.0),
    );
    level.edge = TriggerEdge::Level;
    level.max_fires = None;
    level.cooldown_s = 0.2;
    let chain = rule(
        "chain",
        Trigger::AfterEvent {
            event_id: "rising".into(),
            phase: EventPhase::Completed,
            delay_s: 0.15,
        },
        TargetRole::WorldLocation,
        weather(clear, 0.0),
    );
    sim.submit_command(Command::RegisterScenarioEvents {
        events: vec![rising, level, chain],
    })
    .unwrap();
    let mut sequence = Vec::new();
    for tick in 0..8 {
        if tick == 5 {
            sim.submit_command(Command::CancelScenarioEvent {
                event_id: "level".into(),
            })
            .unwrap();
        }
        let step = sim.step(0.1).unwrap();
        sequence.extend(
            fired(&step.events)
                .into_iter()
                .map(|id| (tick, id.to_owned())),
        );
    }
    assert_eq!(
        sequence,
        [
            (1, "rising".to_owned()),
            (1, "level".to_owned()),
            (3, "level".to_owned()),
            (3, "chain".to_owned())
        ]
    );
}

fn cut_in_event() -> ScenarioEvent {
    let mut event = rule(
        "merge",
        Trigger::AtTime { time_s: 0.0 },
        TargetRole::AdjacentVehicle {
            side: LaneSide::Left,
        },
        EventAction::CutIn {
            side: LaneSide::Left,
            target_speed_mps: Some(8.0),
            post_brake_mps2: Some(4.0),
        },
    );
    event.target.resolution = TargetResolution::ExistingOrSpawn;
    event
}

#[test]
fn cut_in_cannot_spawn_across_a_forbidden_boundary() {
    let mut world = marked_world(
        false,
        42,
        r#"<roadMark sOffset="0" type="broken solid" laneChange="increase"/>"#,
    );
    register(&mut world, vec![cut_in_event()]);
    world.step(0.02).unwrap();
    assert_eq!(world.vehicles().len(), 1);
    assert!(world.scenario_events().iter().any(|event| matches!(
        event, DomainEvent::ScenarioEventSkipped { event_id, .. } if event_id == "merge"
    )));
}

#[test]
fn cut_in_signals_merges_then_brakes() {
    let mut world = open_world(false, 42);
    let ego_lane = world.vehicles()[0].lane_index;
    let event = cut_in_event();
    register(&mut world, vec![event]);
    world.step(0.02).unwrap();
    let id = match &world.scenario_events()[0] {
        DomainEvent::ScenarioEventTriggered {
            target_id: Some(id),
            spawned_ephemeral: true,
            ..
        } => *id,
        other => panic!("{other:?}"),
    };
    let car = world.vehicles().iter().find(|car| car.id == id.0).unwrap();
    assert!(car.right_blinker && car.lane_change.is_some());
    let mut braked = false;
    for _ in 0..350 {
        world.step(0.02).unwrap();
        separated(&world);
        braked |= world
            .vehicles()
            .iter()
            .any(|car| car.id == id.0 && car.lane_index == ego_lane && car.brake_light);
        if done(world.scenario_events(), "merge") {
            assert!(braked);
            return;
        }
    }
    panic!("merge did not complete");
}

#[test]
fn sudden_cross_targets_a_pedestrian_and_finishes_on_the_other_side() {
    let mut world = open_world(false, 42);
    let mut event = rule(
        "cross",
        Trigger::AtTime { time_s: 0.0 },
        TargetRole::RoadsidePedestrianOrCyclist,
        EventAction::SuddenCross {
            speed_mps: Some(3.2),
            allow_cyclist: false,
        },
    );
    event.target.filter.min_distance_m = Some(18.0);
    event.target.filter.max_distance_m = Some(45.0);
    event.target.resolution = TargetResolution::ExistingOrSpawn;
    register(&mut world, vec![event]);
    world.step(0.02).unwrap();
    let id = match world.scenario_events()[0] {
        DomainEvent::ScenarioEventTriggered {
            target_id: Some(id),
            ..
        } => id,
        ref other => panic!("{other:?}"),
    };
    let side = world
        .pedestrians()
        .iter()
        .find(|p| p.id == id.0)
        .unwrap()
        .sidewalk_index;
    let mut braked = false;
    for _ in 0..400 {
        world.step(0.02).unwrap();
        separated(&world);
        braked |= world.vehicles()[0].brake_light;
        if done(world.scenario_events(), "cross") {
            let pedestrian = world.pedestrians().iter().find(|p| p.id == id.0).unwrap();
            assert_ne!(pedestrian.sidewalk_index, side);
            assert!(braked);
            return;
        }
    }
    panic!("crossing did not complete");
}
