//! Closed-loop replay. Only initial positions and speeds are taken from SUMO.
use movara_core::simulation::models::sumo::{Integration, Leader};
use movara_core::{
    RoadNetwork, SignalColor, SignalGroup, TrafficModelPreset, World, WorldConfig, parse_xodr,
};

#[test]
fn follows_sumo_1_24_0_leader_through_braking_and_stop() {
    let mut runs = 0;
    let (mut x, mut v, mut ahead, mut w) = (0., 0., 0., 0.);
    let mut maxima = [0.0_f64; 2];
    let mut samples = 0;
    let mut p = TrafficModelPreset::Krauss.default_params();
    p.comfort_decel = 6.0;
    p.max_accel = 2.0;
    let front = TrafficModelPreset::Krauss.sumo_driver(p, 1.0).unwrap();
    for row in include_str!("sumo/longitudinal.csv").lines().skip(1) {
        let mut cells = row.split(',');
        let model = match cells.next().unwrap() {
            "Krauss" => TrafficModelPreset::Krauss,
            "IDM" => TrafficModelPreset::IdmStandard,
            other => panic!("unexpected model {other}"),
        };
        let method = match cells.next().unwrap() {
            "ballistic" => Integration::Ballistic,
            "euler" => Integration::SemiImplicitEuler,
            other => panic!("unexpected method {other}"),
        };
        let mut value = || cells.next().unwrap().parse::<f64>().unwrap();
        let (dt, t, front_x, front_v, expected_x, expected_v) =
            (value(), value(), value(), value(), value(), value());
        if t == 0.0 {
            (x, v) = (expected_x, expected_v);
            (ahead, w) = (front_x, front_v);
            runs += 1;
            maxima = [0.0; 2];
        } else {
            let stop = front.stop(method, w, 10.0, 105.0 - ahead, dt);
            let leader = Leader {
                gap: ahead - x - 4.4,
                speed: w,
                apparent_decel: 6.0,
            };
            let driver = model.sumo_driver(model.default_params(), 1.0).unwrap();
            let next = driver.follow(method, v, 13.0, Some(leader), dt);
            ahead += stop.travel;
            w = stop.speed;
            v = next.speed;
            x += next.travel;
            maxima[0] = maxima[0]
                .max((x - expected_x).abs())
                .max((ahead - front_x).abs());
            maxima[1] = maxima[1]
                .max((v - expected_v).abs())
                .max((w - front_v).abs());
            samples += 1;
            assert!(maxima[0] < 1e-8 && maxima[1] < 1e-8, "{row}: {x} {v}");
            assert!(ahead - x >= 4.4, "{row}: overlap");
            if t == 12.0 {
                println!("{model:?} {method:?} {dt} {maxima:?}");
            }
        }
    }
    assert_eq!(runs, 8);
    assert_eq!(samples, 576);
}

#[test]
fn red_light_approach_against_native_scheduled_stop() {
    // The reference uses front-bumper stations, offset 25 m from our centres.
    // The centre stops at 80 m, the bumper at 82.2 m, 1.5 m before the lane end.
    let road = parse_xodr(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="83.7" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="83.7"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes>
        <signals><signal id="1" dynamic="yes" s="82.2" t="0" zOffset="0" orientation="+" type="1000001"/></signals>
        </road></OpenDRIVE>"#).unwrap();
    for (name, model) in [
        ("Krauss", TrafficModelPreset::Krauss),
        ("IDM", TrafficModelPreset::IdmStandard),
    ] {
        let cfg = WorldConfig {
            traffic_model: model,
            cruise_speed_mps: 10.0,
            min_spawn_clearance_m: 30.0,
            target_vehicle_count: 2,
            target_cyclist_count: Some(0),
            heterogeneity: 0.0,
            ..Default::default()
        };
        let mut world =
            World::new_at_cruise(RoadNetwork::from_xodr(&road, 2.5).unwrap(), cfg, 42).unwrap();
        world.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
        let mut p = model.default_params();
        p.dawdle = 0.0;
        world.set_traffic_params(p).unwrap();
        let mut dx = 0.0_f64;
        let mut dv = 0.0_f64;
        let mut count = 0;
        for row in include_str!("sumo/road.csv")
            .lines()
            .filter(|r| r.starts_with(name))
        {
            let mut cells = row.split(',').skip(2).map(|v| v.parse::<f64>().unwrap());
            let dt = cells.next().unwrap();
            let time = cells.next().unwrap();
            if time > 0.0 {
                world.step(dt).unwrap();
            }
            assert_eq!(world.vehicles().len(), 2);
            assert!(
                world.vehicles()[1].s_along_lane - world.vehicles()[0].s_along_lane
                    >= cfg.vehicle_length + p.min_gap_m - 0.001
            );
            for car in world.vehicles().iter().rev() {
                let error_x = (car.s_along_lane + 25.0 - cells.next().unwrap()).abs();
                let error_v = (car.speed - cells.next().unwrap()).abs();
                if time > 0.0 {
                    let detail = car.longitudinal_step.unwrap();
                    assert!(
                        !detail.swept_clipped && !detail.travel_limited,
                        "{name} {time} {detail:?}"
                    );
                }
                dx = dx.max(error_x);
                dv = dv.max(error_v);
            }
            count += 1;
        }
        assert_eq!(count, 121);
        assert!(dx < 1e-8 && dv < 1e-8, "{name} {dx} {dv}");
        println!("{name} road {dx} {dv}");
    }
}

#[test]
fn stronger_leader_brakes_raise_lane_change_gap_and_reduce_krauss_speed() {
    let model = TrafficModelPreset::Krauss;
    let driver = model.sumo_driver(model.default_params(), 1.0).unwrap();
    let next = |apparent_decel| {
        driver
            .follow(
                Integration::Ballistic,
                11.0,
                13.0,
                Some(Leader {
                    gap: 15.0,
                    speed: 11.0,
                    apparent_decel,
                }),
                0.1,
            )
            .speed
    };
    assert_eq!(driver.secure_gap(11.0, 11.0, 4.5), 13.5);
    assert!(driver.secure_gap(11.0, 11.0, 7.0) > 15.0);
    assert!(next(7.0) < 11.0 && next(4.5) > 11.0);
    assert_eq!(next(3.0), next(4.5));
}

#[test]
fn zero_speed_successor_does_not_trap_through_traffic() {
    let road = parse_xodr(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
      <road id="1" length="30" junction="-1">
        <link><successor elementType="road" elementId="2" contactPoint="start"/></link>
        <planView><geometry s="0" x="0" y="0" hdg="0" length="30"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving"><link><successor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes>
      </road>
      <road id="2" length="30" junction="-1">
        <link><predecessor elementType="road" elementId="1" contactPoint="end"/></link>
        <planView><geometry s="0" x="30" y="0" hdg="0" length="30"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving"><link><predecessor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/><speed sOffset="0" max="0" unit="m/s"/></lane></right></laneSection></lanes>
      </road></OpenDRIVE>"#).unwrap();
    let net = RoadNetwork::from_xodr(&road, 2.5).unwrap();
    assert_eq!(net.driving_lanes[0].successors, vec![1]);
    let config = WorldConfig {
        target_vehicle_count: 1,
        target_cyclist_count: Some(0),
        heterogeneity: 0.0,
        ..Default::default()
    };
    let mut traffic = World::new(net, config, 42).unwrap();
    for _ in 0..100 {
        traffic.step(0.1).unwrap();
        assert!(traffic.vehicles().iter().all(|car| car.lane_index == 0));
    }
    assert!(traffic.total_despawned() > 0);
}

#[test]
fn six_vehicle_green_discharge() {
    let road = parse_xodr(r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="200.5" junction="-1">
        <link><successor elementType="road" elementId="2" contactPoint="start"/></link>
        <planView><geometry s="0" x="0" y="0" hdg="0" length="200.5"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <link><successor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes>
        <signals><signal id="1" dynamic="yes" s="199" t="0" zOffset="0" orientation="+" type="1000001"/></signals>
        </road>
        <road id="2" length="1000" junction="-1">
        <link><predecessor elementType="road" elementId="1" contactPoint="end"/></link>
        <planView><geometry s="0" x="200.5" y="0" hdg="0" length="1000"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <link><predecessor id="-1"/></link>
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes>
        </road></OpenDRIVE>"#).unwrap();
    let data: Vec<_> = include_str!("sumo/queue.csv").lines().skip(1).collect();
    assert_eq!(data.len(), 24);
    let mut errors = [0.0_f64; 3];
    for (rows, expected) in data.as_chunks::<6>().0.iter().zip([
        ("Krauss", 0.1),
        ("Krauss", 0.2),
        ("IDM", 0.1),
        ("IDM", 0.2),
    ]) {
        let mut cells = rows[0].split(',');
        let name = cells.next().unwrap();
        let dt: f64 = cells.next().unwrap().parse().unwrap();
        assert_eq!((name, dt), expected);
        let model = match name {
            "Krauss" => TrafficModelPreset::Krauss,
            "IDM" => TrafficModelPreset::IdmStandard,
            _ => panic!(),
        };
        // The open-world seeder also puts six cars on the long downstream
        // section. They clear the junction during red and cannot respawn.
        let cfg = WorldConfig {
            traffic_model: model,
            cruise_speed_mps: 10.,
            min_spawn_clearance_m: 30.,
            target_vehicle_count: 12,
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            ..Default::default()
        };
        let mut w =
            World::new_at_cruise(RoadNetwork::from_xodr(&road, 2.5).unwrap(), cfg, 42).unwrap();
        let mut p = model.default_params();
        p.dawdle = 0.;
        w.set_traffic_params(p).unwrap();
        w.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
        for _ in 0..(45. / dt).round() as u32 {
            w.step(dt).unwrap();
        }
        assert_eq!(w.total_despawned(), 0);
        println!(
            "Queue {name} dt={dt}s, reaction={:?} (None = driver style, Standard 0.4s, set queue_reaction_s=0 to disable extra wait), acceleration ramp enabled, start at 0.1m/s",
            cfg.queue_reaction_s
        );
        let mut starts = [None; 6];
        let mut pass = [None; 6];
        let mut queue: Vec<_> = w
            .vehicles()
            .iter()
            .filter(|v| v.lane_index == 0)
            .map(|v| {
                assert!(v.speed < 0.05);
                (v.id, v.s_along_lane + 0.5 * cfg.vehicle_length)
            })
            .collect();
        queue.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert_eq!(queue.len(), 6);
        w.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Green));
        for tick in 1..=(21. / dt).round() as u32 {
            w.step(dt).unwrap();
            let time = dt * f64::from(tick);
            for i in 0..6 {
                if pass[i].is_some() {
                    continue;
                }
                let car = w
                    .vehicles()
                    .iter()
                    .find(|car| car.id == queue[i].0)
                    .unwrap();
                let step = car.longitudinal_step.unwrap();
                assert!(!step.swept_clipped && !step.travel_limited);
                if car.speed >= 0.1 {
                    starts[i].get_or_insert(time);
                }
                if car.pose.position.x + 0.5 * cfg.vehicle_length >= 200. {
                    pass[i] = Some(time);
                }
            }
            if pass[5].is_some() {
                break;
            }
        }
        let mut last = 0.;
        let mut expected_last = 0.;
        for (i, row) in rows.iter().enumerate() {
            let fields: Vec<f64> = row.split(',').skip(1).map(|v| v.parse().unwrap()).collect();
            let start = starts[i].unwrap();
            let exit = pass[i].unwrap();
            println!("{row} observed {:.3} {start:.2} {exit:.2}", queue[i].1);
            assert_eq!((fields[0], fields[1]), (dt, i as f64));
            assert!(exit > last);
            assert!((fields[2] - queue[i].1).abs() < 0.5);
            errors[0] = errors[0].max((start - fields[3]).abs());
            errors[1] = errors[1].max((exit - fields[4]).abs());
            if i > 0 {
                assert!(start > starts[i - 1].unwrap());
                errors[2] = errors[2].max(((exit - last) - (fields[4] - expected_last)).abs());
            }
            last = exit;
            expected_last = fields[4];
        }
    }
    println!("Queue maximum errors (start, pass, headway) {errors:?}");
    assert!(
        errors[0] <= 1. && errors[1] <= 1. && errors[2] <= 0.5,
        "{errors:?}"
    );
}
