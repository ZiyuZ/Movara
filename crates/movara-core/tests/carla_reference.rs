use movara_core::carla_tm::{Controller, Speed};

// Captured by python/benchmarks/carla_tm_reference.py. Control received on
// frame n was computed from the previously reported state on frame n-1.
#[test]
fn replay_carla_1_0_pedals() {
    let mut controller = Controller::default();
    let mut speed = 0.0;
    let mut peak = 0.0_f64;
    let mut count = 0;
    for row in include_str!("carla/tm_1_0.csv").lines().skip(1) {
        let mut fields = row.split(',');
        let name = fields.next().unwrap();
        let numbers: Vec<f64> = fields.map(|v| v.parse().unwrap()).collect();
        let [tick, limit, observed, throttle, brake, _] = numbers[..] else {
            panic!()
        };
        if tick == 0.0 {
            controller = Controller::default();
        } else {
            let policy = match name {
                "brake" if tick > 80.0 => Speed::KilometersPerHour(0.0),
                "limit" | "brake" => Speed::Percentage(0.0),
                "slower" => Speed::Percentage(20.0),
                "fixed" => Speed::KilometersPerHour(18.0),
                _ => panic!(),
            };
            let c = controller.step(speed, policy.target(limit / 3.6), None, false, 0.05);
            peak = peak
                .max((f64::from(c.throttle) - throttle).abs())
                .max((f64::from(c.brake) - brake).abs());
            count += 1;
        }
        speed = observed;
    }
    eprintln!("{count} controls, max absolute pedal error {peak}");
    assert_eq!(count, 476);
    assert!(peak < 0.0001);
}

use movara_core::road_network::carla::Settings;
use movara_core::{
    OpenWorldTraffic, Pose3, RoadNetwork, TrafficFlowConfig, TrafficModelPreset, Vec3, parse_xodr,
};

fn straight(count: usize) -> OpenWorldTraffic {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="300" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="300"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes></road></OpenDRIVE>"#;
    let mut net = RoadNetwork::from_opendrive(&parse_xodr(xml).unwrap(), 2.0).unwrap();
    net.driving_lanes[0].speed_limit = 30.0 / 3.6;
    OpenWorldTraffic::new(
        net,
        TrafficFlowConfig {
            traffic_model: TrafficModelPreset::CarlaTm,
            target_vehicle_count: count,
            heterogeneity: 0.0,
            ..Default::default()
        },
        42,
    )
    .unwrap()
}

#[test]
fn closed_loop_carla_1_0_straight() {
    let mut world = straight(1);
    let mut peak = 0.0_f64;
    let mut distance = 0.0_f64;
    for row in include_str!("carla/tm_1_0.csv").lines().skip(1) {
        let mut fields = row.split(',');
        let name = fields.next().unwrap();
        let numbers: Vec<f64> = fields.map(|v| v.parse().unwrap()).collect();
        let [tick, _, observed, _, _, travel] = numbers[..] else {
            panic!()
        };
        if tick == 0.0 {
            world = straight(1);
            world.set_ego_external_physics(true).unwrap();
            world
                .sync_ego_pose(Pose3::planar(7.0, -1.75, 0.0), Vec3::ZERO)
                .unwrap();
            world.set_ego_external_physics(false).unwrap();
            peak = 0.0;
            distance = 0.0;
        }
        if tick == 0.0 || (name == "brake" && tick == 81.0) {
            let speed = match name {
                "fixed" => Speed::KilometersPerHour(18.0),
                "slower" => Speed::Percentage(20.0),
                "brake" if tick == 81.0 => Speed::KilometersPerHour(0.0),
                _ => Speed::Percentage(0.0),
            };
            world
                .set_tm_settings(
                    1,
                    Settings {
                        speed: Some(speed),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        if tick > 0.0 {
            world.step(0.05).unwrap();
        }
        let car = &world.vehicles()[0];
        peak = peak.max((car.speed - observed).abs());
        distance = distance.max((car.s_along_lane - 7.0 - travel).abs());
        if tick == 119.0 {
            eprintln!(
                "{name}: max speed error {peak}, max position error {distance}, speed {} s {}",
                car.speed,
                car.s_along_lane - 7.0
            );
            assert!(peak < 0.35 && distance < 0.25);
            if name == "brake" {
                assert_eq!(car.speed, 0.0);
            }
        }
    }
}

#[test]
fn approach_parked_model_3() {
    approach_model_3(
        include_str!("carla/parked_1_0.csv"),
        &[(2.0, 0.0), (4.0, 0.0)],
        200,
    );
}

#[test]
fn follow_braking_model_3() {
    approach_model_3(
        include_str!("carla/moving_1_0.csv"),
        &[(2.0, 18.0), (2.0, 20.0)],
        240,
    );
}

fn approach_model_3(trace: &str, cases: &[(f64, f64)], ticks: i32) {
    let net = straight(1).network().clone();
    let mut rows = trace.lines().skip(1);
    for &(margin, cruise) in cases {
        let mut world = None;
        let mut peak_v = 0.0_f64;
        let mut peak_gap = 0.0_f64;
        let mut peak_lead = 0.0_f64;
        for tick in 0..ticks {
            let row = rows.next().unwrap();
            let fields: Vec<f64> = row.split(',').map(|v| v.parse().unwrap()).collect();
            let [
                setting,
                index,
                speed,
                _,
                brake,
                _,
                gap,
                length,
                ref lead @ ..,
            ] = fields[..]
            else {
                panic!()
            };
            assert_eq!((setting, index), (margin, f64::from(tick)));
            if tick == 0 {
                let mut w = OpenWorldTraffic::new_at_cruise(
                    net.clone(),
                    TrafficFlowConfig {
                        traffic_model: TrafficModelPreset::CarlaTm,
                        target_vehicle_count: 2,
                        vehicle_length: length,
                        min_spawn_clearance_m: gap + length,
                        cruise_speed_mps: f64::EPSILON,
                        heterogeneity: 0.0,
                        ..Default::default()
                    },
                    42,
                )
                .unwrap();
                w.set_tm_settings(
                    1,
                    Settings {
                        distance_to_leading_vehicle: Some(margin),
                        auto_lane_change: Some(false),
                        ..Default::default()
                    },
                )
                .unwrap();
                world = Some(w);
            }
            let w = world.as_mut().unwrap();
            // TM applies the stop requested at tick 125 on the next frame.
            if tick == 0 || (cruise > 0.0 && tick == 126) {
                w.set_tm_settings(
                    2,
                    Settings {
                        speed: Some(Speed::KilometersPerHour(if tick == 0 {
                            cruise
                        } else {
                            0.0
                        })),
                        auto_lane_change: Some(false),
                        ..Default::default()
                    },
                )
                .unwrap();
            }
            if tick > 0 {
                w.step(0.05).unwrap();
            }
            let follower = &w.vehicles()[0];
            let headway = w.vehicles()[1].s_along_lane - follower.s_along_lane - length;
            assert!(headway > 0.35);
            peak_v = peak_v.max((speed - follower.speed).abs());
            peak_gap = peak_gap.max((headway - gap).abs());
            if cruise > 0.0 {
                let &[target, observed, lead_brake] = lead else {
                    panic!()
                };
                assert_eq!(target, cruise);
                let leader = &w.vehicles()[1];
                peak_lead = peak_lead.max((leader.speed - observed).abs());
                if tick == 126 {
                    assert!(lead_brake > 0.0 && leader.tm_control().unwrap().brake > 0.0);
                }
                if tick == 127 {
                    assert!(brake > 0.0 && follower.tm_control().unwrap().brake > 0.0);
                }
                if tick > 125 {
                    assert_eq!(follower.tm_control().unwrap().emergency, brake == 1.0);
                }
            }
            if tick == ticks - 1 {
                eprintln!(
                    "lead {cruise} km/h, margin {margin}, final {headway}, carla {gap}, max dv {peak_v} max dx {peak_gap} lead dv {peak_lead}"
                );
                assert_eq!(follower.speed, 0.0);
                assert_eq!(w.vehicles()[1].speed, 0.0);
                assert!(peak_v < 0.3 && peak_gap < 0.05 && peak_lead < 0.11);
                assert!(follower.tm_control().unwrap().emergency);
            }
        }
    }
    assert!(rows.next().is_none());
}
