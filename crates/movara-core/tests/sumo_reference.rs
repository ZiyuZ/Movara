//! Closed-loop replay. Only the leader is read from SUMO after initialization.
use movara_core::TrafficModelPreset;
use movara_core::traffic_model::sumo::{Integration, Leader};

#[test]
fn follows_sumo_1_24_0_leader_through_braking_and_stop() {
    let mut runs = 0;
    let (mut x, mut v, mut ahead, mut w) = (0., 0., 0., 0.);
    let mut maxima = [0.0_f64; 2];
    let mut samples = 0;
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
            runs += 1;
            maxima = [0.0; 2];
        } else {
            let leader = Leader {
                gap: ahead - x - 4.4,
                speed: w,
                apparent_decel: 6.0,
            };
            let driver = model.sumo_driver(model.default_params(), 1.0).unwrap();
            let next = driver.follow(method, v, 13.0, Some(leader), dt);
            v = next.speed;
            x += next.travel;
            maxima[0] = maxima[0].max((x - expected_x).abs());
            maxima[1] = maxima[1].max((v - expected_v).abs());
            samples += 1;
            assert!(maxima[0] < 1e-8 && maxima[1] < 1e-8, "{row}: {x} {v}");
            assert!(front_x - x >= 4.4, "{row}: overlap");
            if t == 12.0 {
                println!("{model:?} {method:?} {dt} {maxima:?}");
            }
        }
        (ahead, w) = (front_x, front_v);
    }
    assert_eq!(runs, 8);
    assert_eq!(samples, 576);
}
