use movara_core::contact::footprints_overlap;
use movara_core::*;

const DT: f64 = 0.02;

fn road(blocker_z: Option<f64>) -> World {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="80" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="80"><line/></geometry></planView>
        <lanes><laneSection s="0">
        <left><lane id="1" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane></left>
        <right>
        <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-2" type="shoulder"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
        <lane id="-3" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes></road></OpenDRIVE>"#;
    let net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 2.0).unwrap();
    let mut world = World::new_at_cruise(
        net,
        WorldConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: if blocker_z.is_some() { 2 } else { 1 },
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(1),
            // Put the automatic observer at x = 28.5 m in both populations.
            min_spawn_clearance_m: if blocker_z.is_some() { 19.0 } else { 57.0 },
            cruise_speed_mps: 4.0,
            heterogeneity: 0.0,
            ..Default::default()
        },
        0,
    )
    .unwrap();
    if let Some(z) = blocker_z {
        // Park the externally controlled car on the shoulder before tick zero.
        world
            .set_ego_control_mode(
                world.ego_entity_id().unwrap(),
                movara_core::ControlMode::ExternalPhysics,
            )
            .unwrap();
        let mut pose = Pose3::planar(34.7, -5.25, 0.0);
        pose.position.z = z;
        world.sync_ego_pose(pose, Vec3::ZERO).unwrap();
    }
    world
}

#[derive(Debug, PartialEq)]
struct Frame {
    blocker: Option<u64>,
    pedestrian: Vec3,
    speed: f64,
    braking: bool,
}

fn run_crossing(layer: Option<f64>) -> Vec<Frame> {
    let mut world = road(layer);
    let observer = world.vehicles().last().unwrap().id;
    let id = world.pedestrians()[0].id;
    let mut previous = world.pedestrians()[0].pose.position;
    trigger(&mut world, layer);
    let mut trace = Vec::new();
    for tick in 0..200 {
        world.step(DT).unwrap();
        assert!(world.impacts().is_empty());
        if tick == 0 {
            assert!(matches!(
                world.scenario_events(),
                [DomainEvent::ScenarioEventTriggered {
                    target_id: Some(actual),
                    spawned_ephemeral: false,
                    ..
                }] if actual.0 == id
            ));
        }
        let p = world.pedestrians()[0].pose.position;
        assert!((p.x - previous.x).hypot(p.y - previous.y) <= 3.2 * DT + 1e-9);
        previous = p;
        let car = world.vehicles().last().unwrap();
        trace.push(Frame {
            blocker: world.pedestrian_occluder_by_id(observer, id).unwrap(),
            pedestrian: p,
            speed: car.speed,
            braking: car.brake_light,
        });
        let entities = world.entity_snapshots();
        let person = entities.iter().find(|e| e.id.0 == id).unwrap();
        for other in entities.iter().filter(|e| e.id != person.id) {
            assert!(!footprints_overlap(
                person.footprint,
                person.pose,
                other.footprint,
                other.pose
            ));
        }
        assert!(world.ego_contact_other_id().is_none());
        if world
            .scenario_events()
            .iter()
            .any(|e| matches!(e, DomainEvent::ScenarioEventCompleted { .. }))
        {
            assert!(p.y > 0.0);
            return trace;
        }
    }
    panic!("crossing did not complete");
}

#[test]
fn hidden_pedestrian_emerges_from_behind_parked_car() {
    let trace = run_crossing(Some(0.0));
    assert_eq!(trace, run_crossing(Some(0.0)));
    let reveal = trace.iter().position(|f| f.blocker.is_none()).unwrap();
    let brake = trace.iter().position(|f| f.braking).unwrap();
    eprintln!(
        "first visible at step {}, first brake at step {}",
        reveal + 1,
        brake + 1
    );
    assert!(reveal > 0 && trace[reveal].pedestrian.y < -1.75);
    assert!(trace[..reveal].iter().all(|f| f.speed == 4.0 && !f.braking));
    assert!(trace[reveal..].iter().all(|f| f.blocker.is_none()));
    assert!(brake >= reveal && trace[brake].pedestrian.y < -1.75);
    assert!(trace[brake].speed < 4.0);
}

#[test]
fn clear_sightline_without_a_car_or_with_a_car_on_a_bridge() {
    for layer in [None, Some(6.0)] {
        let trace = run_crossing(layer);
        assert!(trace.iter().all(|f| f.blocker.is_none()));
        assert!(trace[0].braking && trace[0].speed < 4.0);
    }
}

#[test]
fn moving_vehicle_leaves_the_sightline() {
    let mut world = road(Some(0.0));
    let observer = world.vehicles()[1].id;
    let id = world.pedestrians()[0].id;
    assert!(world.pedestrian_occluder_by_id(id, observer).is_err());
    assert!(world.pedestrian_occluder_by_id(observer, observer).is_err());
    let mut pose = world.vehicles()[0].pose;
    let velocity = Vec3::new(6.0, 0.0, 0.0);
    for tick in 0..60 {
        pose.position.x += velocity.x * DT;
        world.sync_ego_pose(pose, velocity).unwrap();
        world.step(DT).unwrap();
        let blocker = world.pedestrian_occluder_by_id(observer, id).unwrap();
        assert!(world.impacts().is_empty());
        if tick == 0 {
            assert_eq!(blocker, Some(world.vehicles()[0].id));
        }
        if tick == 59 {
            assert_eq!(blocker, None);
        }
    }
}

fn trigger(world: &mut World, layer: Option<f64>) {
    let observer = world.vehicles().last().unwrap().id;
    let id = world.pedestrians()[0].id;
    let event = ScenarioEvent {
        id: "hidden".into(),
        trigger: Trigger::Manual,
        edge: TriggerEdge::Rising,
        max_fires: Some(1),
        cooldown_s: 0.0,
        target: TargetSelector {
            role: TargetRole::EntityById(EntityId(id)),
            filter: TargetFilter::default(),
            resolution: TargetResolution::ExistingOnly,
        },
        action: EventAction::SuddenCross {
            speed_mps: Some(3.2),
            allow_cyclist: false,
        },
    };
    world
        .submit_scenario_command(Command::RegisterScenarioEvents {
            events: vec![event],
        })
        .unwrap();
    let blocker = world.pedestrian_occluder_by_id(observer, id).unwrap();
    // Check the experimental condition immediately before firing the same
    // manual action. The controls must start with a clear line of sight.
    assert_eq!(
        blocker,
        layer.filter(|z| *z == 0.0).map(|_| world.vehicles()[0].id)
    );
    world
        .submit_scenario_command(Command::TriggerScenarioEventNow {
            event_id: "hidden".into(),
        })
        .unwrap();
}

#[test]
fn late_response_to_the_same_crossing_causes_contact() {
    let mut world = road(Some(0.0));
    let driver = world.vehicles()[1].id;
    let person = world.pedestrians()[0].id;
    let mut config = world.native_driver_config(Some(driver)).unwrap();
    config.perception.reaction_delay_s = 1.5;
    world
        .set_native_driver_config(Some(driver), config)
        .unwrap();
    trigger(&mut world, Some(0.0));
    let mut revealed = false;
    for _ in 0..150 {
        world.step(DT).unwrap();
        revealed |= world
            .pedestrian_occluder_by_id(driver, person)
            .unwrap()
            .is_none();
        if let Some(hit) = world.impacts().first() {
            assert!(revealed && hit.relative_speed_mps > 0.);
            assert_eq!((hit.first, hit.second), (driver, person));
            let row = world
                .native_driver_observations(driver)
                .unwrap()
                .into_iter()
                .find(|r| r.id == person)
                .unwrap();
            assert!(row.first_visible_s.unwrap() > 0.);
            let reaction = row.first_detected_s.unwrap() + config.perception.reaction_delay_s;
            assert!(row.available && hit.time_s > reaction);
            // The driver braked, but still reached the moving pedestrian.
            assert!(hit.first_velocity.x > 0. && hit.first_velocity.x < 4.);
            assert!(hit.second_velocity.y > 0.);
            assert_eq!(world.vehicles()[1].speed, 0.);
            assert_eq!(world.pedestrians()[0].speed, 0.);
            let pose = world.pedestrians()[0].pose;
            world.step(DT).unwrap();
            assert!(world.impacts().is_empty());
            assert_eq!(pose, world.pedestrians()[0].pose);
            return;
        }
    }
    panic!("unobserved crossing did not produce a contact");
}
