use movara_core::{RoadNetwork, TrafficModelPreset, Vec3, World, WorldConfig, parse_xodr};

fn world(length: f64, merge: bool, head_start: f64) -> World {
    marked_world(length, merge, head_start, "")
}

fn marked_world(length: f64, merge: bool, head_start: f64, marking: &str) -> World {
    sectioned_world(length, merge, head_start, marking, 0.)
}

fn sectioned_world(length: f64, merge: bool, head_start: f64, marking: &str, tail: f64) -> World {
    let (mut net, right, left) = lanes(length, merge, marking, tail);
    net.entry_lanes = vec![if merge { right } else { left }];
    let pair = head_start > 0.0;
    if pair {
        net.entry_lanes.insert(0, left);
    }
    let mut traffic = free_flow(net, if pair { 2 } else { 1 });
    if pair {
        assert_eq!(traffic.vehicles()[0].lane_index, right);
        place_ego(&mut traffic, right, 15. + head_start);
    }
    traffic
}

fn place_ego(traffic: &mut World, lane: usize, station: f64) {
    let pose = traffic.network().sample_lane_pose(lane, station).unwrap();
    traffic
        .set_ego_control_mode(
            traffic.ego_entity_id().unwrap(),
            movara_core::ControlMode::ExternalPhysics,
        )
        .unwrap();
    traffic
        .sync_ego_pose(pose, Vec3::new(10.0, 0.0, 0.0))
        .unwrap();
    traffic
        .set_ego_control_mode(
            traffic.ego_entity_id().unwrap(),
            movara_core::ControlMode::CoreRuleCruise,
        )
        .unwrap();
}

fn free_flow(net: RoadNetwork, target_vehicle_count: usize) -> World {
    let cfg = WorldConfig {
        traffic_model: TrafficModelPreset::Krauss,
        cruise_speed_mps: 10.0,
        min_spawn_clearance_m: 30.0,
        target_vehicle_count,
        target_cyclist_count: Some(0),
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut traffic = World::new_at_cruise(net, cfg, 1).unwrap();
    let mut p = cfg.traffic_model.default_params();
    p.dawdle = 0.0;
    traffic.set_traffic_params(p).unwrap();
    traffic
}

fn lanes(length: f64, merge: bool, marking: &str, tail: f64) -> (RoadNetwork, usize, usize) {
    lane_layout(length, merge, marking, tail, 600.)
}

fn lane_layout(
    length: f64,
    merge: bool,
    marking: &str,
    tail: f64,
    downstream: f64,
) -> (RoadNetwork, usize, usize) {
    let continuation = if merge {
        format!(
            r#"<laneSection s="{length}"><right><lane id="-1" type="driving">
        <link><predecessor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        <speed sOffset="0" max="10" unit="m/s"/></lane></right></laneSection>"#
        )
    } else {
        String::new()
    };
    let link = if merge {
        r#"<link><successor id="-1"/></link>"#
    } else {
        ""
    };
    let total = if merge { length + downstream } else { length };
    let split = if tail > 0. {
        format!(
            r#"<laneSection s="{}"><right>
            <lane id="-1" type="driving"><link><predecessor id="-1"/><successor id="-1"/></link>
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="10" unit="m/s"/></lane>
            <lane id="-2" type="driving"><link><predecessor id="-2"/></link>
            <width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="10" unit="m/s"/></lane>
            </right></laneSection>"#,
            length - tail
        )
    } else {
        String::new()
    };
    let outer = if tail > 0. {
        r#"<link><successor id="-2"/></link>"#
    } else {
        ""
    };
    let road = parse_xodr(&format!(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="{total}" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="{total}"><line/></geometry></planView>
        <lanes><laneSection s="0"><right>
        <lane id="-1" type="driving">{link}{marking}
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="10" unit="m/s"/></lane>
        <lane id="-2" type="driving">{outer}
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="10" unit="m/s"/></lane>
        </right></laneSection>{split}{continuation}</lanes></road></OpenDRIVE>"#)).unwrap();
    let net = RoadNetwork::from_xodr(&road, 2.5).unwrap();
    let right = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == -2)
        .unwrap()
        .index;
    let left = net.driving_lanes[right].left_adjacent_lane.unwrap();
    assert_eq!(net.driving_lanes[right].successors.is_empty(), tail == 0.);
    assert_eq!(!net.driving_lanes[left].successors.is_empty(), merge);
    (net, right, left)
}

fn parallel_world(length: f64) -> (World, usize, usize) {
    let (mut net, right, left) = lanes(length, true, "", 0.);
    // Seed the two approaches at 15 m and place the third car 30 m ahead.
    net.entry_lanes = net.driving_lanes[left].successors.clone();
    let mut world = free_flow(net, 3);
    place_ego(&mut world, left, 45.);
    let ego = world
        .vehicles()
        .iter()
        .position(|v| v.lane_index == right)
        .unwrap();
    (world, ego, 3 - ego)
}

#[test]
fn merge_order_depends_on_body_overlap_and_mainline_cooperation() {
    for (data, parallel, count) in [
        (include_str!("sumo/parallel_merges.csv"), true, 4),
        (include_str!("sumo/offset_merges.csv"), false, 10),
    ] {
        assert_eq!(data.lines().skip(1).count(), count);
        for row in data.lines().skip(1) {
            let cols: Vec<_> = row.split(',').collect();
            let num = |i: usize| cols[i].parse::<f64>().unwrap();
            let dt = num(1);
            let (mut traffic, ego, rear) = if parallel {
                parallel_world(num(0))
            } else {
                (world(120., true, num(0)), 0, 1)
            };
            let source = traffic.vehicles()[ego].lane_index;
            let target = traffic.network().driving_lanes[source]
                .left_adjacent_lane
                .unwrap();
            let exit = traffic.network().driving_lanes[target].successors[0];
            let mut minimum = [10.0_f64; 3];
            let mut request = None;
            for tick in 1..=(20. / dt).round() as u32 {
                traffic.step(dt).unwrap();
                assert_eq!(
                    traffic.total_despawned(),
                    0,
                    "missed merge on {row} at tick {tick}"
                );
                let cars = traffic.vehicles();
                if let Some(change) = cars[ego].lane_change {
                    assert_eq!(change.target_lane, target);
                    assert!((cars[rear].pose.position.x - cars[ego].pose.position.x).abs() > 4.4);
                    request.get_or_insert((f64::from(tick) * dt, cars[ego].s_along_lane));
                }
                for (i, car) in cars.iter().enumerate() {
                    minimum[i] = minimum[i].min(car.speed);
                    let step = car.longitudinal_step.unwrap();
                    assert!(
                        !step.travel_limited && !step.swept_clipped,
                        "{row} {tick} {step:?}"
                    );
                }
            }
            let (time, station) = request.unwrap();
            let cars = traffic.vehicles();
            assert!(cars.iter().all(|car| car.lane_index == exit));
            let mut order = vec![(ego, "ego"), (rear, "rear")];
            if parallel {
                order.push((0, "front"));
                assert!((minimum[0] - num(6)).abs() <= 0.5);
            }
            order.sort_by(|a, b| cars[b.0].s_along_lane.total_cmp(&cars[a.0].s_along_lane));
            let actual = order.iter().map(|v| v.1).collect::<Vec<_>>().join(">");
            println!(
                "{row} observed {time} {station} min {} {} {actual}",
                minimum[ego], minimum[rear]
            );
            assert_eq!(&actual, cols.last().unwrap());
            assert!((time - num(2)).abs() <= 1. && (station - num(3)).abs() <= 10.);
            let keeps_speed = if actual.ends_with("ego") { rear } else { ego };
            assert!(minimum[keeps_speed] >= 9.5);
            assert!((minimum[ego] - num(4)).abs() <= 2. && (minimum[rear] - num(5)).abs() <= 2.);
        }
    }
}

#[test]
fn lc2013_requests_and_merge_cooperation() {
    check_requests(include_str!("sumo/lane_changes.csv"), false);
}

#[test]
fn strategic_merge_before_a_short_final_section() {
    check_requests(include_str!("sumo/split_merges.csv"), true);
}

fn check_requests(data: &str, split: bool) {
    let mut count = 0;
    let mut exact = 0;
    for row in data.lines().skip(1) {
        let cols: Vec<_> = row.split(',').collect();
        let num = |i: usize| cols[i].parse::<f64>().unwrap();
        let merge = split || cols[1] == "merge";
        let dt = num(2);
        let tail = if split { num(1) } else { 0. };
        let mut traffic = sectioned_world(num(0), merge, num(3), "", tail);
        let mut request = None;
        let mut minimum = 10.0_f64;
        let mut previous = 10.0;
        let source = traffic.vehicles()[0].lane_index;
        let target = if merge {
            traffic.network().driving_lanes[source].left_adjacent_lane
        } else {
            traffic.network().driving_lanes[source].right_adjacent_lane
        }
        .unwrap();
        for step in 1..=(14.0 / dt).round() as usize {
            let ready = if num(3) > 0.0 {
                let rear = &traffic.vehicles()[1];
                let car = &traffic.vehicles()[0];
                let model = TrafficModelPreset::Krauss;
                let driver = model.sumo_driver(model.default_params(), 1.0).unwrap();
                let gap = car.pose.position.x - rear.pose.position.x - 4.4;
                gap >= driver.secure_gap(rear.speed, car.speed, 4.5)
            } else {
                true
            };
            traffic.step(dt).unwrap();
            assert_eq!(
                traffic.total_despawned(),
                0,
                "lost a vehicle in {row} at step {step}"
            );
            let car = &traffic.vehicles()[0];
            if let Some(change) = car.lane_change {
                assert!(request.is_some() || ready);
                assert_eq!(change.target_lane, target);
                request.get_or_insert((step as f64 * dt, car.s_along_lane));
            }
            for agent in traffic.vehicles() {
                let m = agent.longitudinal_step.unwrap();
                assert!(!m.swept_clipped && !m.travel_limited, "{row} {step} {m:?}");
            }
            if num(3) > 0.0 {
                let rear = &traffic.vehicles()[1];
                minimum = minimum.min(rear.speed);
                assert!(previous - rear.speed <= 4.5 * dt + 1e-8);
                previous = rear.speed;
                assert!(car.pose.position.x - rear.pose.position.x >= num(3) - 1e-6);
            }
        }
        let (time, station) = request.unwrap_or_else(|| panic!("{row}"));
        println!("{row} observed {time} {station} {minimum}");
        assert_eq!(traffic.total_despawned(), 0);
        assert_ne!(traffic.vehicles()[0].lane_index, source);
        let delay = time - num(5);
        let ds = (station - num(6)).abs();
        let dv = (minimum - num(7)).abs();
        if split {
            assert_eq!(cols[4], "strategic|urgent");
            assert!(delay.abs() <= 1.0 && ds <= 10. && dv <= 1., "{row}");
            assert!(traffic.vehicles()[0].lane_change.is_none());
            assert_eq!(
                traffic.network().driving_lanes[traffic.vehicles()[0].lane_index]
                    .key
                    .lane_id,
                -1
            );
        } else if delay.abs() < 1e-8 && ds < 1e-8 && dv < 1e-8 {
            exact += 1;
        } else {
            // A blocked merge can wait for the unmodified secure gap.
            assert!(merge && num(3) > 0.0);
            assert!((0.0..=0.300001).contains(&delay) && ds <= 3.00001 && dv < 0.61);
        }
        count += 1;
    }
    if split {
        assert_eq!(count, 8);
    } else {
        assert_eq!(count, 12);
        assert!(exact >= 11);
    }
}

#[test]
fn right_lane_too_short_to_return() {
    let mut traffic = world(200.0, false, 0.0);
    for _ in 0..120 {
        traffic.step(0.1).unwrap();
        assert!(traffic.vehicles()[0].lane_change.is_none());
    }
}

#[test]
fn merge_cooperation_checks_the_joining_drivers_direction() {
    for (permission, allowed) in [("increase", true), ("decrease", false), ("none", false)] {
        let mark =
            format!(r#"<roadMark sOffset="0" type="broken solid" laneChange="{permission}"/>"#);
        let mut traffic = marked_world(120., true, 12., &mark);
        let mut requested = false;
        let mut yielded = false;
        for _ in 0..20 {
            traffic.step(0.1).unwrap();
            requested |= traffic.vehicles()[0].lane_change.is_some();
            yielded |= traffic.vehicles()[1].speed < 9.99;
        }
        assert_eq!(requested, allowed, "{permission}");
        assert_eq!(yielded, allowed, "{permission}");
    }
}

#[test]
fn a_downstream_lane_drop_does_not_override_local_permissions() {
    let mark = r#"<roadMark sOffset="0" type="solid" laneChange="none"/>"#;
    let mut traffic = sectioned_world(120., true, 12., mark, 20.);
    for _ in 0..50 {
        traffic.step(0.1).unwrap();
        assert!(traffic.vehicles()[0].lane_change.is_none());
        assert!(traffic.vehicles()[1].speed > 9.99);
    }
}

#[test]
fn keep_right_waits_for_a_continuous_permitted_window() {
    let marks = r#"<roadMark sOffset="0" type="broken" laneChange="both"/>
        <roadMark sOffset="83" type="solid" laneChange="none"/>
        <roadMark sOffset="90" type="broken" laneChange="both"/>"#;
    let mut traffic = marked_world(1200., false, 0., marks);
    for _ in 0..180 {
        let before = traffic.vehicles()[0].s_along_lane;
        traffic.step(0.1).unwrap();
        if traffic.vehicles()[0].lane_change.is_some() {
            assert!(
                before >= 90.,
                "initiated across a restricted segment at {before}"
            );
            return;
        }
    }
    panic!("did not reconsider the right lane after the restriction");
}

#[test]
fn response_to_an_adjacent_vehicle_cutting_in_and_braking() {
    use movara_core::{
        Command, EventAction, LaneSide, ScenarioEvent, TargetFilter, TargetResolution, TargetRole,
        TargetSelector, Trigger, TriggerEdge,
    };
    let rows = include_str!("sumo/cut_in.csv");
    let mut cases = std::collections::BTreeSet::new();
    for row in rows.lines().skip(1) {
        let fields: Vec<_> = row.split(',').collect();
        let model = match fields[0] {
            "Krauss" => TrafficModelPreset::Krauss,
            "IDM" => TrafficModelPreset::IdmStandard,
            _ => panic!(),
        };
        let value = |i: usize| fields[i].parse::<f64>().unwrap();
        let spacing = value(1);
        let brake = value(2);
        let mark = r#"<roadMark sOffset="0" type="broken solid" laneChange="decrease"/>"#;
        let (mut net, right, left) = lanes(500., false, mark, 0.);
        net.entry_lanes = vec![left, right];
        let cfg = WorldConfig {
            traffic_model: model,
            cruise_speed_mps: 10.,
            target_vehicle_count: 2,
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            min_spawn_clearance_m: 2. * (15. + spacing),
            ..Default::default()
        };
        let mut traffic = World::new_at_cruise(net, cfg, 1).unwrap();
        let mut params = model.default_params();
        params.dawdle = 0.;
        traffic.set_traffic_params(params).unwrap();
        place_ego(&mut traffic, right, 15.);
        assert_eq!(traffic.vehicles()[1].lane_index, left);
        let event = ScenarioEvent {
            id: "merge".to_owned(),
            trigger: Trigger::AtTime { time_s: 0. },
            edge: TriggerEdge::Rising,
            max_fires: Some(1),
            cooldown_s: 0.,
            target: TargetSelector {
                role: TargetRole::AdjacentVehicle {
                    side: LaneSide::Left,
                },
                filter: TargetFilter::default(),
                resolution: TargetResolution::ExistingOnly,
            },
            action: EventAction::CutIn {
                side: LaneSide::Left,
                target_speed_mps: None,
                post_brake_mps2: Some(brake),
            },
        };
        traffic
            .submit_scenario_command(Command::RegisterScenarioEvents {
                events: vec![event],
            })
            .unwrap();
        let mut first = None;
        let mut before = 0.;
        let mut peak = 0.0_f64;
        let mut least = spacing - cfg.vehicle_length;
        let mut v = 10.;
        for tick in 1..=23 + (100. / brake).round() as i32 {
            traffic.step(0.1).unwrap();
            let lead = &traffic.vehicles()[1];
            let follow = &traffic.vehicles()[0];
            assert_eq!(lead.lane_change.is_some(), tick < 23);
            assert_eq!(lead.lane_index, if tick < 23 { left } else { right });
            let speed = 10. - f64::from((tick - 23).max(0)) * 0.1 * brake;
            // IDM also reacts to the end of the lane during the lateral move.
            assert!(
                (speed - lead.speed).abs() < 0.1,
                "{row} {tick}: {}",
                lead.speed
            );
            let step = follow.longitudinal_step.unwrap();
            assert_eq!(step.leader_id, Some(lead.id));
            assert!(
                !step.travel_limited && !step.swept_clipped,
                "{row} {tick} {step:?}"
            );
            let decel = (v - follow.speed) / 0.1;
            if decel >= 0.5 {
                first.get_or_insert(tick);
            }
            peak = peak.max(decel);
            least = least.min(lead.s_along_lane - follow.s_along_lane - cfg.vehicle_length);
            v = follow.speed;
            if tick == 23 {
                before = v;
            }
        }
        let response = f64::from(first.unwrap());
        println!("{row} observed {response} {before:.3} {peak:.3} {least:.3} {v:.3}");
        assert!(least > 0.);
        assert!((response - value(3)).abs() <= 2.);
        assert!((before - value(4)).abs() <= 1. && (v - value(7)).abs() <= 1.);
        assert!((peak - value(5)).abs() <= 1. && (least - value(6)).abs() <= 1.);
        assert_eq!(traffic.vehicles()[1].speed, 0.);
        assert!(cases.insert((fields[0], fields[1], fields[2])));
    }
    assert_eq!(cases.len(), 8);
}

#[test]
fn open_boundaries_and_forbidden_merges_do_not_trap_vehicles() {
    let solid = r#"<roadMark sOffset="0" type="solid" laneChange="none"/>"#;
    for (merge, marking) in [(false, ""), (true, solid)] {
        let (net, right, _) = lanes(80., merge, marking, 0.);
        let mut w = free_flow(net, 0);
        assert!(w.try_enter_vehicle(usize::MAX).is_err());
        let id = w.try_enter_vehicle(right).unwrap().unwrap();
        assert_eq!(w.try_enter_vehicle(right).unwrap(), None);
        for _ in 0..100 {
            w.step(0.1).unwrap();
            assert!(w.vehicles().iter().all(|v| v.lane_index == right));
        }
        assert_eq!(w.total_despawned(), 1);
        assert_eq!(w.try_enter_vehicle(right).unwrap(), Some(id + 1));
    }
}

#[test]
fn fixed_demand_lane_drop() {
    use std::collections::{BTreeMap, BTreeSet, VecDeque};
    let mut groups = BTreeMap::new();
    for row in include_str!("sumo/merge_flow.csv").lines().skip(1) {
        let cols: Vec<usize> = row.split(',').map(|v| v.parse().unwrap()).collect();
        let [length, period, offset, due, lane, entered, passed, finished]: [usize; 8] =
            cols.try_into().unwrap();
        assert!(due <= entered && entered < passed && passed < finished);
        groups
            .entry((length, period, offset))
            .or_insert_with(Vec::new)
            .push([due, lane, entered, passed, finished]);
    }
    assert_eq!(groups.len(), 28);
    for length in [80, 120] {
        for period in [20, 25, 35] {
            assert!(groups.contains_key(&(length, period, 10)));
        }
    }
    let mut high_load = 0;
    let (mut count_error, mut finish_error, mut wait_error) = (0, 0, 0);
    for ((length, period, offset), trips) in groups {
        assert!(period > 0 && offset < period);
        let (net, right, left) = lane_layout(length as f64, true, "", 0., 120.);
        let exit = net.driving_lanes[left].successors[0];
        let cfg = WorldConfig {
            traffic_model: TrafficModelPreset::Krauss,
            cruise_speed_mps: 10.,
            min_spawn_clearance_m: 4.4 + 2.5, // SUMO length + minGap
            target_vehicle_count: 0,
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            ..Default::default()
        };
        let mut w = World::new(net, cfg, 42).unwrap();
        let mut p = cfg.traffic_model.default_params();
        p.dawdle = 0.;
        w.set_traffic_params(p).unwrap();
        assert!(w.try_enter_vehicle(exit).is_err());

        // Each approach retries its own head of queue. Never inject at
        // SUMO's actual admission time, which would hide upstream delay.
        let mut queues = [VecDeque::new(), VecDeque::new()];
        let mut reference_wait = [0; 2];
        for &[due, lane, entered, _, _] in &trips {
            queues[lane].push_back(due);
            reference_wait[lane] = reference_wait[lane].max(entered - due);
        }
        assert!(queues[1].iter().copied().eq((0..900).step_by(period)));
        assert!(
            queues[0]
                .iter()
                .copied()
                .eq((offset..900).step_by(2 * period))
        );
        let mut merging = BTreeSet::new();
        let mut mainline = BTreeSet::new();
        let mut passed = BTreeMap::new();
        let mut finish = 0;
        let mut wait = [0; 2];
        for tick in 0..1800 {
            for (i, lane) in [(1, left), (0, right)] {
                if let Some(&due) = queues[i].front()
                    && due <= tick
                    && let Some(id) = w.try_enter_vehicle(lane).unwrap()
                {
                    if lane == right {
                        merging.insert(id);
                    }
                    queues[i].pop_front();
                    wait[i] = wait[i].max(tick - due);
                }
            }
            w.step(0.1).unwrap();
            for car in w.vehicles() {
                if car.lane_index == left {
                    mainline.insert(car.id);
                } else if car.lane_index == exit {
                    assert!(mainline.contains(&car.id));
                    passed.entry(car.id).or_insert(tick + 1);
                }
                let step = car.longitudinal_step.unwrap();
                assert!(!step.swept_clipped && !step.travel_limited);
            }
            assert!(w.total_despawned() <= passed.len() as u64);
            if w.total_despawned() == trips.len() as u64 {
                finish = tick + 1;
                break;
            }
        }
        assert!(queues.iter().all(VecDeque::is_empty));
        assert_eq!(passed.len(), trips.len());
        assert!(finish > 0 && w.vehicles().is_empty());
        let count = passed.values().filter(|&&t| t <= 900).count();
        let expected = trips.iter().filter(|t| t[3] <= 900).count();
        let last = trips.iter().map(|t| t[4]).max().unwrap();
        // A shift of one place in the downstream order means a different gap.
        let positions = |mut crossings: Vec<(usize, bool)>| {
            crossings.sort_unstable();
            crossings
                .into_iter()
                .enumerate()
                .filter_map(|(rank, (_, merged))| merged.then_some(rank))
                .collect::<Vec<_>>()
        };
        let actual = positions(
            passed
                .iter()
                .map(|(id, &t)| (t, merging.contains(id)))
                .collect(),
        );
        let reference = positions(trips.iter().map(|t| (t[3], t[1] == 0)).collect());
        assert_eq!(actual.len(), reference.len());
        let shift = actual
            .iter()
            .zip(reference)
            .map(|(a, b)| a.abs_diff(b))
            .max()
            .unwrap();
        println!(
            "FLOW {length}m headway={period}ds offset={offset}ds: max shift={shift}, Q90={count}/{expected}, last={finish}/{last}ds, max wait [right,left]={wait:?}/{reference_wait:?}ds"
        );
        if period < 25 {
            // Report upstream queueing separately from downstream throughput.
            assert!(wait[1] > wait[0] && reference_wait[1] > reference_wait[0]);
            assert_eq!((wait[0], reference_wait[0]), (0, 0));
            let base_case = matches!((length, period, offset), (80 | 120, 20, 10));
            let shift_limit = if base_case { 5 } else { 6 };
            assert!(
                shift <= shift_limit,
                "merge order drifted by {shift} places"
            );
            assert!(count.abs_diff(expected) <= 2 && 20 * count.abs_diff(expected) <= expected);
            assert!(finish.abs_diff(last) <= 50 && 20 * finish.abs_diff(last) <= last);
            assert!(wait[1].abs_diff(reference_wait[1]) <= 100);
            high_load += 1;
            count_error += count.abs_diff(expected);
            finish_error += finish.abs_diff(last);
            wait_error += wait[1].abs_diff(reference_wait[1]);
        } else {
            assert!(shift <= 1);
            assert_eq!(wait, [0; 2]);
            assert_eq!(wait, reference_wait);
            assert!(count.abs_diff(expected) <= 1);
            assert!(finish.abs_diff(last) <= 10);
        }
    }
    assert_eq!(high_load, 24);
    // Equal weight per demand scenario. Times are in deciseconds.
    println!(
        "High load MAE: Q90={:.2}, finish={:.2}s, max wait={:.2}s",
        count_error as f64 / high_load as f64,
        finish_error as f64 / (10 * high_load) as f64,
        wait_error as f64 / (10 * high_load) as f64
    );
    assert!(count_error <= high_load);
    assert!(finish_error <= 15 * high_load);
    assert!(wait_error <= 60 * high_load);
}
