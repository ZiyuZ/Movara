use movara_core::{
    OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficModelPreset, Vec3, parse_xodr,
};

fn world(length: f64, merge: bool, head_start: f64) -> OpenWorldTraffic {
    marked_world(length, merge, head_start, "")
}

fn marked_world(length: f64, merge: bool, head_start: f64, marking: &str) -> OpenWorldTraffic {
    sectioned_world(length, merge, head_start, marking, 0.)
}

fn sectioned_world(
    length: f64,
    merge: bool,
    head_start: f64,
    marking: &str,
    tail: f64,
) -> OpenWorldTraffic {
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
    let total = if merge { length + 600.0 } else { length };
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
    let mut net = RoadNetwork::from_opendrive(&road, 2.5).unwrap();
    let right = net
        .driving_lanes
        .iter()
        .find(|l| l.key.lane_id == -2)
        .unwrap()
        .index;
    let left = net.driving_lanes[right].left_adjacent_lane.unwrap();
    assert_eq!(net.driving_lanes[right].successors.is_empty(), tail == 0.);
    assert_eq!(!net.driving_lanes[left].successors.is_empty(), merge);
    net.entry_lanes = vec![if merge { right } else { left }];
    let pair = head_start > 0.0;
    if pair {
        net.entry_lanes.insert(0, left);
    }
    let cfg = TrafficFlowConfig {
        traffic_model: TrafficModelPreset::Krauss,
        cruise_speed_mps: 10.0,
        min_spawn_clearance_m: 30.0,
        target_vehicle_count: if pair { 2 } else { 1 },
        target_cyclist_count: Some(0),
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut traffic = OpenWorldTraffic::new_at_cruise(net, cfg, 1).unwrap();
    let mut p = cfg.traffic_model.default_params();
    p.dawdle = 0.0;
    traffic.set_traffic_params(p).unwrap();
    if pair {
        assert_eq!(traffic.vehicles()[0].lane_index, right);
        let pose = traffic
            .network()
            .sample_lane_pose(right, 15.0 + head_start)
            .unwrap();
        traffic.set_ego_external_physics(true).unwrap();
        traffic
            .sync_ego_pose(pose, Vec3::new(10.0, 0.0, 0.0))
            .unwrap();
        traffic.set_ego_external_physics(false).unwrap();
    }
    traffic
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
