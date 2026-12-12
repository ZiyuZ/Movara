//! Slice 1 acceptance tests for `movara-core`.
//!
//! These tests encode the quantitative requirements from `docs/zh/core/prototype.md`
//! and `docs/zh/core/validation.md`. Do NOT relax assertions or weaken error checks.

use std::f64::consts::FRAC_PI_4;

use movara_core::contact::footprints_overlap;
use movara_core::motion::{center_to_rear_axle, step_vehicle_kinematics};
use movara_core::{
    Command, ControlMode, CoordTransform, CoreError, DomainEvent, EntityId, EntityKind, Footprint,
    GodotVec3, MotionStatus, PedestrianMotionParams, PedestrianSpawnSpec, Pose3, Quat, Simulation,
    SimulationConfig, Vec2, Vec3, VehicleControl, VehicleKinematicsParams, VehicleMotionState,
    VehicleSpawnSpec,
};

fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn coord_transform_roundtrip_and_non_finite_rejection() {
    let tf = CoordTransform::new(Vec3::new(120.5, -45.25, 3.0)).expect("valid origin");
    let core_pos = Vec3::new(130.5, -35.25, 4.5);
    let godot_pos = tf.core_pos_to_godot(core_pos).expect("core -> godot pos");

    // Core (dx=10, dy=10, dz=1.5) -> Godot (10, 1.5, -10)
    assert!(approx_eq(godot_pos.x, 10.0, 1e-12));
    assert!(approx_eq(godot_pos.y, 1.5, 1e-12));
    assert!(approx_eq(godot_pos.z, -10.0, 1e-12));

    let back_pos = tf.godot_pos_to_core(godot_pos).expect("godot -> core pos");
    assert!(approx_eq(back_pos.x, core_pos.x, 1e-12));
    assert!(approx_eq(back_pos.y, core_pos.y, 1e-12));
    assert!(approx_eq(back_pos.z, core_pos.z, 1e-12));

    let core_vel = Vec3::new(5.0, -3.0, 0.25);
    let godot_vel = tf.core_vec_to_godot(core_vel).expect("core -> godot vec");
    assert!(approx_eq(godot_vel.x, 5.0, 1e-12));
    assert!(approx_eq(godot_vel.y, 0.25, 1e-12));
    assert!(approx_eq(godot_vel.z, 3.0, 1e-12));
    let back_vel = tf.godot_vec_to_core(godot_vel).expect("godot -> core vec");
    assert!(approx_eq(back_vel.x, core_vel.x, 1e-12));
    assert!(approx_eq(back_vel.y, core_vel.y, 1e-12));
    assert!(approx_eq(back_vel.z, core_vel.z, 1e-12));

    let q_core = Quat::from_euler_zyx(0.7, -0.15, 0.2);
    let q_godot = tf.core_quat_to_godot(q_core).expect("core -> godot quat");
    let q_back = tf.godot_quat_to_core(q_godot).expect("godot -> core quat");
    let dot =
        (q_core.x * q_back.x + q_core.y * q_back.y + q_core.z * q_back.z + q_core.w * q_back.w)
            .abs();
    assert!(approx_eq(dot, 1.0, 1e-12));

    assert!(matches!(
        tf.core_pos_to_godot(Vec3::new(f64::NAN, 0.0, 0.0)),
        Err(CoreError::NonFiniteValue { .. })
    ));
    assert!(matches!(
        tf.godot_pos_to_core(GodotVec3::new(0.0, f64::INFINITY, 0.0)),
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
fn contact_three_scenarios_and_clear_recovery() {
    // Static overlap sanity check
    assert!(footprints_overlap(
        Footprint::Rectangle {
            length: 4.5,
            width: 2.0,
        },
        Pose3::planar(0.0, 0.0, FRAC_PI_4),
        Footprint::Circle { radius: 0.35 },
        Pose3::planar(1.0, 1.0, 0.0),
    ));

    // Scenario A: High-speed tunneling check (single step displacement >> obstacle width)
    let mut sim = Simulation::new_empty(SimulationConfig {
        dt: 0.1,
        ..SimulationConfig::default()
    })
    .expect("empty sim");

    let fast_car = sim
        .spawn_vehicle(VehicleSpawnSpec {
            kind: EntityKind::EgoVehicle,
            control_mode: ControlMode::ExternalControl,
            pose: Pose3::planar(-10.0, 0.0, 0.0),
            initial_speed: 25.0,
            initial_steering_angle: 0.0,
            length: 4.4,
            width: 1.9,
            height: 1.5,
            params: VehicleKinematicsParams {
                speed_max: 60.0,
                ..VehicleKinematicsParams::default()
            },
            lane_id: None,
        })
        .expect("spawn fast car");

    let ped = sim
        .spawn_pedestrian(PedestrianSpawnSpec {
            control_mode: ControlMode::ExternalControl,
            pose: Pose3::planar(-5.0, 0.0, 0.0),
            initial_velocity: Vec2::ZERO,
            height: 1.7,
            params: PedestrianMotionParams::default(),
            patrol_waypoints: Vec::new(),
        })
        .expect("spawn target ped");

    // Step with fast car crossing x = -5.0 in 1 step (25 m/s * 0.4s = 10m if dt=0.4)
    let step_res = sim.step_with_dt(0.4).expect("high-speed step");
    assert!(step_res.events.iter().any(|e| matches!(
        e,
        DomainEvent::ContactStarted { first, second, .. }
            if (*first == fast_car && *second == ped) || (*first == ped && *second == fast_car)
    )));

    let snap = sim.snapshot();
    assert_eq!(snap.active_contacts.len(), 1);
    for entity in &snap.entities {
        assert!(matches!(
            entity.motion_status,
            MotionStatus::AccidentStopped { .. }
        ));
    }

    // Driving an accident-stopped entity must fail fast
    let drive_err = sim.submit_command(Command::SetVehicleControl {
        entity_id: fast_car,
        control: VehicleControl {
            acceleration: 1.0,
            target_steering_angle: 0.0,
        },
    });
    assert!(matches!(
        drive_err,
        Err(CoreError::InvalidStateTransition { .. })
    ));

    // Explicit ClearContact restores active state and must not immediately re-lock on next step when stationary
    sim.submit_command(Command::ClearContact {
        entity_id: fast_car,
    })
    .expect("clear contact");
    let after_clear = sim.snapshot();
    assert!(after_clear.active_contacts.is_empty());
    for entity in &after_clear.entities {
        assert_eq!(entity.motion_status, MotionStatus::Active);
    }

    let next_step = sim.step_with_dt(0.02).expect("step after clear");
    assert!(
        !next_step
            .events
            .iter()
            .any(|e| matches!(e, DomainEvent::ContactStarted { .. })),
        "stationary cleared entities must not immediately re-lock on contact"
    );
    assert!(sim.snapshot().active_contacts.is_empty());
}

#[test]
fn hard_abort_boundary_errors() {
    let mut sim =
        Simulation::new_standard_intersection(SimulationConfig::default()).expect("standard sim");
    let initial_tick = sim.tick();
    let initial_version = sim.state_version();

    // dt <= 0 and NaN
    assert!(matches!(
        sim.step_with_dt(0.0),
        Err(CoreError::InvalidDt { .. })
    ));
    assert!(matches!(
        sim.step_with_dt(-0.02),
        Err(CoreError::InvalidDt { .. })
    ));
    assert!(matches!(
        sim.step_with_dt(f64::NAN),
        Err(CoreError::InvalidDt { .. })
    ));

    // Unknown entity ID
    assert!(matches!(
        sim.submit_command(Command::ClearContact {
            entity_id: EntityId(999_999),
        }),
        Err(CoreError::EntityNotFound { .. })
    ));

    // External pose sync with NaN on ego in ExternalPhysics mode
    let ego_id = sim.ego_entity_id().expect("standard sim has ego");
    sim.submit_command(Command::SetEgoControlMode {
        entity_id: ego_id,
        mode: ControlMode::ExternalPhysics,
    })
    .expect("switch ego to external physics");

    let nan_pose = sim.submit_command(Command::SyncExternalPose {
        entity_id: ego_id,
        pose: Pose3::planar(f64::NAN, 0.0, 0.0),
        linear_velocity: Vec3::ZERO,
        angular_velocity: Vec3::ZERO,
    });
    assert!(matches!(nan_pose, Err(CoreError::NonFiniteValue { .. })));

    // Switching back from ExternalPhysics after tiny Jolt negative speed jitter must succeed
    let ego_pose = sim
        .snapshot()
        .entities
        .into_iter()
        .find(|e| e.id == ego_id)
        .expect("ego snapshot")
        .pose;
    sim.submit_command(Command::SyncExternalPose {
        entity_id: ego_id,
        pose: ego_pose,
        linear_velocity: Vec3::new(0.0, -0.05, 0.0),
        angular_velocity: Vec3::ZERO,
    })
    .expect("sync tiny reverse jitter");
    sim.step().expect("step with external pose");
    sim.submit_command(Command::SetEgoControlMode {
        entity_id: ego_id,
        mode: ControlMode::CoreRuleCruise,
    })
    .expect("switch back to CoreRuleCruise");

    assert_eq!(sim.tick(), initial_tick + 1);
    assert!(sim.state_version() >= initial_version);
}

#[test]
fn standard_intersection_1000_steps_determinism_and_pedestrians() {
    let cfg = SimulationConfig {
        dt: 0.02,
        seed: 2026,
        ..SimulationConfig::default()
    };

    let mut sim_a = Simulation::new_standard_intersection(cfg).expect("sim_a");
    let mut sim_b = Simulation::new_standard_intersection(cfg).expect("sim_b");

    let snap0 = sim_a.snapshot();
    let ped_ids: Vec<EntityId> = snap0
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Pedestrian)
        .map(|e| e.id)
        .collect();
    assert!(
        (10..=20).contains(&ped_ids.len()),
        "expected 10..=20 pedestrians, got {}",
        ped_ids.len()
    );

    let target_ped = ped_ids[0];
    let jaywalk_cmd = Command::TriggerPedestrianJaywalk {
        entity_id: target_ped,
        target: Vec2::new(0.0, 0.0),
        speed: 2.2,
    };

    for step_idx in 0..1000 {
        if step_idx == 100 {
            sim_a
                .submit_command(jaywalk_cmd.clone())
                .expect("jaywalk a");
            sim_b
                .submit_command(jaywalk_cmd.clone())
                .expect("jaywalk b");
        }
        let res_a = sim_a.step().expect("step a");
        let res_b = sim_b.step().expect("step b");
        assert_eq!(res_a, res_b, "step result diverged at step {step_idx}");
    }

    let final_a = sim_a.snapshot();
    let final_b = sim_b.snapshot();
    assert_eq!(final_a, final_b, "final snapshots must be bit-identical");
    assert_eq!(final_a.tick, 1000);

    // Ensure entities actually moved and remained finite
    let moved_peds = snap0
        .entities
        .iter()
        .zip(final_a.entities.iter())
        .filter(|(before, after)| {
            before.kind == EntityKind::Pedestrian
                && (before.pose.position.x - after.pose.position.x)
                    .hypot(before.pose.position.y - after.pose.position.y)
                    > 0.5
        })
        .count();
    assert!(
        moved_peds > 0,
        "pedestrians must actively move over 1000 steps"
    );
}

#[test]
fn ring_cruise_stops_once_before_the_marked_line_then_restarts() {
    let mut sim = Simulation::new_standard_intersection(SimulationConfig::default()).unwrap();
    let stop = sim.map().ring_stop.unwrap();
    let id = sim.ego_entity_id().unwrap();
    let mut stopped = 0.;
    for _ in 0..1200 {
        sim.step().unwrap();
        let ego = sim
            .snapshot()
            .entities
            .into_iter()
            .find(|e| e.id == id)
            .unwrap();
        let p = ego.pose.position.xy();
        if p.x < 18. || p.y < 10. {
            continue;
        }
        let remaining = stop.line.length() * (p.y.atan2(p.x) - stop.line.y.atan2(stop.line.x));
        if ego.linear_velocity.xy().length() < 0.001 && (1.8..=3.5).contains(&remaining) {
            stopped += 0.02;
        }
        if remaining < 0. {
            assert!((1.0..1.2).contains(&stopped), "stopped {stopped} s");
            return;
        }
    }
    panic!("did not clear ring stop, stopped {stopped} s");
}
