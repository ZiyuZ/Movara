use std::f64::consts::FRAC_PI_4;

use movara_core::contact::footprints_overlap;
use movara_core::motion::{center_to_rear_axle, step_vehicle_kinematics};
use movara_core::{
    CoreError, EntityId, Footprint, Pose3, Quat, Vec3, VehicleControl, VehicleKinematicsParams,
    VehicleMotionState,
};

fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn orientation_roundtrip_and_non_finite_rejection() {
    let (yaw, pitch, roll) = Quat::from_euler_zyx(0.7, -0.15, 0.2).to_euler_zyx();
    assert!(approx_eq(yaw, 0.7, 1e-12));
    assert!(approx_eq(pitch, -0.15, 1e-12));
    assert!(approx_eq(roll, 0.2, 1e-12));
    assert!(matches!(
        Vec3::new(f64::NAN, 0.0, 0.0).validate_finite("position"),
        Err(CoreError::NonFiniteValue { .. })
    ));
    assert!(matches!(
        Quat::new(0.0, f64::INFINITY, 0.0, 1.0).validate_finite("orientation"),
        Err(CoreError::NonFiniteValue { .. })
    ));
}

#[test]
fn vehicle_kinematics_analytical_validation() {
    let params = VehicleKinematicsParams::default();
    params.validate().expect("default params valid");
    let id = EntityId(1);

    // 1. Constant speed & constant acceleration at dt = 0.02 and dt = 0.05
    for dt in [0.02_f64, 0.05_f64] {
        let mut pose = Pose3::planar(0.0, 0.0, 0.0);
        let mut state = VehicleMotionState {
            longitudinal_speed: 4.0,
            steering_angle: 0.0,
        };
        let accel = 2.0;
        let steps = (1.0 / dt).round() as usize;
        for _ in 0..steps {
            let out = step_vehicle_kinematics(
                id,
                pose,
                state,
                &params,
                VehicleControl {
                    acceleration: accel,
                    target_steering_angle: 0.0,
                },
                dt,
                4,
            )
            .expect("step valid");
            pose = out.pose;
            state = out.state;
        }
        // Analytical over T = 1.0s: x = v0*T + 0.5*a*T^2 = 5.0 m, v = 6.0 m/s
        assert!(approx_eq(pose.position.x, 5.0, 1e-4));
        assert!(approx_eq(pose.position.y, 0.0, 1e-9));
        assert!(approx_eq(state.longitudinal_speed, 6.0, 1e-6));
    }

    // 2. Decelerate to exact stop mid-step (must split interval at t_stop = 0.25 s, not travel negatively)
    let stop_out = step_vehicle_kinematics(
        id,
        Pose3::planar(0.0, 0.0, 0.0),
        VehicleMotionState {
            longitudinal_speed: 1.0,
            steering_angle: 0.0,
        },
        &params,
        VehicleControl {
            acceleration: -4.0,
            target_steering_angle: 0.0,
        },
        0.5,
        4,
    )
    .expect("deceleration valid");
    // Analytical stopping distance: v0^2 / (2*|a|) = 1.0 / 8.0 = 0.125 m
    assert!(approx_eq(stop_out.state.longitudinal_speed, 0.0, 1e-12));
    assert!(approx_eq(stop_out.pose.position.x, 0.125, 1e-4));
    assert!(stop_out.speed_clamped);

    // 3. Steady turning: verify rear-axle turning radius R = L / tan(delta)
    let delta = 0.25_f64;
    let v = 5.0_f64;
    let expected_r = params.wheelbase / delta.tan();
    let mut pose = Pose3::planar(0.0, 0.0, 0.0);
    let mut state = VehicleMotionState {
        longitudinal_speed: v,
        steering_angle: delta,
    };
    let rear0 = center_to_rear_axle(pose.position.xy(), pose.yaw, params.rear_axle_offset_x);
    let dt = 0.02;
    for _ in 0..50 {
        let out = step_vehicle_kinematics(
            id,
            pose,
            state,
            &params,
            VehicleControl {
                acceleration: 0.0,
                target_steering_angle: delta,
            },
            dt,
            4,
        )
        .expect("turn valid");
        pose = out.pose;
        state = out.state;
    }
    let rear1 = center_to_rear_axle(pose.position.xy(), pose.yaw, params.rear_axle_offset_x);
    let expected_yaw = (v / expected_r) * 1.0;
    assert!(approx_eq(pose.yaw, expected_yaw, 1e-3));
    let chord = ((rear1.x - rear0.x).powi(2) + (rear1.y - rear0.y).powi(2)).sqrt();
    let expected_chord = 2.0 * expected_r * (0.5 * expected_yaw).sin();
    assert!(approx_eq(chord, expected_chord, 1e-2));

    // 4. Steering rate limit
    let rate_out = step_vehicle_kinematics(
        id,
        Pose3::planar(0.0, 0.0, 0.0),
        VehicleMotionState {
            longitudinal_speed: 0.0,
            steering_angle: 0.0,
        },
        &params,
        VehicleControl {
            acceleration: 0.0,
            target_steering_angle: params.steering_angle_max,
        },
        0.1,
        4,
    )
    .expect("steering rate valid");
    assert!(approx_eq(
        rate_out.state.steering_angle,
        params.steering_rate_max * 0.1,
        1e-9
    ));
    assert!(rate_out.steering_rate_limited);

    // 5. Out-of-range control must fail fast, never clamp
    let err = step_vehicle_kinematics(
        id,
        Pose3::planar(0.0, 0.0, 0.0),
        VehicleMotionState::default(),
        &params,
        VehicleControl {
            acceleration: params.acceleration_max + 1.0,
            target_steering_angle: 0.0,
        },
        0.02,
        4,
    );
    assert!(matches!(err, Err(CoreError::ControlOutOfRange { .. })));
}

#[test]
fn rotated_footprint_overlaps_pedestrian() {
    assert!(footprints_overlap(
        Footprint::Rectangle {
            length: 4.5,
            width: 2.0,
        },
        Pose3::planar(0.0, 0.0, FRAC_PI_4),
        Footprint::Circle { radius: 0.35 },
        Pose3::planar(1.0, 1.0, 0.0),
    ));
}
