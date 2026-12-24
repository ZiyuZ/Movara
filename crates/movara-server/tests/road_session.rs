//! End-to-end HTTP and WebSocket sessions over real loopback connections.
use futures_util::{SinkExt, StreamExt};
use movara_core::*;
use movara_server::{Host, Mode};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

async fn host() -> String {
    let app = Host::new(Mode::Lockstep, 0.02, Default::default())
        .unwrap()
        .router(None);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}/api")
}

async fn http(request: reqwest::RequestBuilder) -> Value {
    request
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn connect(url: &str, role: &str) -> Socket {
    let ws = url.replacen("http", "ws", 1);
    connect_async(format!("{ws}/ws?role={role}"))
        .await
        .unwrap()
        .0
}

async fn read(client: &mut Socket) -> Value {
    let frame = timeout(Duration::from_secs(5), client.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    serde_json::from_str(frame.to_text().unwrap()).unwrap()
}

async fn send(client: &mut Socket, message: Value) {
    client
        .send(Message::text(message.to_string()))
        .await
        .unwrap();
}

async fn request(client: &mut Socket, message: Value) -> Value {
    send(client, message).await;
    read(client).await
}

fn snapshot(frame: &Value) -> WorldSnapshot {
    serde_json::from_value(frame["snapshot"].clone()).unwrap()
}

const XODR: &str = r#"<OpenDRIVE><header revMajor="1" revMinor="8"/>
        <road id="1" length="180" junction="-1">
        <planView><geometry s="0" x="0" y="0" hdg="0" length="180"><line/></geometry></planView>
        <lanes><laneSection s="0">
        <left><lane id="1" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane></left>
        <right><lane id="-1" type="driving">
        <width sOffset="0" a="3.5" b="0" c="0" d="0"/>
        </lane><lane id="-2" type="sidewalk"><width sOffset="0" a="2.5" b="0" c="0" d="0"/></lane>
        </right></laneSection></lanes>
        <signals><signal id="1" dynamic="yes" s="178" t="0" zOffset="0" orientation="+" type="1000001"/></signals>
        </road></OpenDRIVE>"#;

#[tokio::test]
async fn independent_worlds_and_ws_reset_replay_full_snapshots() {
    let api = host().await;
    let http_client = reqwest::Client::new();
    let project = http(
        http_client
            .post(format!("{api}/projects"))
            .json(&json!({"xodr":XODR})),
    )
    .await;
    let config = WorldConfig {
        target_vehicle_count: 3,
        target_pedestrian_count: Some(4),
        target_cyclist_count: Some(0),
        traffic_model: TrafficModelPreset::MovaraNative,
        ..Default::default()
    };
    let start = http(
        http_client
            .post(format!("{api}/sessions"))
            .json(&json!({"project_id":project["project_id"],"scenario":{"world":config}})),
    )
    .await;
    let url = format!("{api}/sessions/{}", start["session_id"].as_str().unwrap());
    let mut client = connect(&url, "controller").await;
    let initial = snapshot(&read(&mut client).await);
    assert_eq!(initial, snapshot(&start));
    let mut run_id = start["run_id"].clone();
    let mut first_run = Vec::new();
    let network = RoadNetwork::from_xodr(&parse_xodr(XODR).unwrap(), 2.5).unwrap();
    let map = Arc::new(CompiledMap::new(network).unwrap());
    let entity_id = initial.entities[1].id;
    for run in 0..2 {
        let mut local = Session::new(World::from_compiled_map(map.clone(), config, 42).unwrap());
        assert!(Arc::ptr_eq(&map, local.traffic().compiled_map()));
        assert_eq!(local.snapshot(), initial);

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
                let reply = request(
                    &mut client,
                    json!({"run_id":run_id,"type":"SubmitCommand","command":command}),
                )
                .await;
                assert_eq!(
                    reply["result"],
                    json!(local.submit_command(command).unwrap())
                );
            }
            local.step(0.02).unwrap();
            let frame =
                snapshot(&request(&mut client, json!({"run_id":run_id,"type":"Step"})).await);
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
            assert_eq!(frame, local.snapshot(), "WS and local tick {tick}");
            if run == 0 {
                first_run.push(frame);
            } else {
                assert_eq!(first_run[tick], frame, "reset tick {tick}");
            }
        }

        assert!(!local.snapshot().hazards.is_empty());
        let reset = request(&mut client, json!({"run_id":run_id,"type":"Reset"})).await;
        assert_eq!(reset["type"], "Reset");
        assert_ne!(reset["run_id"], run_id);
        run_id = reset["run_id"].clone();
        assert_eq!(snapshot(&reset), initial);
    }
}
#[tokio::test]
async fn shared_clock_read_only_isolation_and_critical_driver_recovery() {
    let api = host().await;
    let c = reqwest::Client::new();
    let health = http(c.get(format!("{api}/health"))).await;
    assert_eq!(health["projects"], 0);
    assert_eq!(health["sessions"], 0);
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/maps/HarborAvenue.movara.json"
    );
    let project = http(
        c.post(format!("{api}/projects"))
            .json(&json!({"path":path})),
    )
    .await;
    let id = project["project_id"].as_str().unwrap();
    let path = format!("{api}/projects/{id}");
    let view = http(c.get(format!("{path}/network-view"))).await;
    assert!(!view["road_surfaces"].as_array().unwrap().is_empty());
    let create = |scenario| {
        c.post(format!("{api}/sessions"))
            .json(&json!({"project_id":id,"scenario":scenario}))
    };
    for invalid in [
        json!({"enviroment":{}}),
        json!({"world":{"cruise_speed_mps":-1}}),
        json!({"signal_controller":{"min_green_s":-1}}),
    ] {
        let response = create(invalid).send().await.unwrap();
        assert!(response.status().is_client_error());
    }
    let event = |id: &str| {
        json!({
            "id":id,"trigger":"Manual","target":{"role":"WorldLocation"},
            "action":{"WeatherTransition":{"target":EnvironmentState::clear(),"transition_s":0.0}}
        })
    };
    let first = http(create(
        json!({"events":[event("initial")],"environment":{"weather":"Rain","sun":"Morning"},
        "hazards":[{"kind":"Cone","position":Vec3::ZERO,"yaw":0.0}]}),
    ))
    .await;
    let initial = snapshot(&first);
    assert_eq!(initial.hazards.len(), 1);
    assert_eq!(
        initial.environment,
        EnvironmentState::from_presets("Rain", "Morning").unwrap()
    );
    let url = format!("{api}/sessions/{}", first["session_id"].as_str().unwrap());
    assert_eq!(c.delete(path).send().await.unwrap().status(), 204);
    let mut a = connect(&url, "controller").await;
    let mut b = connect(&url, "controller").await;
    let mut observer = connect(&url, "observer").await;
    for client in [&mut a, &mut b, &mut observer] {
        assert_eq!(snapshot(&read(client).await), initial);
    }
    let run = &first["run_id"];
    let step = json!({"type":"Step","dt":0.02,"run_id":run});
    for denied in [
        step.clone(),
        json!({"type":"Reset","run_id":run}),
        json!({"type":"SubmitCommand","command":"ClearHazards","run_id":run}),
    ] {
        assert_eq!(request(&mut observer, denied).await["type"], "Error");
    }
    tokio::join!(send(&mut a, step.clone()), send(&mut b, step.clone()));
    for tick in 1..=2 {
        let frame = read(&mut a).await;
        assert_eq!(frame["tick"], tick);
        assert_eq!(read(&mut b).await, frame);
        assert_eq!(read(&mut observer).await, frame);
    }
    for client in [&mut b, &mut observer] {
        client.send(Message::text("{")).await.unwrap();
        assert_eq!(read(client).await["type"], "Error");
        client.close(None).await.unwrap();
    }
    let command = |run: &Value, command: Value| json!({"type":"SubmitCommand","command":command,"run_id":run});
    let trigger =
        |run: &Value, id: &str| command(run, json!({"TriggerScenarioEventNow":{"event_id":id}}));
    let add = json!({"RegisterScenarioEvents":{"events":[event("temporary")]}});
    assert_eq!(request(&mut a, command(run, add)).await["tick"], 2);
    let mut driver = connect(&url, "critical_driver").await;
    assert_eq!(read(&mut driver).await["tick"], 2);
    driver.close(None).await.unwrap();
    let fault = read(&mut a).await;
    assert_eq!(fault["type"], "Faulted");
    assert_eq!(request(&mut a, step.clone()).await["type"], "Error");
    assert_eq!(
        request(&mut a, trigger(run, "temporary")).await["type"],
        "Error"
    );
    assert_eq!(
        snapshot(&request(&mut a, json!({"type":"GetSnapshot"})).await),
        snapshot(&fault)
    );
    let reset = http(c.post(format!("{url}/reset")).json(&json!({"run_id":run}))).await;
    let notice = read(&mut a).await;
    assert_eq!(notice["type"], "Reset");
    assert_eq!(notice["run_id"], reset["run_id"]);
    assert_ne!(notice["run_id"], first["run_id"]);
    assert_eq!(snapshot(&notice), initial);
    let key = uuid::Uuid::new_v4();
    let old_step = json!({"type":"Step","run_id":run,"request_id":key});
    let stale = request(&mut a, old_step).await;
    assert_eq!(stale["type"], "Error");
    assert_eq!(stale["request_id"], json!(key));
    assert_eq!(
        request(&mut a, trigger(&reset["run_id"], "temporary")).await["type"],
        "Error"
    );
    assert_eq!(
        request(&mut a, trigger(&reset["run_id"], "initial")).await["type"],
        "Snapshot"
    );
    let next = snapshot(&request(&mut a, json!({"type":"Step","run_id":reset["run_id"]})).await);
    assert_eq!(next.tick, 1);
    assert!(next.events.iter().any(
        |e| matches!(e,DomainEvent::ScenarioEventTriggered{event_id,..} if event_id=="initial")
    ));
    assert_eq!(c.delete(url).send().await.unwrap().status(), 204);
    assert_eq!(http(c.get(format!("{api}/health"))).await["sessions"], 0);
}

#[tokio::test]
async fn realtime_clock_runs_without_clients_and_pauses_until_resumed() {
    let api = host().await;
    let c = reqwest::Client::new();
    let project = http(
        c.post(format!("{api}/projects"))
            .json(&json!({"xodr":XODR})),
    )
    .await;
    let first = http(
        c.post(format!("{api}/sessions"))
            .json(&json!({"project_id":project["project_id"],"mode":"realtime","dt":0.01})),
    )
    .await;
    let url = format!("{api}/sessions/{}", first["session_id"].as_str().unwrap());
    let mut client = connect(&url, "controller").await;
    let pause = |paused: bool| json!({"type":"SetPaused","paused":paused,"run_id":first["run_id"]});
    send(&mut client, pause(true)).await;
    let stopped = timeout(Duration::from_secs(3), async {
        loop {
            let m = read(&mut client).await;
            if m["paused"] == true {
                break snapshot(&m);
            }
        }
    })
    .await
    .unwrap();
    sleep(Duration::from_millis(50)).await;
    assert_eq!(snapshot(&http(c.get(&url)).await), stopped);
    assert_eq!(request(&mut client, pause(false)).await["paused"], false);
    let next = snapshot(&read(&mut client).await);
    assert_eq!(next.tick, stopped.tick + 1);
    assert_eq!(next.sim_time, stopped.sim_time + 0.01);
    client.close(None).await.unwrap();
    sleep(Duration::from_millis(80)).await;
    assert!(snapshot(&http(c.get(url)).await).tick > next.tick);
}

#[test]
fn documented_scenario_rejects_unknown_fields_at_input_boundaries() {
    let guide = include_str!("../../../docs/zh/core/scenario_events.md");
    let (_, example) = guide.split_once("```json\n").unwrap();
    let (body, _) = example.split_once("\n```").unwrap();
    let mut input: Value = serde_json::from_str(body).unwrap();
    let parse = |value| serde_json::from_value::<movara_server::ScenarioConfig>(value);
    parse(input.clone()).unwrap().validate().unwrap();
    input["signal_controller"] = json!({});
    parse(input.clone()).unwrap().validate().unwrap();
    for path in ["", "/environment", "/hazards/0", "/signal_controller"] {
        let mut bad = input.clone();
        bad.pointer_mut(path).unwrap()["unexpected"] = json!(1);
        assert!(parse(bad).is_err(), "accepted unexpected field at {path}");
    }
}
