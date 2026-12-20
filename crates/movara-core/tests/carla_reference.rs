use movara_core::simulation::models::carla_tm::{Controller, Speed};

// CARLA 1.0 Traffic Manager reference data. Control received on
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

use movara_core::simulation::models::CarlaTmSettings;
use movara_core::{Pose3, RoadNetwork, TrafficModelPreset, Vec3, World, WorldConfig, parse_xodr};

fn straight(count: usize) -> World {
    let xml = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="300" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="300"><line/></geometry></planView>
        <lanes><laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane></right></laneSection></lanes></road></OpenDRIVE>"#;
    let mut net = RoadNetwork::from_xodr(&parse_xodr(xml).unwrap(), 2.0).unwrap();
    net.driving_lanes[0].speed_limit = 30.0 / 3.6;
    World::new(
        net,
        WorldConfig {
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
            world
                .set_ego_control_mode(
                    world.ego_entity_id().unwrap(),
                    movara_core::ControlMode::ExternalPhysics,
                )
                .unwrap();
            world
                .sync_ego_pose(Pose3::planar(7.0, -1.75, 0.0), Vec3::ZERO)
                .unwrap();
            world
                .set_ego_control_mode(
                    world.ego_entity_id().unwrap(),
                    movara_core::ControlMode::CoreRuleCruise,
                )
                .unwrap();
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
                .set_carla_tm_settings(
                    1,
                    CarlaTmSettings {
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
                let mut w = World::new_at_cruise(
                    net.clone(),
                    WorldConfig {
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
                w.set_carla_tm_settings(
                    1,
                    CarlaTmSettings {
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
                w.set_carla_tm_settings(
                    2,
                    CarlaTmSettings {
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
                    assert!(lead_brake > 0.0 && leader.carla_tm_control().unwrap().brake > 0.0);
                }
                if tick == 127 {
                    assert!(brake > 0.0 && follower.carla_tm_control().unwrap().brake > 0.0);
                }
                if tick > 125 {
                    assert_eq!(follower.carla_tm_control().unwrap().emergency, brake == 1.0);
                }
            }
            if tick == ticks - 1 {
                eprintln!(
                    "lead {cruise} km/h, margin {margin}, final {headway}, carla {gap}, max dv {peak_v} max dx {peak_gap} lead dv {peak_lead}"
                );
                assert_eq!(follower.speed, 0.0);
                assert_eq!(w.vehicles()[1].speed, 0.0);
                assert!(peak_v < 0.3 && peak_gap < 0.05 && peak_lead < 0.11);
                assert!(follower.carla_tm_control().unwrap().emergency);
            }
        }
    }
    assert!(rows.next().is_none());
}

fn road(id: usize, x: f64, y: f64, heading: f64, length: f64) -> String {
    format!(
        r#"<road id="{id}" length="{length}" junction="-1">
        <planView><geometry s="0" x="{x}" y="{y}" hdg="{heading}" length="{length}"><line/></geometry></planView>
        <lanes><laneOffset s="0" a="1.75" b="0" c="0" d="0"/>
        <laneSection s="0"><right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right></laneSection></lanes></road>"#
    )
}

fn network(roads: &[String]) -> RoadNetwork {
    let xml = format!(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>{}</OpenDRIVE>"#,
        roads.concat(),
    );
    RoadNetwork::from_xodr(&parse_xodr(&xml).unwrap(), 2.5).unwrap()
}

#[test]
fn carla_tm_queue_against_town10_arrival_orders() {
    use movara_core::parse_xodr_file;
    use std::path::Path;
    // Reproduce the conflict and travel distances, not Town10's curved mesh.
    // Vehicles start 7 m along each approach.
    let rows: Vec<_> = include_str!("carla/queue_1_0.csv")
        .lines()
        .skip(1)
        .collect();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/maps/Town10HD_Opt/Town10HD_Opt.xodr");
    let town = RoadNetwork::from_xodr(&parse_xodr_file(&source).unwrap(), 2.5).unwrap();
    assert_eq!(rows.len(), 8);
    for (run, pair) in rows.as_chunks::<2>().0.iter().enumerate() {
        let mut roads = Vec::new();
        let mut links = String::new();
        let mut expected = [[0_i32; 3]; 2];
        for (i, row) in pair.iter().enumerate() {
            let fields: Vec<_> = row.split(',').collect();
            assert_eq!(fields[0].parse::<usize>().unwrap(), run);
            let entry = i + 1;
            let connector = i + 3;
            let length = fields[2].parse::<f64>().unwrap() + 7.;
            let span = fields[3].parse::<f64>().unwrap();
            expected[i] = std::array::from_fn(|k| fields[k + 4].parse().unwrap());
            let heading = i as f64 * std::f64::consts::FRAC_PI_2;
            let (dy, dx) = heading.sin_cos();
            let x = -0.5 * span * dx;
            let y = -0.5 * span * dy;
            let approach = road(entry, x - length * dx, y - length * dy, heading, length).replace(
                "<planView>",
                r#"<link><successor elementType="junction" elementId="134"/></link><planView>"#,
            );
            let crossing = road(connector, x, y, heading, span)
                .replace(r#"junction="-1""#, r#"junction="134""#);
            // The posted sign and the nearest STOP stencil are distinct.
            let reference = town
                .view
                .signals
                .iter()
                .filter(|s| s.sign == Some(movara_core::TrafficSign::Stop))
                .flat_map(|s| &s.references)
                .find(|r| r.road_id == fields[1])
                .unwrap();
            let lane = &town.driving_lanes[reference.lane_indices[0]];
            let sign_s = (reference.road_s - lane.road_s_start) * lane.road_s_direction;
            let crossing=crossing.replace("</road>", &format!(
                r#"<signals><signal id="stop{entry}" type="206" s="{sign_s}" t="0" zOffset="0" dynamic="no" orientation="+"/></signals></road>"#
            ));
            let offset = fields[7].parse::<f64>().unwrap();
            let stencil = |xml: String, s: f64| {
                xml.replace("</road>", &format!(
                r#"<objects><object id="paint{entry}" name="Stencil_STOP" s="{s}" t="0" zOffset="0"/></objects></road>"#
            ))
            };
            if offset < 0. {
                roads.push(stencil(approach, length + offset));
                roads.push(crossing);
            } else {
                roads.push(approach);
                roads.push(stencil(crossing, offset));
            }
            links.push_str(&format!(r#"<connection id="{entry}" incomingRoad="{entry}"
                connectingRoad="{connector}" contactPoint="start"><laneLink from="-1" to="-1"/></connection>"#));
        }
        roads.push(format!(r#"<junction id="134">{links}</junction>"#));
        let cfg = WorldConfig {
            traffic_model: TrafficModelPreset::CarlaTm,
            target_vehicle_count: 2,
            target_cyclist_count: Some(0),
            heterogeneity: 0.,
            cruise_speed_mps: f64::EPSILON,
            min_spawn_clearance_m: 14.,
            ..Default::default()
        };
        let mut world = World::new_at_cruise(network(&roads), cfg, 42).unwrap();
        let mut ids = [0; 2];
        for car in world.vehicles() {
            let lane = &world.network().driving_lanes[car.lane_index];
            ids[lane.key.road_id.parse::<usize>().unwrap() - 1] = car.id;
        }
        for id in ids {
            world
                .set_carla_tm_settings(
                    id,
                    CarlaTmSettings {
                        speed: Some(Speed::KilometersPerHour(18.)),
                        auto_lane_change: Some(false),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        let mut observed = [[-1_i32; 3]; 2];
        for tick in 0..550 {
            world.step(0.05).unwrap();
            for (i, id) in ids.iter().enumerate() {
                let row = &mut observed[i];
                if let Some(car) = world.vehicles().iter().find(|v| v.id == *id) {
                    // Determine stop and release from motion and pedal output alone.
                    if row[0] < 0 && car.speed < 0.001 && tick > 0 {
                        row[0] = tick;
                    } else if row[0] >= 0
                        && row[1] < 0
                        && car.carla_tm_control().unwrap().throttle > 0.
                    {
                        row[1] = tick;
                    }
                } else if row[2] < 0 {
                    row[2] = tick;
                }
            }
            if observed.iter().all(|row| row[2] >= 0) {
                break;
            }
        }
        println!("Town10 queue {run} expected {expected:?}, observed {observed:?}");
        let first = usize::from(expected[0][1] > expected[1][1]);
        let second = 1 - first;
        // The TM uses a waypoint buffer. Its release may precede the
        // geometric exit of the actor centre by a few frames. Movara keeps
        // its reservation through the actual end of the connector.
        assert!(observed[second][1] >= observed[first][2]);
        for [stop, release, exit] in observed {
            assert!(stop >= 0 && release - stop >= 40 && exit > release);
        }
        assert!(observed[first][0] < observed[second][0]);
        let interval = |ts: [[i32; 3]; 2]| ts[second][1] - ts[first][1];
        let difference = (interval(observed) - interval(expected)).abs();
        assert!(20 * difference <= interval(expected));
        for (actual, reference) in observed.iter().zip(expected) {
            assert!(10 * (actual[1] - reference[1]).abs() <= reference[1]);
        }
    }
}
