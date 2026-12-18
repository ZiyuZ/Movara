use super::*;
use crate::{opendrive::parse_xodr, road_network::TrafficFlowConfig};
use std::collections::BTreeMap;

// Two branches connect the same pair of lanes. Keep the three straight
// sections coincident on both paths to isolate routing from corner speeds.
fn fork(model: TrafficModelPreset) -> OpenWorldTraffic {
    let mut xml = String::from(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>"#);
    for (id, x) in [0, 60, 60, 120].into_iter().enumerate() {
        xml.push_str(&format!(
            r#"<road id="{id}" length="60" junction="-1">
        <planView><geometry s="0" x="{x}" y="0" hdg="0" length="60"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes></road>"#
        ));
    }
    xml.push_str("</OpenDRIVE>");
    let mut net = RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.).unwrap();
    net.entry_lanes = vec![0];
    net.exit_lanes = vec![3];
    for lane in &mut net.driving_lanes {
        lane.predecessors.clear();
        lane.successors.clear();
    }
    for (a, b) in [(0, 1), (0, 2), (1, 3), (2, 3)] {
        net.driving_lanes[a].successors.push(b);
        net.driving_lanes[b].predecessors.push(a);
    }
    net.driving_lanes[1].speed_limit = 6.;
    net.driving_lanes[2].speed_limit = 12.;
    OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            traffic_model: model,
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap()
}

fn parallel(mark: &str) -> RoadNetwork {
    let xml = format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
    <road id="1" length="200" junction="-1">
    <planView><geometry s="0" x="0" y="0" hdg="0" length="200"><line/></geometry></planView>
    <lanes><laneSection s="0"><right>
    <lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/>{mark}</lane>
    <lane id="-2" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    <lane id="-3" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane>
    </right></laneSection></lanes></road></OpenDRIVE>"#
    );
    RoadNetwork::from_opendrive(&parse_xodr(&xml).unwrap(), 2.).unwrap()
}

#[test]
fn partial_origin_can_return_via_a_loop_to_an_earlier_opening() {
    let mut net = parallel("");
    net.driving_lanes[0].successors = vec![0];
    let path = net
        .motor_route_between(&[(0, 195.)], &[(1, 45.)])
        .unwrap()
        .unwrap();
    assert_eq!(path.lanes, [0, 0, 1]);
    assert!((path.distance - 50.).abs() < 1e-6);
    let direct = net
        .motor_route_between(&[(0, 55.)], &[(0, 55.)])
        .unwrap()
        .unwrap();
    assert_eq!(direct.lanes, [0]);
    assert_eq!(direct.distance, 0.);
}

#[test]
fn committed_loop_crossing_advances_once_after_settlement() {
    let mut world = fork(TrafficModelPreset::MovaraNative);
    let id = world.try_enter_vehicle(0).unwrap().unwrap();
    world
        .assign_trip(id, &[0, 1, 3], RoutePolicy::Fixed)
        .unwrap();
    world.vehicles[0].s_along_lane = 59.;
    let mut car = world.vehicles[0].clone();
    car.trip.as_mut().unwrap().path = Arc::from([0, 0, 1, 3]);
    car.s_along_lane = 59.9;
    car.commit_trip(&world, &mut vec![]).unwrap();
    assert_eq!(car.planned_successor, Some(0));
    car.s_along_lane = 0.1;
    car.commit_trip(&world, &mut vec![]).unwrap();
    assert_eq!(car.planned_successor, Some(1));
}

#[test]
fn changes_consume_space_and_respect_directional_openings() {
    let net = parallel(
        r#"<roadMark sOffset="0" type="solid" color="white" weight="standard" laneChange="increase"/>"#,
    );
    assert_eq!(net.motor_routes(0).unwrap().len(), 1);
    assert_eq!(net.motor_routes(2).unwrap().len(), 3);
    let net = parallel("");
    let routes = net.motor_routes_from(0, 180.).unwrap();
    assert_eq!(routes.len(), 2);
    assert!((routes[1].distance - 20.).abs() < 1e-6);
    assert_eq!(net.motor_routes_from(0, 190.).unwrap().len(), 1);
    assert_eq!(net.motor_routes_from(0, 160.).unwrap()[2].lanes, [0, 1, 2]);
}

#[test]
fn shared_approach_can_reconsider_a_turn_only_while_waiting_before_commitment() {
    let mut world = fork(TrafficModelPreset::MovaraNative);
    world.network.driving_lanes[1].is_junction_lane = true;
    world.network.driving_lanes[2].is_junction_lane = true;
    let id = world.try_enter_vehicle(0).unwrap().unwrap();
    world
        .assign_trip(id, &[0, 2, 3], RoutePolicy::Adaptive)
        .unwrap();
    let queue = Delays(BTreeMap::from([(2, vec![(20., 40.)])]));
    let mut waiting = world.vehicles[0].clone();
    waiting.s_along_lane = 58.5;
    waiting.speed = 0.;
    waiting.stopped_s = 15.;
    for (s, speed, grant) in [(58.5, 2., None), (58.6, 0., None), (58.5, 0., Some(2))] {
        let mut car = waiting.clone();
        car.s_along_lane = s;
        car.speed = speed;
        car.junction_grant = grant;
        world.review_trip(&mut car, &queue);
        assert_eq!(car.planned_successor, Some(2));
    }
    world.review_trip(&mut waiting, &queue);
    assert_eq!(waiting.planned_successor, Some(1));
    assert_eq!(waiting.motor_trip().unwrap().remaining(), [0, 1, 3]);
}

#[test]
fn forecast_uses_queue_arrival_and_never_rewards_a_later_departure() {
    let mut net = parallel("");
    let lane = &mut net.driving_lanes[0];
    lane.speed_limit = 10.;
    lane.speed_changes = vec![(50., 5.)];
    let delays = Delays(BTreeMap::from([(0, vec![(0., 45.), (100., 20.)])]));
    // 15 s until the tail, then 20 s to the end. The sample at our
    // own station is not a second driver ahead of us.
    assert_eq!(delays.arrival(lane, 0., 200., 0.), 40.);
    let queue = Delays(BTreeMap::from([(0, vec![(100., 20.)])]));
    assert_eq!(queue.arrival(lane, 0., 200., 4.), 40.);
    assert_eq!(queue.arrival(lane, 0., 200., 10.), 45.);
}

#[test]
fn adjacent_exit_queues_can_exchange_lanes_without_rerouting() {
    check_exit_changes([(0, 1), (1, 0)]);
}

#[test]
fn opposite_sides_cannot_claim_the_same_middle_lane_gap() {
    check_exit_changes([(0, 1), (2, 1)]);
}

fn check_exit_changes(movements: [(usize, usize); 2]) {
    let mut world = OpenWorldTraffic::new(
        parallel(""),
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        73,
    )
    .unwrap();
    let mut exits = BTreeMap::new();
    for station in [152., 139.] {
        for (lane, target) in movements {
            let id = world.try_enter_vehicle(lane).unwrap().unwrap();
            let car = world.vehicles.last_mut().unwrap();
            car.s_along_lane = station;
            car.pose = car.lane_pose(&world.network, lane, station).unwrap();
            car.speed = 6.;
            world
                .assign_trip(id, &[lane, target], RoutePolicy::Fixed)
                .unwrap();
            exits.insert(id, target);
        }
    }
    for _ in 0..3000 {
        world.step(0.02).unwrap();
        assert!(world.native_impacts().is_empty());
        for event in world.trip_events() {
            if let TripEvent::Arrived { vehicle, exit, .. } = event {
                assert_eq!(exits.remove(vehicle), Some(*exit));
            }
        }
        if world.vehicles.is_empty() {
            break;
        }
    }
    assert!(world.vehicles.is_empty() && exits.is_empty());
}

#[test]
fn a_waiting_driver_can_join_a_discharging_queue() {
    let mut world = OpenWorldTraffic::new(
        parallel(""),
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    let mut place = |lane, at, path: &[usize]| {
        let id = world.try_enter_vehicle(lane).unwrap().unwrap();
        let car = world.vehicles.last_mut().unwrap();
        car.s_along_lane = at;
        car.pose = car.lane_pose(&world.network, lane, at).unwrap();
        car.speed = 0.;
        world.assign_trip(id, path, RoutePolicy::Fixed).unwrap();
        id
    };
    let merging = place(1, 187., &[1, 0]);
    let leader = place(0, 187., &[0]);
    let follower = place(0, 178., &[0]);
    let mut yielded = false;
    let mut joined = false;
    for tick in 0..700 {
        // A stopped leader beside the joining car starts moving at 2 s.
        if tick < 100 {
            let car = world.vehicles.iter_mut().find(|c| c.id == leader).unwrap();
            car.speed = 0.;
        }
        world.step(0.02).unwrap();
        assert!(world.native_impacts().is_empty());
        if let Some(car) = world.vehicle_by_id(follower) {
            let step = car.longitudinal_step.unwrap();
            if step.stop_reason == Some(super::super::StopReason::MergeCourtesy) {
                assert_eq!(step.stop_id, Some(merging));
                yielded = true;
            }
        }
        if let Some(car) = world.vehicle_by_id(merging) {
            joined |= car.lane_index == 0;
        }
    }
    assert!(yielded && joined, "yielded={yielded} joined={joined}");
    assert!(world.vehicles.is_empty());
}

#[test]
fn a_queue_inside_the_target_gap_is_not_skipped_at_arrival() {
    let net = parallel("");
    let permissions = LanePermissions::build(&net).unwrap();
    let cost = |delays: Delays| delays.cost(&net, &permissions, &[0, 1], 40.);
    let free = cost(Delays::default());
    assert_eq!(cost(Delays(BTreeMap::from([(1, vec![(35., 20.)])]))), free);
    for station in [42., 52., 60.] {
        let blocked = cost(Delays(BTreeMap::from([(1, vec![(station, 20.)])])));
        let approach = (station - 40.) / net.driving_lanes[0].speed_limit
            + if station >= 52. { CHANGE_COST_S } else { 0. };
        assert!((blocked - free - (20. - approach)).abs() < 1e-6);
    }
}

#[test]
fn equal_cost_changes_prefer_a_later_spacious_opening_with_or_without_guidance() {
    // Two consecutive three-lane sections, one required change.
    let mut net = parallel("");
    for i in 0..3 {
        net.driving_lanes[i].speed_limit = 10.;
        let mut second = net.driving_lanes[i].clone();
        second.index += 3;
        second.key.section_index += 1;
        second.left_adjacent_lane = second.left_adjacent_lane.map(|n| n + 3);
        second.right_adjacent_lane = second.right_adjacent_lane.map(|n| n + 3);
        second.predecessors = vec![i];
        net.driving_lanes[i].successors = vec![i + 3];
        net.driving_lanes.push(second);
    }
    net.exit_lanes = vec![3, 4, 5];
    let check = |net: &RoadNetwork, expected: &[usize]| {
        let mut p = LanePermissions::build(net).unwrap();
        let exit = *expected.last().unwrap();
        let search = |p: &LanePermissions, delay: &Delays| {
            net.search_routes((0, None), 0., Some((exit, 200.)), delay, p, |_| true)
                .pop()
                .unwrap()
        };
        let free = Delays::default();
        let reference = search(&p, &free);
        assert_eq!(reference.lanes, expected);
        let queue = Delays(BTreeMap::from([(1, vec![(100., 35.)])]));
        let delayed = search(&p, &queue);
        p.guidance = Arc::new(Guidance::new(net, &p, [exit].into_iter()));
        for (costs, baseline) in [(&free, reference), (&queue, delayed)] {
            let route = search(&p, costs);
            assert_eq!(route.lanes, baseline.lanes);
            assert_eq!(route.seconds, baseline.seconds);
        }
    };
    check(&net, &[0, 3, 4]);
    // Remove all but the first 20 metres of the later opening.
    let mut stripe = parallel(
        r#"<roadMark sOffset="20" type="solid" color="white" weight="standard" laneChange="none"/>"#,
    );
    for marking in &mut stripe.road_markings {
        marking.key.section_index = 1;
    }
    net.road_markings = stripe.road_markings;
    check(&net, &[0, 1, 4]);
    // Both alternatives start by shifting to lane 1. Only the second
    // manoeuvre differs once the later 3 -> 4 opening is closed.
    let mut stripe = parallel(
        r#"<roadMark sOffset="0" type="solid" color="white" weight="standard" laneChange="none"/>"#,
    );
    for marking in &mut stripe.road_markings {
        marking.key.section_index = 1;
    }
    net.road_markings = stripe.road_markings;
    check(&net, &[0, 1, 4, 5]);
}

#[test]
fn native_driver_leaves_room_for_a_second_shift_and_responds_to_observed_queues() {
    let start = |path: &[usize], queue: bool| {
        let mut world = OpenWorldTraffic::new(
            parallel(""),
            TrafficFlowConfig {
                traffic_model: TrafficModelPreset::MovaraNative,
                target_vehicle_count: 0,
                target_cyclist_count: Some(0),
                target_pedestrian_count: Some(0),
                ..Default::default()
            },
            42,
        )
        .unwrap();
        let id = world.try_enter_vehicle(0).unwrap().unwrap();
        world.assign_trip(id, path, RoutePolicy::Fixed).unwrap();
        if queue {
            let lane = &world.network.driving_lanes[0];
            let pose = world.network.sample_lane_pose(lane.index, 70.).unwrap();
            let mut leader = world.vehicles[0].clone();
            leader.id = id + 1;
            leader.trip = None;
            leader.s_along_lane = 70.;
            leader.pose = pose;
            leader.speed = 0.;
            world.vehicles.push(leader);
        }
        for _ in 0..1500 {
            if queue {
                world.vehicles[1].speed = 0.;
            }
            world.step(0.02).unwrap();
            let car = world.vehicle_by_id(id).unwrap();
            if car.lane_change.is_some() {
                return car.s_along_lane;
            }
        }
        panic!("driver missed the opening")
    };
    let clear = start(&[0, 1], false);
    assert!(clear > 30. && clear < 180., "{clear}");
    assert!(start(&[0, 1, 2], false) < clear);
    assert!(start(&[0, 1], true) < clear);
}

#[test]
fn fixed_trip_executes_two_changes_without_rerouting() {
    let mut world = OpenWorldTraffic::new(
        parallel(""),
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    world
        .configure_demand(
            vec![crate::road_network::demand::Flow {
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
    use crate::road_network::demand::Flow;
    let mut world = fork(TrafficModelPreset::MovaraNative);
    let flow = Flow {
        entry: 0,
        exit: 3,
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
        [(3, RoutePolicy::Fixed), (3, RoutePolicy::Adaptive)]
    );
}
#[test]
fn live_insertion_waits_for_a_gap_without_consuming_the_next_scheduled_slot() {
    use crate::road_network::demand::Flow;
    let mut world = fork(TrafficModelPreset::MovaraNative);
    let flow = Flow {
        entry: 0,
        exit: 3,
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
#[test]
fn both_drivers_reach_the_same_exit_after_a_detour() {
    for model in [TrafficModelPreset::MovaraNative, TrafficModelPreset::Krauss] {
        for policy in [RoutePolicy::Fixed, RoutePolicy::Adaptive] {
            let mut world = fork(model);
            let path = world.network.motor_routes(0).unwrap().remove(0).lanes;
            assert_eq!(path, [0, 2, 3]);
            let id = world.try_enter_vehicle(0).unwrap().unwrap();
            assert!(world.assign_trip(id, &[0, 3], policy).is_err());
            world.assign_trip(id, &path, policy).unwrap();
            // A stationary queue at the next decision. Remove it once
            // observed, letting the fixed trip finish on the original lane.
            let mut queue = world.vehicles[0].clone();
            queue.id = 999;
            queue.lane_index = 2;
            queue.s_along_lane = 35.;
            queue.pose = queue.lane_pose(&world.network, 2, 35.).unwrap();
            queue.speed = 0.;
            queue.stopped_s = 45.;
            queue.trip = None;
            queue.planned_successor = None;
            world.vehicles.push(queue);
            world.step(0.02).unwrap();
            world.vehicles.retain(|v| v.id == id);
            let expected = if policy == RoutePolicy::Fixed { 2 } else { 1 };
            assert_eq!(
                world.vehicles[0].motor_trip().unwrap().remaining(),
                [0, expected, 3]
            );
            assert_eq!(world.trip_events().len(), usize::from(expected == 1));
            let mut used = false;
            for _ in 0..2000 {
                world.step(0.02).unwrap();
                if world.vehicles.is_empty() {
                    break;
                }
                used |= world.vehicles[0].lane_index == expected;
            }
            assert!(used);
            assert!(
                matches!(world.trip_events(),[TripEvent::Arrived{vehicle,exit:3,changes,..}] if *vehicle==id && *changes==u32::from(expected==1)),
                "{model:?} {policy:?}"
            );
        }
    }
}
#[test]
fn brief_stops_blocked_turns_and_queues_behind_do_not_reroute() {
    let mut world = fork(TrafficModelPreset::Krauss);
    let id = world.try_enter_vehicle(0).unwrap().unwrap();
    world
        .assign_trip(id, &[0, 2, 3], RoutePolicy::Adaptive)
        .unwrap();
    let mut car = world.vehicles[0].clone();
    car.speed = 0.;
    car.s_along_lane = 12.;
    car.stopped_s = 10.;
    assert!(Delays::observe(&[car.clone()]).0.is_empty());
    let delay = Delays(BTreeMap::from([
        (0, vec![(3., 30.)]),
        (2, vec![(20., 40.)]),
    ]));
    let lane = &world.network.driving_lanes[0];
    assert_eq!(
        delay.arrival(lane, car.s_along_lane, lane.length, 0.),
        Delays::default().arrival(lane, car.s_along_lane, lane.length, 0.)
    );
    world.network.restricted_turns.insert([0, 0, 1]);
    world.review_trip(&mut car, &delay);
    assert_eq!(car.motor_trip().unwrap().remaining(), [0, 2, 3]);
    world.network.restricted_turns.clear();
    world.event_time = 10.;
    world.review_trip(&mut car, &delay);
    assert_eq!(car.motor_trip().unwrap().remaining(), [0, 1, 3]);
    world.event_time = 14.;
    world.review_trip(&mut car, &Delays(BTreeMap::from([(1, vec![(10., 60.)])])));
    assert_eq!(car.motor_trip().unwrap().remaining(), [0, 1, 3]);
}

#[test]
fn a_near_follower_does_not_hide_adjacent_traffic_in_the_mirror() {
    use crate::road_network::{PerceptionConfig, spatial::Neighborhood, visibility::Vision};
    let mut world = OpenWorldTraffic::new(
        parallel(""),
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            ..Default::default()
        },
        42,
    )
    .unwrap();
    for (lane, station) in [(1, 140.), (1, 133.), (0, 100.)] {
        let id = world.try_enter_vehicle(lane).unwrap().unwrap();
        let car = world.vehicles.last_mut().unwrap();
        car.s_along_lane = station;
        car.pose = car.lane_pose(&world.network, lane, station).unwrap();
        if station == 140. {
            world.assign_trip(id, &[1, 0], RoutePolicy::Fixed).unwrap();
        }
    }
    let visible = |world: &OpenWorldTraffic, config| {
        let near = Neighborhood::new(world);
        let view = Vision::indexed(world, &world.vehicles[0], config, &near);
        view.observes_index(2).visible
    };
    assert!(visible(&world, PerceptionConfig::default()));
    assert!(!visible(
        &world,
        PerceptionConfig {
            fov_rad: std::f64::consts::PI,
            ..Default::default()
        }
    ));
    // A real blocker on the mirror ray must still hide the rear car.
    world.vehicles[1].pose = world.network.sample_lane_pose(0, 109.).unwrap();
    world.vehicles[1].pose.position.y -= 0.7;
    assert!(!visible(&world, PerceptionConfig::default()));
}
