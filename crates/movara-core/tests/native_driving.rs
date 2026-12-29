//! Quantitative closed-loop acceptance for the default native motor model.
//! Keep the same approach as the separate SUMO discharge comparison.
use movara_core::{
    RoadNetwork, SignalColor, SignalGroup, TrafficModelPreset, World, WorldConfig, parse_xodr,
};

#[test]
fn native_signal_queue_clearance_and_departure() {
    let road = parse_xodr(include_str!("data/signal_queue.xodr")).unwrap();
    for dt in [0.05_f64, 0.1] {
        let cfg = WorldConfig {
            traffic_model: TrafficModelPreset::MovaraNative,
            cruise_speed_mps: 10.,
            min_spawn_clearance_m: 30.,
            target_vehicle_count: 12,
            target_cyclist_count: Some(0),
            target_pedestrian_count: Some(0),
            heterogeneity: 0.,
            ..Default::default()
        };
        let mut world =
            World::new_at_cruise(RoadNetwork::from_xodr(&road, 2.5).unwrap(), cfg, 42).unwrap();
        let mut ids: Vec<_> = world
            .vehicles()
            .iter()
            .filter(|v| v.lane_index == 0)
            .map(|v| (v.id, v.s_along_lane))
            .collect();
        ids.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert_eq!(ids.len(), 6);
        world.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Red));
        let (mut gap, mut peak_brake, mut peak_rise) = (f64::INFINITY, 0_f64, 0_f64);
        let (mut starts, mut exits) = ([0.; 6], [0.; 6]);
        let mut last_accel = [0_f64; 6];
        for tick in 1..=(75. / dt).round() as usize {
            let elapsed = tick as f64 * dt - 45.;
            if elapsed > 0. && elapsed <= dt + 1e-9 {
                world.set_signal_override(SignalGroup::EastWest, Some(SignalColor::Green));
            }
            world.step(dt).unwrap();
            let mut previous = f64::INFINITY;
            for (i, &(id, _)) in ids.iter().enumerate() {
                let car = world.vehicles().iter().find(|c| c.id == id).unwrap();
                let step = car.longitudinal_step.unwrap();
                assert!(!step.swept_clipped && !step.travel_limited);
                let accel = (car.speed - step.start_speed) / dt;
                peak_brake = peak_brake.max(-accel);
                let front = car.pose.position.x + cfg.vehicle_length * 0.5;
                gap = gap.min(previous - front - cfg.vehicle_length);
                previous = front;
                if elapsed <= 0. {
                    assert!(front <= 199.01);
                    if elapsed == 0. {
                        assert!(car.speed < 0.05);
                    }
                } else {
                    peak_rise = peak_rise.max((accel.max(0.) - last_accel[i]) / dt);
                    if starts[i] == 0. && car.speed >= 0.1 {
                        starts[i] = elapsed;
                    }
                    if exits[i] == 0. && front >= 200. {
                        exits[i] = elapsed;
                    }
                }
                last_accel[i] = accel.max(0.);
            }
            if exits[5] > 0. {
                break;
            }
        }
        eprintln!(
            "dt={dt} min gap={gap:.2} m peak braking={peak_brake:.2} m/s² launch jerk={peak_rise:.2} m/s³ starts={starts:.2?} exits={exits:.2?}"
        );
        assert!(starts[0] > 0. && starts.windows(2).all(|x| x[0] < x[1]));
        assert!(exits[0] > 0. && exits.windows(2).all(|x| x[0] < x[1]));
        assert!(gap > 1.95 && peak_rise <= 2.401 && peak_brake < 2.8);
    }
}
