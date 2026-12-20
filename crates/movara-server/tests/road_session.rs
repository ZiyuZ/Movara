//! Shared road network session tests for `movara-server`.

use std::net::TcpStream;
use std::time::Duration;

use movara_core::{
    Command, ControlMode, EntityId, EntityKind, EnvironmentState, HazardKind, OpenDriveSession,
    OpenWorldTraffic, PedestrianBehaviorState, Precipitation, RoadNetwork, SignalControllerConfig,
    TrafficFlowConfig, TrafficModelPreset, Vec3, parse_xodr,
};
use movara_server::protocol::{read_frame, write_frame};
use movara_server::{ClientMessage, ClientRole, RunningServer, ServerConfig, ServerMessage};

fn connect_client(addr: std::net::SocketAddr, name: &str, role: ClientRole) -> TcpStream {
    let mut stream = TcpStream::connect(addr).expect("connect to movara-server");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    write_frame(
        &mut stream,
        &ClientMessage::Hello {
            client_name: name.to_owned(),
            role,
        },
    )
    .expect("send hello");
    let welcome: ServerMessage = read_frame(&mut stream).expect("read welcome");
    assert!(matches!(welcome, ServerMessage::Welcome { .. }));
    stream
}

fn network() -> RoadNetwork {
    let map = parse_xodr(
        r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="180" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="180"><line/></geometry></planView>
        <lanes><laneSection s="0">
        <left><lane id="1" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane></left>
        <right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane><lane id="-2" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes>
        <signals><signal id="1" dynamic="yes" s="178" t="0" zOffset="0" orientation="+" type="1000001"/></signals>
        </road></OpenDRIVE>"#,
    )
    .unwrap();
    RoadNetwork::from_opendrive(&map, 2.5).unwrap()
}

fn open_drive_world() -> OpenWorldTraffic {
    let flow = TrafficFlowConfig {
        target_vehicle_count: 2,
        ..Default::default()
    };
    OpenWorldTraffic::new(network(), flow, 42).unwrap()
}

fn test_server() -> RunningServer {
    RunningServer::start_opendrive(
        ServerConfig {
            bind_addr: "127.0.0.1:0".into(),
            ..Default::default()
        },
        open_drive_world(),
    )
    .unwrap()
}

#[test]
fn opendrive_revisions_match_across_local_tcp_reconnect_and_reset() {
    fn request(stream: &mut TcpStream, message: ClientMessage) -> ServerMessage {
        write_frame(stream, &message).unwrap();
        read_frame(stream).unwrap()
    }
    fn check_snapshot(stream: &mut TcpStream, session: &OpenDriveSession) {
        // Compare both snapshots at the protocol's JSON precision.
        let expected = ServerMessage::Snapshot {
            snapshot: session.snapshot(),
        };
        let wire = serde_json::to_vec(&expected).unwrap();
        assert_eq!(
            request(stream, ClientMessage::GetSnapshot),
            serde_json::from_slice::<ServerMessage>(&wire).unwrap()
        );
    }
    let world = open_drive_world();
    let mut local = OpenDriveSession::new(world.clone());
    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        ..Default::default()
    };
    let server = RunningServer::start_opendrive(config, world).unwrap();
    let addr = server.local_addr();
    let mut stream = connect_client(addr, "controller", ClientRole::Controller);
    check_snapshot(&mut stream, &local);
    let step = ClientMessage::Step { dt: Some(0.05) };
    assert_eq!(
        request(&mut stream, step.clone()),
        ServerMessage::StepAck {
            result: local.step(0.05).unwrap()
        }
    );
    let environment = EnvironmentState {
        fog_visibility_m: 75.0,
        ..Default::default()
    };
    let config = SignalControllerConfig {
        min_green_s: 5.0,
        ..Default::default()
    };
    let preset = TrafficModelPreset::MovaraNative;
    for (message, result) in [
        (
            ClientMessage::SetEnvironment { environment },
            local.set_environment(environment).unwrap(),
        ),
        (
            ClientMessage::SetSignalController { config },
            local
                .submit_command(Command::SetSignalController { config })
                .unwrap(),
        ),
        (
            ClientMessage::SetTrafficModel {
                preset,
                params: None,
            },
            local.set_traffic_model(preset, None).unwrap(),
        ),
    ] {
        assert_eq!(
            request(&mut stream, message),
            ServerMessage::CommandAck { result }
        );
    }
    let snapshot = local.snapshot();
    assert_eq!((snapshot.tick, snapshot.state_version), (1, 4));
    assert_eq!(snapshot.environment.fog_visibility_m, 75.0);
    assert_eq!(snapshot.signal_controller, config);
    check_snapshot(&mut stream, &local);
    let command = Command::SetEgoControlMode {
        entity_id: local.ego_entity_id().unwrap(),
        mode: ControlMode::ExternalPhysics,
    };
    assert!(
        matches!(request(&mut stream, ClientMessage::SubmitCommand { command }), ServerMessage::Error { code, halted: false, .. } if code == "UnsupportedCommand")
    );
    let invalid = Command::CancelScenarioEvent {
        event_id: "missing".into(),
    };
    assert!(local.submit_command(invalid.clone()).is_err());
    assert!(
        matches!(request(&mut stream, ClientMessage::SubmitCommand { command: invalid }), ServerMessage::Error { code, halted: false, .. } if code == "InvalidScenarioEvent")
    );
    assert!(local.step(0.0).is_err());
    assert_eq!(local.snapshot(), snapshot);
    check_snapshot(&mut stream, &local);
    let result = local.step(0.05).unwrap();
    assert_eq!((result.to_tick, result.state_version), (2, 5));
    assert_eq!(
        request(&mut stream, step.clone()),
        ServerMessage::StepAck { result }
    );
    drop(stream);
    let mut observer = connect_client(addr, "observer", ClientRole::Observer);
    assert!(
        matches!(request(&mut observer, step), ServerMessage::Error { code, halted: false, .. } if code == "ReadOnlyRole")
    );
    check_snapshot(&mut observer, &local);
    let mut stream = connect_client(addr, "reconnected", ClientRole::Controller);
    check_snapshot(&mut stream, &local);
    assert!(matches!(
        request(&mut stream, ClientMessage::Step { dt: Some(0.0) }),
        ServerMessage::Error { halted: true, .. }
    ));
    check_snapshot(&mut observer, &local);
    let ServerMessage::Snapshot { snapshot } = request(&mut stream, ClientMessage::Reset) else {
        panic!("expected reset snapshot")
    };
    assert_eq!(
        (snapshot.tick, snapshot.sim_time, snapshot.state_version),
        (0, 0.0, 0)
    );
    check_snapshot(&mut observer, &OpenDriveSession::new(open_drive_world()));
    server.shutdown();
}

#[test]
fn density_change_takes_effect_before_the_next_tick() {
    let world = open_drive_world();
    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        ..Default::default()
    };
    let server = RunningServer::start_opendrive(config, world).unwrap();
    let mut stream = connect_client(server.local_addr(), "density", ClientRole::Controller);
    let params = movara_core::traffic_model::TrafficModelParams {
        target_vehicle_count: Some(8),
        ..TrafficModelPreset::CarlaTm.default_params()
    };
    write_frame(
        &mut stream,
        &ClientMessage::SetTrafficModel {
            preset: TrafficModelPreset::CarlaTm,
            params: Some(params),
        },
    )
    .unwrap();
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut stream).unwrap(),
        ServerMessage::CommandAck { .. }
    ));
    write_frame(&mut stream, &ClientMessage::GetSnapshot).unwrap();
    let ServerMessage::Snapshot { snapshot } = read_frame(&mut stream).unwrap() else {
        panic!("expected snapshot");
    };
    assert_eq!(snapshot.tick, 0);
    assert_eq!(
        snapshot
            .entities
            .iter()
            .filter(|e| matches!(
                e.kind,
                EntityKind::EgoVehicle | EntityKind::BackgroundVehicle
            ))
            .count(),
        8
    );
    server.shutdown();
}

#[test]
fn remote_sudden_cross_is_visible_in_the_shared_snapshot() {
    let server = test_server();
    let mut stream = connect_client(server.local_addr(), "controller", ClientRole::Controller);
    write_frame(&mut stream, &ClientMessage::TriggerSuddenCross).unwrap();
    assert_eq!(
        read_frame::<_, ServerMessage>(&mut stream).unwrap(),
        ServerMessage::SuddenCrossTriggered { triggered: true }
    );
    write_frame(&mut stream, &ClientMessage::GetSnapshot).unwrap();
    let ServerMessage::Snapshot { snapshot } = read_frame(&mut stream).unwrap() else {
        panic!("expected snapshot");
    };
    assert!(snapshot.entities.iter().any(|entity| matches!(
        entity.pedestrian_behavior,
        Some(PedestrianBehaviorState::SuddenCross { .. })
    )));
    server.shutdown();
}

#[test]
fn critical_driver_disconnect_halts_server() {
    let server = test_server();
    let addr = server.local_addr();

    let observer = connect_client(addr, "observer", ClientRole::Observer);
    {
        let driver = connect_client(addr, "ego-driver", ClientRole::CriticalDriver);
        drop(driver);
    }
    let mut observer = observer;
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        write_frame(&mut observer, &ClientMessage::Step { dt: None }).unwrap();
        match read_frame::<_, ServerMessage>(&mut observer).unwrap() {
            ServerMessage::Error {
                halted: true,
                message,
                ..
            } => {
                assert!(message.contains("critical driver disconnected"));
                break;
            }
            ServerMessage::Error {
                halted: false,
                code,
                ..
            } if code == "ReadOnlyRole" => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "driver disconnect did not halt the session"
                );
            }
            response => panic!("unexpected observer response: {response:?}"),
        }
    }
    server.shutdown();
}

#[test]
fn observer_can_read_but_cannot_modify_the_world() {
    let server = test_server();
    let addr = server.local_addr();
    let mut observer = connect_client(addr, "observer", ClientRole::Observer);
    let mut controller = connect_client(addr, "controller", ClientRole::Controller);

    for request in [
        ClientMessage::Step { dt: None },
        ClientMessage::SetPaused { paused: false },
        ClientMessage::Reset,
        ClientMessage::SubmitCommand {
            command: Command::ClearContact {
                entity_id: EntityId(999_999),
            },
        },
    ] {
        write_frame(&mut observer, &request).expect("send observer command");
        assert!(matches!(
            read_frame::<_, ServerMessage>(&mut observer).expect("read rejection"),
            ServerMessage::Error { code, halted: false, .. } if code == "ReadOnlyRole"
        ));
    }

    write_frame(&mut observer, &ClientMessage::GetMap).expect("request map");
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut observer).expect("read map"),
        ServerMessage::OpenDriveMap { .. }
    ));
    write_frame(&mut observer, &ClientMessage::GetSnapshot).expect("request snapshot");
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut observer).expect("read snapshot"),
        ServerMessage::Snapshot { snapshot } if snapshot.tick == 0
    ));
    write_frame(&mut controller, &ClientMessage::Step { dt: None }).expect("step controller");
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut controller).expect("read step"),
        ServerMessage::StepAck { result } if result.to_tick == 1
    ));
    server.shutdown();
}

#[test]
fn remote_environment_and_hazard_commands() {
    let server = test_server();
    let addr = server.local_addr();
    let mut driver = connect_client(addr, "ego-driver", ClientRole::CriticalDriver);
    let mut controller = connect_client(addr, "test-controller", ClientRole::Controller);
    let mut observer = connect_client(addr, "observer", ClientRole::Observer);
    let request = |stream: &mut TcpStream, message: ClientMessage| -> ServerMessage {
        write_frame(stream, &message).expect("write request");
        read_frame(stream).expect("read response")
    };
    let snapshot = |stream: &mut TcpStream| {
        let ServerMessage::Snapshot { snapshot } = request(stream, ClientMessage::GetSnapshot)
        else {
            panic!("expected world snapshot");
        };
        snapshot
    };

    let rain = EnvironmentState::from_params(
        25.0,
        110.0,
        Precipitation::Rain { intensity: 0.5 },
        320.0,
        0.8,
        0.6,
        0.0,
    )
    .expect("create rain environment");
    assert!(matches!(
        request(
            &mut driver,
            ClientMessage::SetEnvironment { environment: rain }
        ),
        ServerMessage::CommandAck { .. }
    ));
    let position = Vec3::new(20.0, 15.0, 0.0);
    let ServerMessage::HazardSpawned { id: cone } = request(
        &mut driver,
        ClientMessage::SpawnHazard {
            kind: HazardKind::Cone,
            position,
            yaw: 0.0,
        },
    ) else {
        panic!("expected cone ID");
    };
    let ServerMessage::HazardSpawned { id: cargo } = request(
        &mut controller,
        ClientMessage::SpawnHazardAheadOfEgo {
            kind: HazardKind::FallenCargo,
            distance_m: 15.0,
        },
    ) else {
        panic!("expected cargo ID");
    };
    assert_ne!(cone, cargo);

    let state = snapshot(&mut driver);
    assert_eq!(state, snapshot(&mut controller));
    assert_eq!(state, snapshot(&mut observer));
    assert_eq!(state.environment, rain);
    assert_eq!(state.hazards.len(), 2);
    assert_eq!(
        (
            state.hazards[0].id,
            state.hazards[0].kind,
            state.hazards[0].pose.position
        ),
        (cone, HazardKind::Cone, position)
    );
    let ego = state
        .entities
        .iter()
        .find(|entity| entity.kind == EntityKind::EgoVehicle)
        .expect("ego vehicle");
    let cargo_position = state.hazards[1].pose.position;
    assert_eq!(state.hazards[1].id, cargo);
    assert!((cargo_position.x - ego.pose.position.x - 15.0 * ego.pose.yaw.cos()).abs() < 1e-9);
    assert!((cargo_position.y - ego.pose.position.y - 15.0 * ego.pose.yaw.sin()).abs() < 1e-9);

    for message in [
        ClientMessage::SetEnvironment {
            environment: EnvironmentState::clear(),
        },
        ClientMessage::SpawnHazard {
            kind: HazardKind::Debris,
            position,
            yaw: 0.0,
        },
        ClientMessage::SpawnHazardAheadOfEgo {
            kind: HazardKind::Cone,
            distance_m: 15.0,
        },
        ClientMessage::ClearHazards,
    ] {
        assert!(matches!(
            request(&mut observer, message),
            ServerMessage::Error { code, halted: false, .. } if code == "ReadOnlyRole"
        ));
    }
    assert_eq!(snapshot(&mut observer), state);
    assert!(matches!(
        request(&mut controller, ClientMessage::ClearHazards),
        ServerMessage::CommandAck { .. }
    ));
    let cleared = snapshot(&mut observer);
    assert!(cleared.hazards.is_empty());
    assert_eq!(cleared.environment, rain);
    assert_eq!(cleared, snapshot(&mut driver));
    server.shutdown();
}

#[test]
fn remote_signal_controls_update_the_shared_snapshot() {
    use movara_core::{
        JunctionPhase, JunctionSignalOverride, JunctionTiming, SignalControlStrategy,
        SignalControllerConfig,
    };

    let world = open_drive_world();
    let junction_id = world.junction_signals()[0].junction_id;
    let server = RunningServer::start_opendrive(
        ServerConfig {
            bind_addr: "127.0.0.1:0".into(),
            ..Default::default()
        },
        world,
    )
    .unwrap();
    let mut controller = connect_client(server.local_addr(), "signals", ClientRole::Controller);
    let mut observer = connect_client(server.local_addr(), "observer", ClientRole::Observer);
    let config = SignalControllerConfig {
        strategy: SignalControlStrategy::MaxPressure,
        ..Default::default()
    };
    let timing = JunctionTiming {
        yellow_s: 2.0,
        ..Default::default()
    };
    for message in [
        ClientMessage::SetSignalController { config },
        ClientMessage::SetJunctionSignal {
            junction_id,
            timing,
            override_mode: JunctionSignalOverride::HoldNorthSouthGreen,
        },
        ClientMessage::AdvanceJunctionSignalPhase { junction_id },
    ] {
        write_frame(&mut controller, &message).unwrap();
        assert!(matches!(
            read_frame(&mut controller).unwrap(),
            ServerMessage::CommandAck { .. }
        ));
    }
    write_frame(&mut observer, &ClientMessage::GetSnapshot).unwrap();
    let ServerMessage::Snapshot { snapshot } = read_frame(&mut observer).unwrap() else {
        panic!("expected snapshot");
    };
    assert_eq!(snapshot.signal_controller, config);
    let junction = &snapshot.junction_signals[0];
    assert_eq!(junction.timing, timing);
    assert_eq!(junction.phase, JunctionPhase::NorthSouthYellow);
    assert_eq!(junction.remaining_s, Some(2.0));
    assert_eq!(junction.north_south, snapshot.signals.north_south);
    assert_eq!(junction.east_west, snapshot.signals.east_west);
}

#[test]
fn scenario_rejects_misspelled_and_invalid_settings_before_listening() {
    use movara_server::ScenarioConfig;
    for (json, field) in [
        (r#"{"enviroment":{}}"#, "enviroment"),
        (r#"{"environment":{"visiblity":350}}"#, "visiblity"),
        (r#"{"hazards":[{"heading":0.25}]}"#, "heading"),
        (r#"{"signal_controller":{"stratgy":"Actuated"}}"#, "stratgy"),
    ] {
        let error = serde_json::from_str::<ScenarioConfig>(json).unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
    for (json, field) in [
        (r#"{"signal_controller":{"min_green_s":-1}}"#, "min_green_s"),
        (r#"{"dt":0}"#, "dt"),
    ] {
        let scenario = serde_json::from_str(json).unwrap();
        let config = ServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            ..Default::default()
        };
        match RunningServer::start_with_scenario(config, scenario, network()) {
            Err(error) => {
                assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
                assert!(error.to_string().contains(field), "{error}");
            }
            Ok(server) => {
                server.shutdown();
                panic!("invalid scenario accepted: {json}");
            }
        }
    }
}

#[test]
fn scenario_file_and_tcp_event_commands_share_the_same_registry() {
    let event = |id: &str| {
        serde_json::json!({
            "id": id, "trigger": "Manual", "target": { "role": "WorldLocation" },
            "action": { "WeatherTransition": { "target": EnvironmentState::default(), "transition_s":0.0 } }
        })
    };
    let scenario = serde_json::from_value(
        serde_json::json!({"dt":0.05,"traffic_model":"Krauss","events":[event("from_file")]}),
    )
    .unwrap();
    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        ..Default::default()
    };
    let server = RunningServer::start_with_scenario(config, scenario, network()).unwrap();
    let mut stream = connect_client(server.local_addr(), "events", ClientRole::Controller);
    for message in [
        serde_json::json!({"register_scenario_events":{"events":[event("cancelled")]}}),
        serde_json::json!({"trigger_scenario_event_now":{"event_id":"cancelled"}}),
        serde_json::json!({"cancel_scenario_event":{"event_id":"cancelled"}}),
        serde_json::json!({"trigger_scenario_event_now":{"event_id":"from_file"}}),
    ] {
        write_frame(&mut stream, &message).unwrap();
        assert!(matches!(
            read_frame::<_, ServerMessage>(&mut stream).unwrap(),
            ServerMessage::CommandAck { .. }
        ));
    }
    write_frame(&mut stream, &ClientMessage::Step { dt: None }).unwrap();
    let ServerMessage::StepAck { result } = read_frame(&mut stream).unwrap() else {
        panic!("expected step")
    };
    assert!(matches!(&result.events[..], [
        movara_core::DomainEvent::ScenarioEventTriggered { event_id:triggered,.. },
        movara_core::DomainEvent::ScenarioEventCompleted { event_id:completed },
    ] if triggered=="from_file" && completed=="from_file"));
    write_frame(&mut stream, &ClientMessage::GetSnapshot).unwrap();
    let ServerMessage::Snapshot { snapshot } = read_frame(&mut stream).unwrap() else {
        panic!("expected snapshot")
    };
    assert_eq!(snapshot.events, result.events);
    assert_eq!(result.dt, 0.05);
    write_frame(&mut stream, &ClientMessage::Reset).unwrap();
    let ServerMessage::Snapshot { snapshot } = read_frame(&mut stream).unwrap() else {
        panic!("expected reset");
    };
    assert_eq!((snapshot.tick, snapshot.sim_time), (0, 0.0));
    assert!(snapshot.events.is_empty());
    for (event_id, registered) in [("from_file", true), ("cancelled", false)] {
        write_frame(
            &mut stream,
            &ClientMessage::TriggerScenarioEventNow {
                event_id: event_id.into(),
            },
        )
        .unwrap();
        let reply: ServerMessage = read_frame(&mut stream).unwrap();
        if registered {
            assert!(matches!(reply, ServerMessage::CommandAck { .. }));
        } else {
            assert!(
                matches!(reply,ServerMessage::Error {code, halted:false,..} if code=="InvalidScenarioEvent")
            );
        }
    }
    server.shutdown();
}
