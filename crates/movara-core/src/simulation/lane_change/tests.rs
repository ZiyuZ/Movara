use super::*;
use crate::simulation::braking::integrate;

use crate::VehicleModel;

#[test]
fn native_sweep_takes_longer_at_speed_and_stalls_at_rest() {
    let (world, lane) = crate::simulation::two_lane_test_world();
    let mut car = world.vehicles()[0].clone();
    let mut last = 0.;
    for speed in [4., 9., 16., 28.] {
        car.speed = speed;
        let duration = Timing::preferred(car.driver_profile.style, car.speed, 3.5).duration;
        assert!(duration > last);
        last = duration;
    }
    let stopped = integrate(Default::default(), 1., 0., 0., 0., 1.);
    let change = LaneChange {
        source_lane: lane,
        target_lane: world.network().driving_lanes[lane]
            .left_adjacent_lane
            .unwrap(),
        progress: 0.35,
        duration_s: last,
        signal_lead_s: 0.,
        sweep_m: 12.,
        steering_bias: 0.,
    };
    assert_eq!(change.at(stopped, 1., 0.).progress, change.progress);
}

#[test]
fn a_short_signal_approach_ends_at_the_painted_line_in_both_lanes() {
    let (mut world, source) = crate::simulation::two_lane_test_world();
    let mut net = world.network().clone();
    let target = net.driving_lanes[source].left_adjacent_lane.unwrap();
    net.driving_lanes[target].signal_group = Some(crate::SignalGroup::EastWest);
    // The adjacent lane's stop line is much earlier, on the same deck.
    // A coincident line on the flyover should not close the lower lane.
    let line = |x: f64, z: f64| crate::network::PavementMark {
        id: "stripe".into(),
        name: String::new(),
        grade: 0.,
        contours: vec![],
        kind: crate::road_layout::PavementKind::StopLine,
        lane_index: Some(target),
        road_s: x,
        center: crate::Vec3::new(x, -1.75, z),
        heading: std::f64::consts::FRAC_PI_2,
        width: 0.4,
        length: 3.45,
    };
    net.view.pavement_marks.push(line(9.5, 7.));
    let high = net.lane_change_windows().unwrap();
    assert!(high[source].iter().any(|w| w.target == target));
    net.view.pavement_marks.push(line(9.5, 0.));
    let low = net.lane_change_windows().unwrap();
    assert!(low[source].iter().all(|w| w.target != target));
    assert!(low[target].iter().all(|w| w.target != source));
    // A dashed line does not entitle a driver to start a shift whose
    // minimum sweep and indicator lead-in would reach the crosswalk.
    world
        .set_traffic_model(crate::TrafficModelPreset::MovaraNative)
        .unwrap();
    std::sync::Arc::make_mut(&mut world.signals.lane_signs)[target].stop_edge = Some(35.);
    let mut car = world.vehicles()[0].clone();
    car.lane_index = source;
    car.speed = 6.;
    car.s_along_lane = 3.;
    assert!(world.may_change_lane(&car, target, Timing::fixed(3.6, 0.8)));
    car.s_along_lane = 20.;
    assert!(!world.may_change_lane(&car, target, Timing::fixed(3.6, 0.8)));
}

#[test]
fn a_short_merge_unwinds_the_front_corner_before_the_median() {
    let mut world = merge_queue(2, 3.4, &[(VehicleModel::ModelY, -2, 48., -1, None)]);
    let mut net = world.network().clone();
    net.static_objects.push(crate::StaticObject {
        kind: crate::StaticKind::Median,
        start: [42., 0., 0.],
        end: Some([64., 0., 0.]),
        width: 0.14,
        height: 1.,
    });
    world.map = std::sync::Arc::new(crate::CompiledMap::new(net).unwrap());
    let car = &world.vehicles()[0];
    let source_lane = car.lane_index;
    let target_lane = world.network().driving_lanes[source_lane]
        .left_adjacent_lane
        .unwrap();
    let mut change = LaneChange {
        source_lane,
        target_lane,
        duration_s: 3.,
        signal_lead_s: 0.,
        sweep_m: 9.,
        progress: 0.,
        steering_bias: 0.,
    };
    assert!(change.plan_steering(&world, car, 9., None).unwrap());
    assert!(change.steering_bias > 0.);
    let (length, width, height) = car.dimensions(world.config);
    let mut pose = car.pose;
    for i in 1..=180 {
        change.progress = i as f64 / 180.;
        let mut p = change
            .pose(world.network(), 48. + change.progress * 9., 2.5, true)
            .unwrap();
        p.yaw = super::super::steering::rolling_yaw(pose, p, car.wheelbase(length));
        assert!(
            world
                .map
                .static_overlap(p, crate::Footprint::Rectangle { length, width }, height)
                .is_none()
        );
        pose = p;
    }
}

#[test]
fn a_lane_change_never_commits_to_the_least_intrusive_collision() {
    // A fixed barrier separates two traffic lanes with a break at
    // the far end. The shortest path still crosses the barrier.
    let mut world = merge_queue(2, 3.4, &[(VehicleModel::ModelY, -2, 48., -1, None)]);
    let mut net = world.network().clone();
    net.static_objects.push(crate::StaticObject {
        kind: crate::StaticKind::Barrier,
        start: [42., -3.4, 0.],
        end: Some([51.4, -3.4, 0.]),
        width: 0.18,
        height: 1.,
    });
    world.map = std::sync::Arc::new(crate::CompiledMap::new(net).unwrap());
    let car = &world.vehicles()[0];
    let source_lane = car.lane_index;
    let mut change = LaneChange {
        source_lane,
        target_lane: world.network().driving_lanes[source_lane]
            .left_adjacent_lane
            .unwrap(),
        duration_s: 3.,
        signal_lead_s: 0.,
        sweep_m: 9.,
        progress: 0.,
        steering_bias: 0.,
    };
    let initial = change;
    assert!(!change.plan_steering(&world, car, 9., None).unwrap());
    assert_eq!(initial, change);
    assert!(change.plan_steering(&world, car, 22., None).unwrap());
    assert!(change.sweep() > 9.);
}

fn merge_queue(
    count: i32,
    width: f64,
    cars: &[(VehicleModel, i32, f64, i32, Option<f64>)],
) -> World {
    queue_on(count, width, "<line/>", cars)
}

#[test]
fn preview_can_see_a_ramp_across_two_shifts_without_following_the_wrong_lane() {
    let world = merge_queue(3, 3.5, &[(VehicleModel::ModelY, -1, 15., -3, None)]);
    let mut car = world.vehicles()[0].clone();
    let path = car.motor_trip().unwrap().remaining().to_vec();
    assert_eq!(path.len(), 3);
    let sections: Vec<_> = world.speed_sections(&car, 200.).collect();
    assert_eq!(sections.len(), 3);
    for (i, (lane, station, distance)) in sections.iter().enumerate() {
        assert_eq!(lane.index, path[i]);
        assert!((distance - i as f64 * MIN_CHANGE_ROOM_M).abs() < 1e-5);
        assert!((station - car.s_along_lane - distance).abs() < 1e-5);
    }
    assert_eq!(world.driving_sections(&car, 200.).count(), 1);
    assert_eq!(world.speed_sections(&car, 20.).count(), 2);
    car.s_along_lane = 140.;
    assert_eq!(world.speed_sections(&car, 200.).count(), 1);
}

fn queue_on(
    count: i32,
    width: f64,
    geometry: &str,
    cars: &[(VehicleModel, i32, f64, i32, Option<f64>)],
) -> World {
    use crate::simulation::population::{Location, PlacedVehicle, Population};
    use crate::{WorldConfig, parse_xodr};
    let lanes = (-count..=-1)
        .rev()
        .map(|id| {
            format!(
                r#"
        <lane id="{id}" type="driving">
        <width sOffset="0" a="{width}" b="0" c="0" d="0"/>
        <roadMark sOffset="0" type="broken" laneChange="both"/>
        <roadMark sOffset="128.8" type="solid" laneChange="none"/>
        </lane>"#
            )
        })
        .collect::<String>();
    let doc = parse_xodr(&format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="main" length="175" junction="-1">
        <type s="0" type="town"><speed max="50" unit="km/h"/></type>
        <planView><geometry s="0" x="0" y="0" hdg="0" length="175">{geometry}</geometry></planView>
        <lanes><laneSection s="0"><right>{lanes}</right></laneSection></lanes></road></OpenDRIVE>"#
    ))
    .unwrap();
    let net = RoadNetwork::from_xodr(&doc, 2.).unwrap();
    let key = |id| {
        net.driving_lanes
            .iter()
            .find(|l| l.key.lane_id == id)
            .unwrap()
            .key
            .clone()
    };
    let car = |model, lane, x, exit| {
        let index = net
            .driving_lanes
            .iter()
            .find(|l| l.key.lane_id == lane)
            .unwrap()
            .index;
        let point = net.sample_lane_pose(index, x).unwrap().position;
        PlacedVehicle {
            name: format!("{model:?} {x}"),
            model: Some(model),
            start: Location {
                key: key(lane),
                x: point.x,
                y: point.y,
            },
            exit: Some(key(exit)),
            speed_mps: 0.,
            headsign: None,
            stops: None,
            curb_stop: None,
        }
    };

    let pop = Population {
        vehicles: cars
            .iter()
            .map(|&(model, lane, x, exit, via)| {
                let mut v = car(model, lane, x, exit);
                v.stops = via.map(|x| {
                    vec![crate::simulation::demand::FlowStop {
                        name: None,
                        at: Location {
                            key: key(exit),
                            x,
                            y: width * (exit as f64 + 0.5),
                        },
                        seconds: 0.,
                        next_headsign: None,
                    }]
                });
                v
            })
            .collect(),
        ..Default::default()
    };
    let cfg = WorldConfig {
        traffic_model: TrafficModelPreset::MovaraNative,
        target_vehicle_count: 0,
        target_pedestrian_count: Some(0),
        target_cyclist_count: Some(0),
        heterogeneity: 0.,
        ..Default::default()
    };
    World::new_with_population(net, cfg, 11, vec![], &pop, (vec![], 20)).unwrap()
}

#[test]
fn a_yielding_bus_still_blocks_the_first_half_of_a_crossing_sweep() {
    let world = merge_queue(
        2,
        3.35,
        &[
            (VehicleModel::Passat, -2, 48., -1, None),
            (VehicleModel::HigerA10, -1, 46.5, -2, None),
        ],
    );
    let car = &world.vehicles()[0];
    let bus = &world.vehicles()[1];
    let observed = super::super::lateral::Body::observed(bus, world.config);
    let mut change = LaneChange {
        source_lane: car.lane_index,
        target_lane: bus.lane_index,
        progress: 0.,
        duration_s: 3.6,
        signal_lead_s: 0.,
        sweep_m: 9.,
        steering_bias: 0.,
    };
    // Both endpoints clear the bus, but the inside rear corner
    // passes through its nose. There is no room for a longer arc.
    let initial = change;
    assert!(
        !change
            .plan_steering(&world, car, 9., Some(observed))
            .unwrap()
    );
    assert_eq!(change, initial);
    assert!(change.plan_steering(&world, car, 9., None).unwrap());
}

#[test]
fn stopped_drivers_can_exchange_lanes_with_a_partial_longitudinal_overlap() {
    // Two queues each need the opposite lane. Both leading cars
    // stopped near the last dashed stripe, 2.5 m apart lengthwise.
    for van in [false, true] {
        assert_stopped_exchange(van);
    }
}

fn assert_stopped_exchange(van: bool) {
    let mut world = merge_queue(
        3,
        3.35,
        &[
            (VehicleModel::QinPlusEV, -2, 88., -3, None),
            (VehicleModel::CaoCao60, -3, 85.5, -2, None),
            (VehicleModel::ModelY, -2, 80.8, -3, None),
            (VehicleModel::Passat, -3, 78.3, -2, None),
        ],
    );
    if van {
        // The tall body covers the target-lane sample alongside
        // the front car. Only the lane beyond the nose is visible.
        let cars = &mut world.traffic.vehicles;
        cars[0].vehicle_model = Some(VehicleModel::Passat);
        cars[1].vehicle_model = None;
        cars[1].vehicle_body = Some(crate::VehicleBody::DeliveryVan);
        cars[2].vehicle_model = Some(VehicleModel::QinPlusEV);
        cars[3].vehicle_model = Some(VehicleModel::D1);
    }
    let lane = world.traffic.vehicles[0].lane_index;
    let target = world.traffic.vehicles[1].lane_index;
    let at = world
        .map
        .lane_permissions
        .openings(lane, target)
        .next()
        .unwrap()
        .wait_at();
    let length = |i: usize| world.traffic.vehicles[i].dimensions(world.config).0;
    let spacing = |i| 2. + 0.5 * (length(i) + length(i + 2));
    let offsets = [0., 2.5, spacing(0), 2.5 + spacing(1)];
    for (v, back) in world.traffic.vehicles.iter_mut().zip(offsets) {
        v.s_along_lane = at - back;
        v.pose = world
            .map
            .network
            .sample_lane_pose(v.lane_index, v.s_along_lane)
            .unwrap();
    }
    for dt in [0.05, 0.025, 0.1] {
        let mut trial = world.clone();
        for _ in 0..(50. / dt) as usize {
            trial.step(dt).unwrap();
            assert!(
                trial.impacts().is_empty(),
                "contact at {dt}: {:?}",
                trial.impacts()
            );
            assert!(
                trial
                    .vehicles()
                    .iter()
                    .all(|v| v.s_along_lane < 128.8 || v.lane_change.is_none())
            );
        }
        assert!(
            trial.vehicles().is_empty(),
            "exchange stalled at {dt}, van={van}: {:?}",
            trial
                .vehicles()
                .iter()
                .map(|v| (v.id, v.lane_index, v.s_along_lane, v.speed, v.lane_change))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_queued_pair_can_move_to_the_inside_of_a_curve_together() {
    // Two cars wait on a curved diversion at the usual
    // 2 m bumper gap, the second already occupying both lanes. At
    // the same road stations the inner arc is about 33 cm shorter.
    let mut world = queue_on(
        3,
        3.55,
        r#"<arc curvature="-0.01282051282"/>"#,
        &[
            (VehicleModel::ModelY, -2, 104., -3, None),
            (VehicleModel::ModelY, -2, 97.203, -3, None),
        ],
    );
    let cars = &mut world.traffic.vehicles;
    let lane = cars[0].lane_index;
    let target = world.map.network.driving_lanes[lane]
        .right_adjacent_lane
        .unwrap();
    let at = world
        .map
        .lane_permissions
        .openings(lane, target)
        .next()
        .unwrap()
        .wait_at();
    for (car, s) in cars.iter_mut().zip([at, at - 6.797]) {
        car.s_along_lane = s;
        car.pose = world.map.network.sample_lane_pose(lane, s).unwrap();
    }
    cars[1].lane_change = Some(LaneChange {
        source_lane: lane,
        target_lane: target,
        progress: 0.0184,
        duration_s: 4.,
        signal_lead_s: 0.,
        sweep_m: 9.,
        steering_bias: 0.,
    });
    for dt in [0.05, 0.025, 0.1] {
        let mut trial = world.clone();
        for _ in 0..(35. / dt) as usize {
            trial.step(dt).unwrap();
            assert!(trial.impacts().is_empty(), "{:?}", trial.impacts());
        }
        assert!(trial.vehicles().is_empty(), "blocked queue at {dt}");
    }
}

#[test]
fn a_bus_can_leave_a_queue_when_its_follower_has_begun_the_opposite_shift() {
    // The westbound bus needs three changes
    // before the solid line at 128.8 m. The two cars moving in
    // the opposite direction across it need the curb at 71.39 m.
    // The second vehicle has just started its sweep. The third
    // cannot launch until the second vacates the middle lane.
    let curb = Some(71.392795);
    let mut world = merge_queue(
        4,
        3.4,
        &[
            (VehicleModel::HigerA10, -4, 68.43, -1, None),
            (VehicleModel::ModelY, -3, 58.7865, -4, curb),
            (VehicleModel::QinPlusEV, -2, 46.392795, -4, curb),
            (VehicleModel::Xingyuan, -3, 52.3205, -3, None),
            (VehicleModel::Gl8, -4, 51.7785, -4, None),
        ],
    );
    let actors = &mut world.traffic.vehicles;
    actors[0].driver_profile.style = DriverStyle::Aggressive;
    actors[1].driver_profile.style = DriverStyle::Cautious;
    actors[1].lane_change = Some(LaneChange {
        source_lane: actors[1].lane_index,
        target_lane: actors[0].lane_index,
        progress: 0.03781,
        duration_s: 4.,
        signal_lead_s: 0.,
        sweep_m: 9.,
        steering_bias: 0.,
    });
    actors[1].pose.position.y -= 0.00173;
    actors[1].pose.yaw = -0.02176;
    actors[1].course = Some(-0.015);
    actors[1].steering_angle = 0.013516;
    for dt in [0.05, 0.025, 0.1] {
        let mut trial = world.clone();
        for _ in 0..(50. / dt) as usize {
            trial.step(dt).unwrap();
            assert!(trial.impacts().is_empty(), "{:?}", trial.impacts());
        }
        assert!(trial.vehicles().is_empty(), "blocked swap at {dt}");
    }
}

#[test]
fn a_bus_with_its_nose_in_front_can_open_a_gap_beside_a_short_bay() {
    // A fast arrival brakes to a standstill beside the bus. Its
    // centre is then 2 m ahead, but the bus's bumper still leads.
    let mut world = merge_queue(
        4,
        3.4,
        &[
            (VehicleModel::HigerA10, -4, 56.392795, -1, None),
            (VehicleModel::ModelY, -3, 56.392795, -4, Some(71.392795)),
        ],
    );
    world.traffic.vehicles[1].speed = 8.;
    for dt in [0.025, 0.05, 0.1] {
        let mut trial = world.clone();
        let mut passed = [false; 2];
        for _ in 0..(64. / dt) as usize {
            trial.step(dt).unwrap();
            assert!(trial.impacts().is_empty(), "step {dt}");
            for car in trial.vehicles() {
                let i = car.id as usize - 1;
                let limit = [128.8, 71.392795][i];
                if !passed[i] && car.s_along_lane >= limit {
                    assert!(car.lane_change.is_none());
                    let key = &trial.network().driving_lanes[car.lane_index].key;
                    assert_eq!(key.lane_id, [-1, -4][i]);
                    passed[i] = true;
                }
            }
        }
        assert_eq!(passed, [true; 2], "missed deadline at step {dt}");
        assert!(
            trial.vehicles().is_empty(),
            "blocked interchange at step {dt}"
        );
    }
}

#[test]
fn a_diagonal_follower_must_not_freeze_the_next_mandatory_change() {
    let mut world = merge_queue(
        3,
        3.35,
        &[
            (VehicleModel::QinPlusEV, -2, 107.99, -1, None),
            (VehicleModel::D1, -3, 101.3975, -1, None),
            (VehicleModel::Gl8, -2, 94.23, -1, None),
        ],
    );
    // In this queue, the second vehicle
    // has traversed 84% of its sweep from the outside lane. The
    // third is still signalling. The first cannot see past them.
    let actors = &mut world.traffic.vehicles;
    let middle = actors[0].lane_index;
    let left = world.map.network.driving_lanes[middle]
        .left_adjacent_lane
        .unwrap();
    for (i, target, progress) in [(1, middle, 0.84), (2, left, 0.)] {
        let car = &mut actors[i];
        car.lane_change = Some(LaneChange {
            source_lane: car.lane_index,
            target_lane: target,
            progress,
            duration_s: 3.6,
            signal_lead_s: 0.,
            sweep_m: 9.,
            steering_bias: 0.,
        });
    }
    actors[1].pose.position.y = actors[0].pose.position.y - 0.107;
    actors[1].pose.yaw = 0.404;
    actors[1].course = Some(0.202);
    for dt in [0.025, 0.05, 0.1] {
        let mut trial = world.clone();
        let mut advanced = false;
        for _ in 0..(48. / dt) as usize {
            trial.step(dt).unwrap();
            assert!(trial.impacts().is_empty(), "{:?}", trial.impacts());
            let Some(front) = trial.vehicles().first() else {
                break;
            };
            if front.id == 1 && front.lane_change.is_none() && front.lane_index == middle {
                advanced |= front.s_along_lane > 108.5;
            }
        }
        assert!(
            advanced && trial.vehicles().is_empty(),
            "queue did not clear at step {dt}"
        );
    }
}

#[test]
fn a_blind_launch_uses_only_the_spare_room_in_the_current_lane() {
    let (mut world, lane) = crate::simulation::two_lane_test_world();
    let target = world.network().driving_lanes[lane]
        .left_adjacent_lane
        .unwrap();
    // The receiving lane continues upstream, out of mirror range.
    std::sync::Arc::get_mut(&mut world.map)
        .unwrap()
        .network
        .driving_lanes[target]
        .predecessors
        .push(lane);
    let aim = 5.7;
    let window = crate::network::lane_permissions::MergeWindow {
        target,
        first_start: 0.,
        last_start: 9.,
        end: 21.,
    };
    let mut car = world.vehicles()[0].clone();
    car.lane_index = lane;
    car.s_along_lane = aim;
    car.speed = 0.;
    car.stopped_s = 3.;
    let mut frame = crate::simulation::native::Frame::default();
    frame.time = Some(world.scenario.event_time);
    frame.lane_views.push(LaneView {
        lane: target,
        rear: -16.,
        front: 25.,
    });
    let advance = |f: &crate::simulation::native::Frame, traffic: &[Occupant]| {
        world.improve_merge_view(&car, f, &window, aim, traffic)
    };
    assert_eq!(advance(&frame, &[]), 8.);
    assert_eq!(advance(&frame, &[(8, 10., 0.)]), aim);
    // Improving the view is not permission to start shifting.
    assert!(!Neighbors::default().observed_gap_safe(
        &world.network().driving_lanes[target],
        &car,
        &frame,
        &world,
        4.4,
        false
    ));
    frame.lane_views[0].rear = -120.;
    assert_eq!(advance(&frame, &[]), aim);
}

#[test]
fn equal_visibility_across_a_seam_is_not_a_blind_spot() {
    let station = 28.900040619547866;
    let margin = 7.219;
    let lookback = rear_lookback(60. / 3.6, 0.00003104920488647302, 0., 4.8, 1.5);
    let view = LaneView {
        lane: 1,
        rear: station - (margin + lookback),
        front: station + 8.,
    };
    assert!(view.covers(station - margin - lookback, station + margin));
    assert!(view.covers(view.rear.next_down(), view.front.next_up()));
    assert!(!view.covers(view.rear - 1e-6, view.front));
    assert!(!view.covers(view.rear, view.front + 1e-6));
}

#[test]
fn a_late_merge_leaves_time_to_finish_before_the_stop_line() {
    let mut change = LaneChange {
        source_lane: 0,
        target_lane: 1,
        progress: 0.,
        signal_lead_s: 0.5,
        duration_s: 3.,
        sweep_m: 12.,
        steering_bias: 0.,
    };
    let mut distance = 18.5;
    assert!((change.completion_speed(distance) - 5.).abs() < 1e-8);
    for _ in 0..70 {
        let speed = change.completion_speed(distance);
        let motion = integrate(Default::default(), 1., speed, 0., 0., 0.05);
        let travel = motion.at(0.05).travel_m;
        change = change.at(motion, 0.05, travel);
        distance -= travel;
    }
    assert!((distance - MERGE_BUFFER_M).abs() < 1e-8);
    assert!(change.progress > 0.99999);
    change.progress = 0.98;
    assert!(change.completion_speed(0.5) > 0.);
}

#[test]
fn the_first_shift_allows_for_the_next_launch_before_signalling() {
    let world = merge_queue(4, 3.5, &[(VehicleModel::HigerA10, -1, 5., -4, None)]);
    let mut bus = world.vehicles()[0].clone();
    let target = bus.planned_change(world.network()).unwrap();
    let next = world.next_merge(&bus, target).unwrap();
    bus.speed = 12.;
    // Put the bus where it has less than the preferred time but
    // enough to shift without braking for the intermediate queue.
    let min = Timing::reference(bus.driver_profile.style).horizon();
    let wanted = world.preferred_change(&bus, target).horizon();
    let available = 0.5 * (min + wanted);
    bus.s_along_lane = next.wait - TARGET_ROOM_M - available * bus.speed;
    assert!(bus.s_along_lane > 0.);
    bus.pose = world
        .network()
        .sample_lane_pose(bus.lane_index, bus.s_along_lane)
        .unwrap();
    let time = world.change_timing(&bus, target).horizon();
    assert!(
        time >= min && time <= available + 1e-7,
        "{min} <= {time} <= {available}"
    );
}

#[test]
fn mandatory_opening_spends_available_time_continuously() {
    for style in [
        DriverStyle::Standard,
        DriverStyle::Aggressive,
        DriverStyle::SlowReaction,
        DriverStyle::Cautious,
    ] {
        let min = Timing::reference(style);
        let normal = Timing::preferred(style, 16., 3.5);
        let wide = Timing::preferred(style, 16., 4.5);
        assert!((wide.duration.powi(2) / 4.5 - normal.duration.powi(2) / 3.5).abs() < 1e-9);
        let mut last = min;
        for i in 0..=650 {
            let seconds = i as f64 / 100.;
            let actual = normal.fit(style, seconds);
            assert!(
                (actual.horizon() - seconds.clamp(min.horizon(), normal.horizon())).abs() < 1e-9
            );
            assert!((0.0..=0.010001).contains(&(actual.duration - last.duration)));
            assert!((0.0..=0.010001).contains(&(actual.signal - last.signal)));
            last = actual;
        }
    }
}

#[test]
fn rolling_sweep_is_independent_of_step_size_through_a_stop_and_launch() {
    let initial = LaneChange {
        source_lane: 0,
        target_lane: 1,
        progress: 0.1,
        duration_s: 4.,
        signal_lead_s: 0.07,
        sweep_m: 16.,
        steering_bias: 0.,
    };
    for (speed, pressure, accel) in [(6., 0., -8.), (1., 0.1, 6.), (4.2, 0.7, 3.)] {
        let run = |n: usize| {
            let dt = 1.2 / n as f64;
            let (mut v, mut p, mut change) = (speed, pressure, initial);
            for _ in 0..n {
                let motion = integrate(Default::default(), 1., v, p, accel, dt);
                let sample = motion.at(dt);
                change = change.at(motion, dt, sample.travel_m);
                (v, p) = (sample.speed, sample.brake_fraction);
            }
            change.progress
        };
        assert!((run(1) - run(120)).abs() < 1e-9);
    }
    let cruising = integrate(Default::default(), 1., 12., 0., 0., 1.);
    assert_eq!(initial.at(cruising, 1., 0.5).progress, initial.progress);
}

#[test]
fn native_sweep_comfort_on_a_straight_road() {
    let (world, lane) = crate::simulation::two_lane_test_world();
    let target = world.network().driving_lanes[lane]
        .left_adjacent_lane
        .unwrap();
    let mut last_v = f64::INFINITY;
    for speed in [5., 9., 16.] {
        let timing = Timing::preferred(DriverStyle::Standard, speed, 3.5);
        let mut change = world.vehicles()[0].clone();
        change.lane_index = lane;
        change.s_along_lane = 0.;
        change.speed = speed;
        change.pose = world.network().sample_lane_pose(lane, 0.).unwrap();
        let change = world
            .prepare_change(&change, target, timing, None, None)
            .unwrap()
            .unwrap();
        let dt = 0.01;
        let motion = integrate(Default::default(), 1., speed, 0., 0., 6.);
        let mut y = change
            .pose(world.network(), 0., speed, true)
            .unwrap()
            .position
            .y;
        let start = y;
        let (mut v, mut a, mut yaw) = (0., 0., 0.);
        let (mut peak_v, mut peak_a, mut peak_jerk, mut peak_yaw_rate) =
            (0_f64, 0_f64, 0_f64, 0_f64);
        for i in 1..=((timing.horizon() / dt).ceil() as usize + 2) {
            let t = i as f64 * dt;
            let pose = change
                .at(motion, t, speed * t)
                .pose(world.network(), speed * t, speed, true)
                .unwrap();
            let next_v = (pose.position.y - y) / dt;
            let next_a = (next_v - v) / dt;
            peak_v = peak_v.max(next_v.abs());
            peak_a = peak_a.max(next_a.abs());
            peak_jerk = peak_jerk.max((next_a - a).abs() / dt);
            peak_yaw_rate = peak_yaw_rate.max((pose.yaw - yaw).abs() / dt);
            (y, v, a, yaw) = (pose.position.y, next_v, next_a, pose.yaw);
        }
        eprintln!(
            "speed={speed} m/s change={:.2} s peak lateral v={peak_v:.2} a={peak_a:.2} jerk={peak_jerk:.2} yaw rate={peak_yaw_rate:.2}",
            timing.duration
        );
        assert!((y - start - 3.5).abs() < 1e-8 && yaw.abs() < 1e-8);
        assert!(
            peak_v < last_v && peak_v < 2.1 && peak_a < 2. && peak_jerk < 6. && peak_yaw_rate < 0.4
        );
        last_v = peak_v;
    }
}

#[test]
fn merge_gap_extends_across_short_links_but_does_not_guess_a_fork() {
    let (w, source) = crate::simulation::two_lane_test_world();
    let mut net = w.network().clone();
    let mut vehicle = w.vehicles()[0].clone();
    vehicle.lane_index = source;
    vehicle.speed = 12.;
    let target = net.driving_lanes[source].left_adjacent_lane.unwrap();
    // Two upstream feeders, then a short deceleration section before a fork.
    let first = net.driving_lanes.len();
    for i in first..first + 5 {
        let mut link = net.driving_lanes[target].clone();
        link.index = i;
        link.length = if i < first + 2 { 80. } else { 6. };
        link.successors.clear();
        link.predecessors.clear();
        net.driving_lanes.push(link);
    }
    net.driving_lanes[target].predecessors = vec![first, first + 1];
    net.driving_lanes[target].successors = vec![first + 2];
    net.driving_lanes[first + 2].successors = vec![first + 3, first + 4];
    let mut frame = crate::simulation::native::Frame::default();
    frame.lane_views.push(LaneView {
        lane: target,
        rear: -45.,
        front: 80.,
    });
    let mut occupants = vec![vec![]; net.driving_lanes.len()];
    occupants[first] = vec![(41, 75., 28.)];
    occupants[first + 1] = vec![(42, 66., 24.)];
    occupants[first + 3] = vec![(51, 1., 0.)];
    let projected = |network: &RoadNetwork| {
        Neighbors::target_gap(
            &network.driving_lanes[target],
            network,
            &occupants,
            &vehicle,
            65.,
            Some(&frame),
            4.,
        )
    };
    let gap = projected(&net);
    // A 70 m rear gap is relevant when the follower is closing at 16 m/s.
    assert_eq!(gap.behind, Some((41, -5., 28.)));
    assert!(gap.ahead.is_none());
    net.driving_lanes[first + 2].successors.truncate(1);
    assert_eq!(projected(&net).ahead, Some((51, 87., 0.)));
    assert_eq!(
        net.preview_successor(&net.driving_lanes[first + 2], None, Some(first + 4)),
        None
    );
}
