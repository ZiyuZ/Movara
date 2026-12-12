//! Compare the longitudinal kernel with a controlled, homogeneous OpenDRIVE platoon.
//! Run with cargo.exe run -p movara-core --example traffic_probe
//! The isolated column uses a separate closing scenario (8 m/s behind 4 m/s,
//! 9 m net gap, 13 m/s desired, friction scale 0.68) without runtime filtering.
//! Other columns describe a 20 s platoon run. Spacing is center to center.
//! Cars are spawned from rear to front, so id 1 is the tail and id N leads.
use movara_core::{
    OpenWorldTraffic, RoadNetwork, TrafficFlowConfig, TrafficModelPreset, parse_xodr,
};

const ROAD: &str = r#"<OpenDRIVE><header revMajor="1" revMinor="8" name="probe"/>
<road id="1" length="1000" junction="-1" rule="RHT">
<planView><geometry s="0" x="0" y="0" hdg="0" length="1000"><line/></geometry></planView>
<lanes><laneSection s="0"><center><lane id="0" type="none"/></center>
<right><lane id="-1" type="driving"><width sOffset="0" a="3.5" b="0" c="0" d="0"/></lane></right>
</laneSection></lanes></road></OpenDRIVE>"#;

fn main() {
    let net = RoadNetwork::from_opendrive(&parse_xodr(ROAD).unwrap(), 2.0).unwrap();
    println!(
        "model,count,spacing_m,dt_s,isolated_accel_mps2,first_tail_speed_mps,first_penultimate_speed_mps,first_tick_min_accel_mps2,min_accel_mps2,min_gap_m,tail_travel_m,lead_speed_mps,start,initial_tail_speed_mps,emergency_steps,travel_limited_steps,swept_clipped_steps,first_min_proposed_accel_mps2,first_min_requested_accel_mps2"
    );
    for model in [
        TrafficModelPreset::IdmStandard,
        TrafficModelPreset::Krauss,
        TrafficModelPreset::Gipps,
        TrafficModelPreset::CarlaTm,
    ] {
        for (count, spacing) in [(2, 14.0), (10, 14.0), (10, 32.0)] {
            for start_mode in ["cruise", "following"] {
                for dt in [0.01, 0.02, 0.05, 0.1, 0.2] {
                    let raw = (model.next_speed(8.0, 13.0, 9.0, 4.0, 0.68, dt) - 8.0) / dt;
                    let config = TrafficFlowConfig {
                        traffic_model: model,
                        heterogeneity: 0.0,
                        target_vehicle_count: count,
                        min_spawn_clearance_m: spacing,
                        target_cyclist_count: Some(0),
                        ..Default::default()
                    };
                    let mut world = if start_mode == "cruise" {
                        OpenWorldTraffic::new_at_cruise(net.clone(), config, 42)
                    } else {
                        OpenWorldTraffic::new(net.clone(), config, 42)
                    }
                    .unwrap();
                    let initial_tail = world.vehicles()[0].speed;
                    let (mut emergency, mut limited, mut clipped) = (0, 0, 0);
                    let (mut proposed, mut requested) = (f64::INFINITY, f64::INFINITY);
                    let start = world.vehicles()[0].s_along_lane;
                    let mut first = 0.0;
                    let mut tail_speed = 0.0;
                    let mut penultimate = 0.0;
                    for car in world.vehicles() {
                        assert!(start_mode != "cruise" || (car.speed - 11.0).abs() < 1e-8);
                    }
                    let mut minimum = f64::INFINITY;
                    let mut gap = spacing - config.vehicle_length;
                    for tick in 0..(20.0 / dt).round() as usize {
                        let prior: Vec<_> =
                            world.vehicles().iter().map(|v| (v.id, v.speed)).collect();
                        world.step(dt).unwrap();
                        let vehicles = world.vehicles();
                        assert_eq!(vehicles.len(), config.target_vehicle_count);
                        for (car, (id, speed)) in vehicles.iter().zip(prior) {
                            assert_eq!(car.id, id);
                            let decision = car.longitudinal_step.unwrap();
                            emergency += usize::from(decision.emergency_braking);
                            limited += usize::from(decision.travel_limited);
                            clipped += usize::from(decision.swept_clipped);
                            if tick == 0 {
                                proposed = proposed.min((decision.following_speed - speed) / dt);
                                requested = requested.min((decision.requested_speed - speed) / dt);
                            }
                            minimum = minimum.min((car.speed - speed) / dt);
                        }
                        if tick == 0 {
                            first = minimum;
                            tail_speed = vehicles[0].speed;
                            penultimate = vehicles[count - 2].speed;
                        }
                        for pair in vehicles.windows(2) {
                            gap = gap.min(
                                pair[1].s_along_lane - pair[0].s_along_lane - config.vehicle_length,
                            );
                        }
                    }
                    let tail = world.vehicles()[0].s_along_lane - start;
                    let lead = world.vehicles().last().unwrap().speed;
                    println!(
                        "{model:?},{count},{spacing},{dt:.2},{raw:.3},{tail_speed:.3},{penultimate:.3},{first:.3},{minimum:.3},{gap:.3},{tail:.3},{lead:.3},{start_mode},{initial_tail:.3},{emergency},{limited},{clipped},{proposed:.3},{requested:.3}"
                    );
                }
            }
        }
    }
}
