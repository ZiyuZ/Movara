//! Shared road network session tests for `movara-server`.

use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use movara_core::*;
use movara_server::protocol::{read_frame, write_frame};
use movara_server::{
    ClientMessage as Request, ClientRole, RunningServer, ServerConfig, ServerMessage as Reply,
};

fn connect_client(addr: std::net::SocketAddr, name: &str, role: ClientRole) -> TcpStream {
    let mut stream = TcpStream::connect(addr).expect("connect to movara-server");
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    write_frame(
        &mut stream,
        &Request::Hello {
            client_name: name.to_owned(),
            role,
        },
    )
    .expect("send hello");
    let welcome: Reply = read_frame(&mut stream).expect("read welcome");
    assert!(matches!(
        welcome,
        Reply::Welcome {
            protocol_version: 2,
            ..
        }
    ));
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
    RoadNetwork::from_xodr(&map, 2.5).unwrap()
}

fn world(map: Arc<CompiledMap>) -> World {
    World::from_compiled_map(
        map,
        WorldConfig {
            target_vehicle_count: 3,
            target_pedestrian_count: Some(4),
            target_cyclist_count: Some(0),
            traffic_model: TrafficModelPreset::MovaraNative,
            ..Default::default()
        },
        42,
    )
    .unwrap()
}
fn start(realtime: bool) -> RunningServer {
    RunningServer::start(
        ServerConfig {
            bind_addr: "127.0.0.1:0".into(),
            realtime,
            ..Default::default()
        },
        world(Arc::new(CompiledMap::new(network()).unwrap())),
    )
    .unwrap()
}
fn request(stream: &mut TcpStream, message: Request) -> Reply {
    write_frame(stream, &message).unwrap();
    read_frame(stream).unwrap()
}
fn snapshot(stream: &mut TcpStream) -> WorldSnapshot {
    let Reply::Snapshot { snapshot } = request(stream, Request::GetSnapshot) else {
        panic!("expected snapshot")
    };
    snapshot
}
fn submit(stream: &mut TcpStream, command: Command) -> CommandResult {
    let response = request(stream, Request::SubmitCommand { command });
    let Reply::CommandAck { result } = response else {
        panic!("rejected command {response:?}")
    };
    result
}
fn step(stream: &mut TcpStream) -> StepResult {
    let response = request(stream, Request::Step { dt: None });
    let Reply::StepAck { result } = response else {
        panic!("step failed {response:?}")
    };
    result
}

#[test]
fn independent_worlds_and_tcp_reset_replay_full_snapshots() {
    let server = start(false);
    let mut client = connect_client(server.local_addr(), "controller", ClientRole::Controller);
    let initial = snapshot(&mut client);
    assert!(!initial.entities.is_empty());
    let mut first_run = Vec::new();
    let map = Arc::new(CompiledMap::new(network()).unwrap());
    let entity_id = initial.entities[1].id;
    for run in 0..2 {
        let mut local = Session::new(world(map.clone()));
        assert!(Arc::ptr_eq(&map, local.traffic().compiled_map()));
        assert_eq!(local.snapshot(), initial);
        assert_eq!(snapshot(&mut client), initial);
        for tick in 0..160 {
            let command = match tick {
                1 => Some(Command::SetEgoControlMode {
                    entity_id,
                    mode: ControlMode::ExternalControl,
                }),
                2 => Some(Command::SetEgoControl {
                    entity_id,
                    control: EgoControl {
                        throttle: 0.6,
                        steer: 0.12,
                        ..Default::default()
                    },
                }),
                10 => Some(Command::SetEgoControl {
                    entity_id,
                    control: EgoControl {
                        brake: 1.,
                        ..Default::default()
                    },
                }),
                12 => Some(Command::SetEnvironment {
                    environment: EnvironmentState::from_presets("Rain", "Morning").unwrap(),
                }),
                35 => Some(Command::SpawnHazard {
                    kind: HazardKind::Cone,
                    position: Vec3::new(100., -1., 0.),
                    yaw: 0.,
                }),
                73 => Some(Command::SetTrafficModel {
                    preset: TrafficModelPreset::Krauss,
                    params: None,
                }),
                _ => None,
            };
            if let Some(command) = command {
                assert_eq!(
                    local.submit_command(command.clone()).unwrap(),
                    submit(&mut client, command)
                );
            }
            assert_eq!(step(&mut client), local.step(0.02).unwrap());
            let frame = snapshot(&mut client);
            if tick == 9 || tick == 159 {
                let car = frame.entities.iter().find(|v| v.id == entity_id).unwrap();
                assert_eq!(car.kind, EntityKind::EgoVehicle);
                assert_eq!(car.control_mode, ControlMode::ExternalControl);
                if tick == 9 {
                    assert!(
                        car.steering_angle > 0.
                            && car.angular_velocity.z > 0.
                            && car.speed > initial.entities[1].speed
                    );
                } else {
                    assert!(car.brake_light && car.speed == 0.);
                }
            }
            assert_eq!(frame, local.snapshot(), "TCP and local tick {tick}");
            if run == 0 {
                first_run.push(frame);
            } else {
                assert_eq!(first_run[tick], frame, "reset tick {tick}");
            }
        }
        assert!(!snapshot(&mut client).hazards.is_empty());
        assert_eq!(
            request(&mut client, Request::Reset),
            Reply::Snapshot {
                snapshot: initial.clone()
            }
        );
    }
}

#[test]
fn controllers_serialize_steps_and_observers_cannot_mutate() {
    let server = start(false);
    let addr = server.local_addr();
    let mut a = connect_client(addr, "A", ClientRole::Controller);
    let mut b = connect_client(addr, "B", ClientRole::Controller);
    let mut observer = connect_client(addr, "watch", ClientRole::Observer);
    let before = snapshot(&mut observer);
    assert!(
        matches!(request(&mut observer,Request::GetNetworkView),Reply::NetworkView{view} if view==network().view)
    );
    assert!(
        matches!(request(&mut observer,Request::GetMap),Reply::Map{network:net} if net==network())
    );
    for msg in [
        Request::Reset,
        Request::SetPaused { paused: false },
        Request::SubmitCommand {
            command: Command::ClearHazards,
        },
        Request::Step { dt: None },
    ] {
        assert!(
            matches!(request(&mut observer,msg),Reply::Error{code,halted:false,..} if code=="ReadOnlyRole")
        );
        assert_eq!(snapshot(&mut observer), before);
    }
    let gate = std::sync::Barrier::new(2);
    let race = |socket: &mut TcpStream| {
        gate.wait();
        (0..25).map(|_| step(socket).to_tick).collect::<Vec<_>>()
    };
    let mut ticks = std::thread::scope(|scope| {
        let left = scope.spawn(|| race(&mut a));
        let mut right = race(&mut b);
        right.extend(left.join().unwrap());
        right
    });
    ticks.sort_unstable();
    assert_eq!(ticks, (1..=50).collect::<Vec<_>>());
    assert_eq!(snapshot(&mut observer).tick, 50);
    let rain = EnvironmentState::from_presets("Rain", "Night").unwrap();
    assert_eq!(
        submit(&mut a, Command::SetEnvironment { environment: rain }).state_version,
        51
    );
    assert_eq!(snapshot(&mut b).environment, rain);
    drop(a);
    assert_eq!(step(&mut b).to_tick, 51);
    assert_eq!(snapshot(&mut observer), snapshot(&mut b));
}

#[test]
fn malformed_observer_and_controller_frames_leave_the_clock_intact() {
    use std::io::Write;

    let server = start(false);
    let mut owner = connect_client(server.local_addr(), "clock", ClientRole::Controller);
    for role in [ClientRole::Observer, ClientRole::Controller] {
        let before = snapshot(&mut owner);
        let mut peer = connect_client(server.local_addr(), "other", role);
        let duplicate = Request::Hello {
            client_name: "new".into(),
            role: ClientRole::CriticalDriver,
        };
        assert!(matches!(
            request(&mut peer, duplicate),
            Reply::Error { halted: false, .. }
        ));
        peer.write_all(&0u32.to_be_bytes()).unwrap();
        assert!(
            matches!(read_frame::<_, Reply>(&mut peer).unwrap(), Reply::Error { code, halted: false, .. } if code=="ProtocolError")
        );
        assert_eq!(snapshot(&mut owner), before);
        assert_eq!(step(&mut owner).to_tick, before.tick + 1);
    }
}

#[test]
fn critical_disconnect_freezes_all_controllers_until_reset() {
    let server = start(false);
    let mut a = connect_client(server.local_addr(), "A", ClientRole::Controller);
    let mut b = connect_client(server.local_addr(), "B", ClientRole::Controller);
    let initial = snapshot(&mut b);
    step(&mut a);
    drop(connect_client(
        server.local_addr(),
        "driver",
        ClientRole::CriticalDriver,
    ));
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match request(&mut a, Request::SetPaused { paused: true }) {
            Reply::Error {
                halted: true,
                message,
                ..
            } => {
                assert!(message.contains("critical driver disconnected"));
                break;
            }
            Reply::Snapshot { .. } => assert!(Instant::now() < deadline),
            other => panic!("unexpected reply {other:?}"),
        }
    }
    assert!(matches!(
        request(&mut b, Request::Step { dt: None }),
        Reply::Error { halted: true, .. }
    ));
    assert_eq!(snapshot(&mut a).tick, 1);
    assert_eq!(
        request(&mut b, Request::Reset),
        Reply::Snapshot { snapshot: initial }
    );
    assert_eq!(step(&mut a).to_tick, 1);
}

#[test]
fn realtime_pause_is_observable_and_resume_advances_the_same_clock() {
    let server = start(true);
    let mut control = connect_client(server.local_addr(), "clock", ClientRole::Controller);
    let mut observer = connect_client(server.local_addr(), "observer", ClientRole::Observer);
    let wait_for = |observer: &mut TcpStream, tick| {
        let deadline = Instant::now() + Duration::from_secs(3);
        while snapshot(observer).tick <= tick {
            assert!(Instant::now() < deadline, "realtime clock stalled");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait_for(&mut observer, 0);
    let Reply::Snapshot { snapshot: paused } =
        request(&mut control, Request::SetPaused { paused: true })
    else {
        panic!("pause rejected")
    };
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(snapshot(&mut observer), paused);
    assert_eq!(step(&mut control).to_tick, paused.tick + 1);
    assert!(matches!(
        request(&mut control, Request::SetPaused { paused: false }),
        Reply::Snapshot { .. }
    ));
    wait_for(&mut observer, paused.tick + 1);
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
    let initial = snapshot(&mut stream);
    submit(
        &mut stream,
        Command::RegisterScenarioEvents {
            events: vec![serde_json::from_value(event("runtime")).unwrap()],
        },
    );
    let trigger = |id: &str| Command::TriggerScenarioEventNow {
        event_id: id.into(),
    };
    submit(&mut stream, trigger("runtime"));
    let result = step(&mut stream);
    assert_eq!(result.dt, 0.05);
    assert!(result.events.iter().any(
        |e| matches!(e,DomainEvent::ScenarioEventTriggered{event_id,..} if event_id=="runtime")
    ));
    assert_eq!(
        request(&mut stream, Request::Reset),
        Reply::Snapshot {
            snapshot: initial.clone()
        }
    );
    assert!(matches!(
        request(
            &mut stream,
            Request::SubmitCommand {
                command: trigger("runtime")
            }
        ),
        Reply::Error { halted: false, .. }
    ));
    assert_eq!(snapshot(&mut stream), initial);
    submit(&mut stream, trigger("from_file"));
    assert!(step(&mut stream).events.iter().any(
        |e| matches!(e,DomainEvent::ScenarioEventTriggered{event_id,..} if event_id=="from_file")
    ));
}
