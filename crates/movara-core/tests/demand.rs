use movara_core::simulation::{RoutePolicy, TripEvent, demand::Flow};
use movara_core::{RoadNetwork, TrafficModelPreset, World, WorldConfig, parse_xodr};

fn highway() -> World {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="1" length="200" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="200"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
    <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    <lane id="-3" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes></road></OpenDRIVE>"#;
    let network = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 2.).unwrap();
    World::new(
        network,
        WorldConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap()
}
#[test]
fn fixed_trip_executes_two_changes_without_rerouting() {
    let mut world = highway();
    world
        .configure_demand(
            vec![Flow {
                entry: 0,
                exit: 2,
                policy: RoutePolicy::Fixed,
                rate: 360,
                start_s: 0,
                count: std::num::NonZeroU32::new(1),
            }],
            50,
        )
        .unwrap();
    world.admit_demand(0).unwrap();
    let mut lanes = vec![];
    for _ in 0..3000 {
        let car = &world.vehicles()[0];
        if lanes.last() != Some(&car.lane_index) {
            lanes.push(car.lane_index);
        }
        world.step(0.02).unwrap();
        if let [
            TripEvent::Arrived {
                exit: 2,
                changes: 0,
                ..
            },
        ] = world.trip_events()
        {
            assert_eq!(lanes, [0, 1, 2]);
            return;
        }
    }
    panic!("did not complete the assigned trip via {lanes:?}");
}

#[test]
fn scheduled_trips_share_an_entry_and_survive_a_failed_reconfiguration() {
    let mut world = highway();
    let flow = Flow {
        entry: 0,
        exit: 1,
        policy: RoutePolicy::Fixed,
        rate: 600,
        start_s: 1,
        count: std::num::NonZeroU32::new(1),
    };
    let mut adaptive = flow.clone();
    adaptive.policy = RoutePolicy::Adaptive;
    world
        .configure_demand(vec![flow.clone(), adaptive], 25)
        .unwrap();
    assert!(
        world
            .configure_demand(vec![flow.clone(), flow], 25)
            .is_err()
    );
    let mut arrived = vec![];
    for tick in 0..1500 {
        world.admit_demand(tick).unwrap();
        if tick == 24 {
            assert!(world.vehicles().is_empty());
        }
        if tick == 25 {
            assert_eq!(world.demand()[0].counts(tick), [1, 1]);
            assert_eq!(world.demand()[1].counts(tick), [1, 0]);
        }
        world.step(0.04).unwrap();
        for e in world.trip_events() {
            if let TripEvent::Arrived { exit, policy, .. } = e {
                arrived.push((*exit, *policy));
            }
        }
    }
    assert_eq!(
        arrived,
        [(1, RoutePolicy::Fixed), (1, RoutePolicy::Adaptive)]
    );
}
#[test]
fn live_insertion_waits_for_a_gap_without_consuming_the_next_scheduled_slot() {
    let mut world = highway();
    let flow = Flow {
        entry: 0,
        exit: 1,
        policy: RoutePolicy::Adaptive,
        rate: 360,
        start_s: 0,
        count: std::num::NonZeroU32::new(2),
    };
    world.configure_demand(vec![flow], 50).unwrap();
    assert!(world.request_vehicle(1, 0).is_err());
    let mut log = vec![];
    for tick in 0..1250 {
        if tick == 1 {
            world.request_vehicle(0, tick).unwrap();
        }
        let arrivals = world.admit_demand(tick).unwrap();
        if tick == 1 {
            assert!(arrivals.is_empty());
            assert_eq!(world.demand()[0].counts(tick), [2, 1]);
        }
        log.extend(arrivals.iter().map(|a| (tick, a.requested_at)));
        world.step(0.02).unwrap();
    }
    assert_eq!(log.len(), 3);
    assert_eq!(log[0], (0, None));
    assert!(log[1].0 > 1 && log[1].0 < 500);
    assert_eq!(log[1].1, Some(1));
    assert_eq!(log[2], (500, None));
}
