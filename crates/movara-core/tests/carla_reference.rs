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
