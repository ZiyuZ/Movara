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

async fn viewport(url: &str) -> Socket {
    display(
        url,
        "controller",
        "movara.viewport.v1",
        "movara.viewport.v1",
    )
    .await
}

async fn display(url: &str, role: &str, offered: &str, expected: &str) -> Socket {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let ws = url.replacen("http", "ws", 1);
    let mut request = format!("{ws}/ws?role={role}")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("sec-websocket-protocol", offered.parse().unwrap());
    let (socket, response) = connect_async(request).await.unwrap();
    assert_eq!(response.headers()["sec-websocket-protocol"], expected);
    socket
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
async fn ego_radius_follows_selection_without_changing_the_shared_world() {
    let api = host().await;
    let client = reqwest::Client::new();
    let project = http(
        client
            .post(format!("{api}/projects"))
            .json(&json!({"xodr":XODR})),
    )
    .await;
    let config = WorldConfig {
        target_vehicle_count: 3,
        target_pedestrian_count: Some(4),
        target_cyclist_count: Some(0),
        ..Default::default()
    };
    let start = http(client.post(format!("{api}/sessions")).json(&json!({
        "project_id":project["project_id"],"scenario":{"world":config}
    })))
    .await;
    let url = format!("{api}/sessions/{}", start["session_id"].as_str().unwrap());
    let mut controller = connect(&url, "controller&ego_radius_m=1").await;
    let mut observer = connect(&url, "observer").await;
    let mut scoped = connect(&url, "observer&ego_radius_m=1").await;
    let full = snapshot(&start);
    assert_eq!(snapshot(&read(&mut observer).await), full);
    let initial = snapshot(&read(&mut controller).await);
    assert_eq!(snapshot(&read(&mut scoped).await), initial);
    if start["ego_entity_id"].is_null() {
        assert_eq!(initial, full);
    }
    let id = full
        .entities
        .iter()
        .find(|e| e.kind == EntityKind::BackgroundVehicle)
        .unwrap()
        .id;
    let cmd = Command::SetEgoControlMode {
        entity_id: id,
        mode: ControlMode::ExternalControl,
    };
    let run_id = start["run_id"].clone();
    for input in [
        json!({"type":"SubmitCommand","run_id":run_id,"command":cmd}),
        json!({"type":"Step","run_id":run_id}),
        json!({"type":"Step","run_id":run_id}),
    ] {
        let reply = request(&mut controller, input).await;
        let near = snapshot(&reply);
        let all = snapshot(&read(&mut observer).await);
        let limited = read(&mut scoped).await;
        assert!(limited.get("result").is_none());
        assert_eq!(snapshot(&limited), near);
        assert_eq!(all.entities.len(), full.entities.len());
        assert_eq!(near.entities.len(), 1);
        assert_eq!(near.entities[0].id, id);
        let mut expected = all;
        expected.entities.retain(|e| e.id == id);
        assert_eq!(near, expected);
    }
    let current = request(&mut scoped, json!({"type":"GetSnapshot"})).await;
    assert_eq!(snapshot(&current).entities.len(), 1);
    let restored = request(&mut controller, json!({"type":"Reset","run_id":run_id})).await;
    assert_eq!(restored["type"], "Reset");
    assert_eq!(snapshot(&restored), initial);
    assert_eq!(snapshot(&read(&mut scoped).await), initial);
    assert_eq!(snapshot(&read(&mut observer).await), full);
}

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

#[tokio::test]
async fn preview_clocks_wait_for_viewers_and_preserve_operator_pause() {
    let api = host().await;
    let c = reqwest::Client::new();
    let project = http(
        c.post(format!("{api}/projects"))
            .json(&json!({"xodr":XODR})),
    )
    .await;
    let first = http(c.post(format!("{api}/sessions")).json(&json!({
        "project_id":project["project_id"], "mode":"realtime", "dt":0.01,
        "wait_for_client":true,
    })))
    .await;
    let url = format!("{api}/sessions/{}", first["session_id"].as_str().unwrap());
    assert_eq!(first["waiting_for_view"], true);
    assert_eq!(first["paused"], false);
    sleep(Duration::from_millis(50)).await;
    let mut controller = connect(&url, "controller").await;
    let attached = read(&mut controller).await;
    assert_eq!(attached["waiting_for_view"], false);
    assert_eq!(attached["tick"], 0);
    let mut observer = connect(&url, "observer").await;
    read(&mut observer).await;
    send(
        &mut controller,
        json!({"type":"SetViewLoading", "run_id":first["run_id"], "loading":true}),
    )
    .await;
    while read(&mut observer).await["waiting_for_view"] != true {}
    controller.close(None).await.unwrap();
    let resumed = read(&mut observer).await;
    assert_eq!(resumed["waiting_for_view"], false);
    assert_eq!(
        snapshot(&read(&mut observer).await).tick,
        snapshot(&resumed).tick + 1
    );
    observer.close(None).await.unwrap();
    let detached = timeout(Duration::from_secs(3), async {
        loop {
            let frame = http(c.get(&url)).await;
            if frame["waiting_for_view"] == true {
                break frame;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    sleep(Duration::from_millis(50)).await;
    let mut next = connect(&url, "controller").await;
    assert_eq!(read(&mut next).await["tick"], detached["tick"]);
    send(
        &mut next,
        json!({"type":"SetPaused","run_id":first["run_id"],"paused":true}),
    )
    .await;
    let paused = loop {
        let f = read(&mut next).await;
        if f["paused"] == true {
            break f;
        }
    };
    next.close(None).await.unwrap();
    let mut reopened = connect(&url, "controller").await;
    let frame = read(&mut reopened).await;
    assert_eq!(frame["waiting_for_view"], false);
    assert_eq!(frame["paused"], true);
    assert_eq!(frame["tick"], paused["tick"]);
}

#[tokio::test]
async fn rendering_does_not_back_up_or_drop_barriers_and_steps() {
    let api = host().await;
    let c = reqwest::Client::new();
    let project = http(
        c.post(format!("{api}/projects"))
            .json(&json!({"xodr":XODR})),
    )
    .await;
    let create = |mode: &str| {
        c.post(format!("{api}/sessions")).json(&json!({
            "project_id":project["project_id"], "mode":mode, "dt":0.01
        }))
    };
    let start = http(create("realtime")).await;
    let url = format!("{api}/sessions/{}", start["session_id"].as_str().unwrap());
    let mut display = viewport(&url).await;
    let initial = read(&mut display).await;
    let mut regular = connect(&url, "controller").await;
    for _ in 0..5 {
        read(&mut regular).await;
    }
    assert!(
        timeout(Duration::from_millis(30), display.next())
            .await
            .is_err()
    );
    display.send(Message::text("ready")).await.unwrap();
    let latest = read(&mut display).await;
    assert!(snapshot(&latest).tick > snapshot(&initial).tick + 1);
    // No new credit. The private receipt and a reset initiated by the
    // second driver must still reach this client ahead of stale positions.
    let pause = json!({"type":"SetPaused","run_id":start["run_id"],"paused":true});
    assert_eq!(request(&mut display, pause).await["paused"], true);
    send(
        &mut regular,
        json!({"type":"Reset","run_id":start["run_id"]}),
    )
    .await;
    let reset = read(&mut display).await;
    assert_eq!(reset["type"], "Reset");
    assert_ne!(reset["run_id"], start["run_id"]);
    display.close(None).await.unwrap();

    let first = http(create("lockstep")).await;
    let url = format!("{api}/sessions/{}", first["session_id"].as_str().unwrap());
    let mut display = viewport(&url).await;
    let mut driver = connect(&url, "controller").await;
    read(&mut driver).await;
    read(&mut display).await;
    for _ in 0..4 {
        send(&mut driver, json!({"type":"Step","run_id":first["run_id"]})).await;
    }
    for i in 1..=4 {
        assert_eq!(snapshot(&read(&mut display).await).tick, i);
    }
}

#[tokio::test]
async fn only_an_opted_in_observer_samples_lockstep_positions() {
    let api = host().await;
    let c = reqwest::Client::new();
    let project = http(
        c.post(format!("{api}/projects"))
            .json(&json!({"xodr":XODR})),
    )
    .await;
    let initial = http(c.post(format!("{api}/sessions")).json(&json!({
        "project_id":project["project_id"], "mode":"lockstep", "dt":0.02
    })))
    .await;
    let url = format!("{api}/sessions/{}", initial["session_id"].as_str().unwrap());
    let offer = "movara.viewport.latest.v1, movara.viewport.v1";
    let mut browser = display(&url, "observer", offer, "movara.viewport.latest.v1").await;
    let mut driver = display(&url, "controller", offer, "movara.viewport.v1").await;
    let mut logger = connect(&url, "observer").await;
    for socket in [&mut browser, &mut driver, &mut logger] {
        assert_eq!(snapshot(&read(socket).await).tick, 0);
    }
    let step = json!({"type":"Step","run_id":initial["run_id"]});
    for tick in 1..=140 {
        assert_eq!(
            snapshot(&request(&mut driver, step.clone()).await).tick,
            tick
        );
        assert_eq!(snapshot(&read(&mut logger).await).tick, tick);
    }
    browser.send(Message::text("ready")).await.unwrap();
    assert_eq!(snapshot(&read(&mut browser).await).tick, 140);
    request(&mut driver, step).await;
    // Reset bypasses the spent credit, flushing the now obsolete tick.
    let reset = request(
        &mut driver,
        json!({"type":"Reset","run_id":initial["run_id"]}),
    )
    .await;
    let received = read(&mut browser).await;
    assert_eq!(received["type"], "Reset");
    assert_eq!(received["run_id"], reset["run_id"]);
    browser.send(Message::text("ready")).await.unwrap();
    request(&mut driver, json!({"type":"Step","run_id":reset["run_id"]})).await;
    let fresh = read(&mut browser).await;
    assert_eq!(fresh["run_id"], reset["run_id"]);
    assert_eq!(snapshot(&fresh).tick, 1);
}

#[tokio::test]
async fn project_package_round_trip_between_independent_servers() {
    let sender = host().await;
    let receiver = host().await;
    let client = reqwest::Client::new();
    let project = http(
        client
            .post(format!("{sender}/projects"))
            .json(&json!({"xodr":XODR})),
    )
    .await;
    let source = project["project_id"].as_str().unwrap();
    let package = client
        .get(format!("{sender}/projects/{source}/export/package"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(package.headers()["content-type"], "application/zip");
    let bytes = package.bytes().await.unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    assert!(zip.by_name("static/network.xodr").is_ok());
    let open = |part: &str| {
        client
            .post(format!("{receiver}/projects/import/package?{part}"))
            .header("content-type", "application/zip")
            .body(bytes.clone())
    };
    let roads = http(open("part=static")).await;
    let id = roads["project_id"].as_str().unwrap();
    assert_ne!(source, id);
    let read = |project: &str| client.get(format!("{receiver}/projects/{project}/export/project"));
    let initial = http(read(id)).await;
    assert_eq!(initial["traffic"]["current"]["plans"][0]["cars"], 0);
    let merged = http(open(&format!(
        "part=traffic&target={id}&revision={}",
        roads["revision"]
    )))
    .await;
    let copy = merged["project_id"].as_str().unwrap();
    assert_ne!(copy, id);
    assert_eq!(http(read(id)).await, initial);
    let original = http(client.get(format!("{sender}/projects/{source}/export/project"))).await;
    assert_eq!(http(read(copy)).await, original);
    let full = http(open("part=all")).await;
    assert_eq!(
        http(read(full["project_id"].as_str().unwrap())).await,
        original
    );
    let another = http(
        client
            .post(format!("{receiver}/projects"))
            .json(&json!({"blank":{"name":"OpenDRIVE"}})),
    )
    .await;
    let other = another["project_id"].as_str().unwrap();
    let mismatch = open(&format!("part=traffic&target={other}&revision=0"))
        .send()
        .await
        .unwrap();
    assert_eq!(mismatch.status(), 400);
    let invalid = client
        .post(format!("{receiver}/projects/import/package?part=all"))
        .body(bytes.slice(..bytes.len() - 32))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), 400);
    assert_eq!(
        http(client.get(format!("{receiver}/projects")))
            .await
            .as_array()
            .unwrap()
            .len(),
        4
    );
}
