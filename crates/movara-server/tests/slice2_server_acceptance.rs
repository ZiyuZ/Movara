//! Slice 2 acceptance tests for `movara-server`.

use std::net::TcpStream;
use std::time::Duration;

use movara_core::{Command, EntityId, EntityKind, PedestrianBehaviorState, Vec2};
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

#[test]
fn multi_client_shared_world_and_hard_abort() {
    let server = RunningServer::start(ServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        realtime: false,
        ..ServerConfig::default()
    })
    .expect("start server");
    let addr = server.local_addr();

    let mut godot_like = connect_client(addr, "godot-client", ClientRole::Controller);
    let mut python_like = connect_client(addr, "python-client", ClientRole::Controller);

    // Client A reads initial snapshot
    write_frame(&mut godot_like, &ClientMessage::GetSnapshot).expect("get snapshot");
    let ServerMessage::Snapshot { snapshot: snap0 } = read_frame(&mut godot_like).expect("snap")
    else {
        panic!("expected Snapshot");
    };
    let ped_id = snap0
        .entities
        .iter()
        .find(|e| e.kind == EntityKind::Pedestrian)
        .expect("has pedestrian")
        .id;

    // Client B injects jaywalk command and advances one step
    write_frame(
        &mut python_like,
        &ClientMessage::SubmitCommand {
            command: Command::TriggerPedestrianJaywalk {
                entity_id: ped_id,
                target: Vec2::new(0.0, 0.0),
                speed: 2.2,
            },
        },
    )
    .expect("send jaywalk");
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut python_like).expect("ack"),
        ServerMessage::CommandAck { .. }
    ));

    write_frame(&mut python_like, &ClientMessage::Step { dt: None }).expect("send step");
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut python_like).expect("step ack"),
        ServerMessage::StepAck { .. }
    ));

    // Client A sees updated tick and jaywalking pedestrian immediately
    write_frame(&mut godot_like, &ClientMessage::GetSnapshot).expect("get snapshot");
    let ServerMessage::Snapshot { snapshot: snap1 } = read_frame(&mut godot_like).expect("snap1")
    else {
        panic!("expected Snapshot");
    };
    assert_eq!(snap1.tick, 1);
    let ped_after = snap1
        .entities
        .iter()
        .find(|e| e.id == ped_id)
        .expect("ped exists");
    assert!(matches!(
        ped_after.pedestrian_behavior,
        Some(PedestrianBehaviorState::Jaywalking { .. })
    ));

    // Hard-abort on invalid command (unknown entity ID)
    write_frame(
        &mut python_like,
        &ClientMessage::SubmitCommand {
            command: Command::ClearContact {
                entity_id: EntityId(999_999),
            },
        },
    )
    .expect("send bad cmd");
    let err_msg: ServerMessage = read_frame(&mut python_like).expect("read error");
    assert!(matches!(err_msg, ServerMessage::Error { halted: true, .. }));

    // Subsequent Step while faulted must remain rejected until Reset
    write_frame(&mut godot_like, &ClientMessage::Step { dt: None }).expect("step while halted");
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut godot_like).expect("halted error"),
        ServerMessage::Error { halted: true, .. }
    ));

    // Reset clears fault and restores tick 0
    write_frame(&mut godot_like, &ClientMessage::Reset).expect("send reset");
    let ServerMessage::Snapshot {
        snapshot: reset_snap,
    } = read_frame(&mut godot_like).expect("reset snap")
    else {
        panic!("expected Snapshot after Reset");
    };
    assert_eq!(reset_snap.tick, 0);

    server.shutdown();
}

#[test]
fn critical_driver_disconnect_halts_server() {
    let server = RunningServer::start(ServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        realtime: false,
        ..ServerConfig::default()
    })
    .expect("start server");
    let addr = server.local_addr();

    let observer = connect_client(addr, "observer", ClientRole::Observer);
    {
        let driver = connect_client(addr, "ego-driver", ClientRole::CriticalDriver);
        drop(driver);
    }
    // Give server thread a brief moment to detect EOF
    std::thread::sleep(Duration::from_millis(80));

    let mut observer = observer;
    write_frame(&mut observer, &ClientMessage::Step { dt: None }).expect("step after disconnect");
    assert!(matches!(
        read_frame::<_, ServerMessage>(&mut observer).expect("halted error"),
        ServerMessage::Error { halted: true, .. }
    ));

    server.shutdown();
}

#[test]
fn observer_can_read_but_cannot_modify_the_world() {
    let server = RunningServer::start(ServerConfig {
        bind_addr: "127.0.0.1:0".to_owned(),
        ..ServerConfig::default()
    })
    .expect("start server");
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
        ServerMessage::Map { .. }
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
