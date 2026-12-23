use super::*;
use futures_util::{SinkExt, StreamExt};
use movara_core::{
    Command, ControlMode, EgoControl, EntityId, HazardKind, JunctionSignalOverride as Hold,
    TurnSignal, Vec3,
};
use movara_server::{ClientMessage, protocol::Request};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};
#[derive(clap::Subcommand)]
pub enum Sim {
    List,
    Start {
        #[arg(long)]
        plan: Option<usize>,
        #[arg(long, default_value = "lockstep")]
        mode: String,
        #[arg(long, default_value = "0.02", allow_hyphen_values = true)]
        dt: f64,
    },
    Snapshot,
    Step {
        #[arg(long, default_value = "1")]
        count: u32,
        #[arg(long, allow_hyphen_values = true)]
        dt: Option<f64>,
    },
    Pause,
    Resume,
    Reset,
    Close,
    Weather {
        #[arg(long)]
        preset: String,
        #[arg(long, allow_hyphen_values = true)]
        sun_elevation: Option<f64>,
    },
    Signal {
        #[arg(long)]
        junction: u64,
        #[arg(long)]
        mode: String,
        #[arg(long)]
        group: Option<String>,
    },
    HazardAdd {
        #[arg(long)]
        kind: String,
        #[arg(long, allow_hyphen_values = true)]
        x: f64,
        #[arg(long, allow_hyphen_values = true)]
        y: f64,
        #[arg(long, default_value = "0", allow_hyphen_values = true)]
        z: f64,
        #[arg(long, default_value = "0", allow_hyphen_values = true)]
        yaw: f64,
        #[arg(long, allow_hyphen_values = true)]
        length: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        width: Option<f64>,
        #[arg(long, allow_hyphen_values = true)]
        height: Option<f64>,
    },
    HazardClear,
    SuddenCross {
        #[arg(long)]
        pedestrian: Option<u64>,
    },
    Command {
        raw: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
}

#[derive(clap::Subcommand)]
pub enum Drive {
    Take {
        #[arg(long)]
        entity: u64,
    },
    Control {
        #[arg(long, default_value = "0", allow_hyphen_values = true)]
        throttle: f64,
        #[arg(long, default_value = "0", allow_hyphen_values = true)]
        brake: f64,
        #[arg(long, default_value = "0", allow_hyphen_values = true)]
        steer: f64,
        #[arg(long)]
        reverse: bool,
        #[arg(long, default_value = "off")]
        signal: String,
        #[arg(long, default_value = "1")]
        steps: u32,
        #[arg(long, default_value = "250")]
        duration_ms: u64,
    },
    ClearContact,
    Handback,
}

struct Session {
    ws: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    frame: V,
    timeout: Duration,
}
impl Session {
    async fn open(api: &Api, path: &str) -> Result<Self> {
        let mut url = api.base.join(&format!("{path}/ws?role=controller"))?;
        url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
            .map_err(|_| "Invalid server URL")?;
        let timeout = Duration::from_millis(api.opt.timeout_ms);
        let (ws, _) = tokio::time::timeout(timeout, connect_async(url.as_str())).await??;
        let mut s = Self {
            ws,
            timeout,
            frame: V::Null,
        };
        tokio::time::timeout(timeout, s.read(None)).await??;
        Ok(s)
    }
    async fn read(&mut self, id: Option<String>) -> Result<()> {
        while let Some(msg) = self.ws.next().await {
            let Message::Text(text) = msg? else { continue };
            let frame: V = serde_json::from_str(&text)?;
            if frame["type"] == "Error" {
                return Err(frame["message"]
                    .as_str()
                    .unwrap_or("Command rejected")
                    .to_string()
                    .into());
            }
            if id.is_none() || frame["request_id"].as_str() == id.as_deref() {
                self.frame = frame;
                return Ok(());
            }
            if frame["run_id"] != self.frame["run_id"] || frame["type"] == "Faulted" {
                return Err("Run changed or faulted during request".into());
            }
        }
        Err("Session socket closed".into())
    }
    fn run_id(&self) -> Result<Uuid> {
        Ok(serde_json::from_value(self.frame["run_id"].clone())?)
    }
    async fn request(&mut self, message: ClientMessage) -> Result<()> {
        let id = Uuid::new_v4();
        let request = Request {
            request_id: Some(id),
            message,
        };
        let text = serde_json::to_string(&request)?;
        tokio::time::timeout(self.timeout, self.ws.send(Message::Text(text.into()))).await??;
        tokio::time::timeout(self.timeout, self.read(Some(id.to_string()))).await??;
        Ok(())
    }
    async fn submit(&mut self, command: Command) -> Result<()> {
        self.request(ClientMessage::SubmitCommand {
            run_id: self.run_id()?,
            command,
        })
        .await
    }
    async fn step(&mut self, count: u32, dt: Option<f64>) -> Result<()> {
        let run_id = self.run_id()?;
        for _ in 0..count {
            self.request(ClientMessage::Step { run_id, dt }).await?;
        }
        Ok(())
    }
}
fn signal(frame: &V, id: u64, mode: &str, group: Option<String>) -> Result<Command> {
    let j = frame["snapshot"]["junction_signals"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["junction_id"] == id))
        .ok_or("Unknown signal junction")?;
    let hold = match mode {
        "next" | "yellow" => {
            if mode == "yellow"
                && (!j["phase"].as_str().is_some_and(|p| p.ends_with("Green"))
                    || j["override_mode"] != "Auto")
            {
                return Err("Yellow requires an automatic green phase".into());
            }
            return Ok(Command::AdvanceJunctionSignalPhase { junction_id: id });
        }
        "auto" => Hold::Auto,
        "all-red" => Hold::HoldAllRed,
        "green" => match group.as_deref().unwrap_or("ns") {
            "ns" | "north-south" => Hold::HoldNorthSouthGreen,
            "ew" | "east-west" => Hold::HoldEastWestGreen,
            "ns-left" => Hold::HoldNorthSouthLeftGreen,
            "ew-left" => Hold::HoldEastWestLeftGreen,
            "north" => Hold::HoldNorthApproachGreen,
            "south" => Hold::HoldSouthApproachGreen,
            "east" => Hold::HoldEastApproachGreen,
            "west" => Hold::HoldWestApproachGreen,
            _ => return Err("Invalid signal group".into()),
        },
        _ => return Err("Expected auto, next, yellow, all-red or green".into()),
    };
    Ok(Command::SetJunctionSignal {
        junction_id: id,
        timing: serde_json::from_value(j["timing"].clone())?,
        override_mode: hold,
    })
}
impl Sim {
    pub async fn run(self, api: &Api) -> Result<V> {
        match self {
            Self::List => return api.get("sessions").await,
            Self::Start { plan, mode, dt } => {
                let path = api.project().await?;
                let project_id = path.trim_start_matches("projects/");
                let data = json!({"project_id":project_id,"plan_index":plan,"mode":mode,"dt":dt});
                return api.post("sessions", data).await;
            }
            Self::Close => return api.delete(&api.session().await?).await,
            _ => {}
        }
        let mut s = Session::open(api, &api.session().await?).await?;
        let run_id = s.run_id()?;
        match self {
            Self::Snapshot => {}
            Self::Step { count, dt } => s.step(count, dt).await?,
            Self::Pause | Self::Resume => {
                let paused = matches!(self, Self::Pause);
                s.request(ClientMessage::SetPaused { run_id, paused })
                    .await?
            }
            Self::Reset => s.request(ClientMessage::Reset { run_id }).await?,
            Self::Weather {
                preset,
                sun_elevation,
            } => {
                let environment = traffic::weather(&preset, sun_elevation)?;
                s.submit(Command::SetEnvironment { environment }).await?
            }
            Self::Signal {
                junction,
                mode,
                group,
            } => s.submit(signal(&s.frame, junction, &mode, group)?).await?,
            Self::HazardAdd {
                kind,
                x,
                y,
                z,
                yaw,
                length,
                width,
                height,
            } => {
                let kind = match kind.as_str() {
                    "cone" => HazardKind::Cone,
                    "debris" => HazardKind::Debris,
                    "cargo" => HazardKind::FallenCargo,
                    "pothole" => HazardKind::Pothole,
                    _ => return Err("Invalid hazard kind".into()),
                };
                let (l, w, h) = kind.dimensions();
                let dimensions = [length.unwrap_or(l), width.unwrap_or(w), height.unwrap_or(h)];
                s.submit(Command::SpawnSizedHazard {
                    kind,
                    position: Vec3 { x, y, z },
                    yaw,
                    dimensions,
                })
                .await?
            }
            Self::HazardClear => s.submit(Command::ClearHazards).await?,
            Self::SuddenCross { pedestrian } => {
                let cmd = match pedestrian {
                    Some(pedestrian_id) => Command::TriggerPedestrianCross { pedestrian_id },
                    None => Command::TriggerSuddenCross,
                };
                s.submit(cmd).await?
            }
            Self::Command { raw, file } => {
                s.submit(serde_json::from_value(payload(raw, file)?)?)
                    .await?
            }
            _ => unreachable!(),
        }
        Ok(s.frame)
    }
}
impl Drive {
    pub async fn run(self, api: &Api) -> Result<V> {
        let mut s = Session::open(api, &api.session().await?).await?;
        let entity_id = EntityId(match self {
            Self::Take { entity } => entity,
            _ => s.frame["ego_entity_id"].as_u64().ok_or("No ego vehicle")?,
        });
        match self {
            Self::Take { .. } | Self::Handback => {
                let mode = if matches!(self, Self::Handback) {
                    ControlMode::CoreRuleCruise
                } else {
                    ControlMode::ExternalControl
                };
                s.submit(Command::SetEgoControlMode { entity_id, mode })
                    .await?
            }
            Self::ClearContact => s.submit(Command::ClearContact { entity_id }).await?,
            Self::Control {
                throttle,
                brake,
                steer,
                reverse,
                signal,
                steps,
                duration_ms,
            } => {
                let turn_signal = match signal.as_str() {
                    "off" => TurnSignal::Off,
                    "left" => TurnSignal::Left,
                    "right" => TurnSignal::Right,
                    "hazard" => TurnSignal::Hazard,
                    _ => return Err("Invalid turn signal".into()),
                };
                let control = EgoControl {
                    throttle,
                    brake,
                    steer,
                    reverse,
                    turn_signal,
                };
                s.submit(Command::SetEgoControl { entity_id, control })
                    .await?;
                if s.frame["mode"] == "lockstep" {
                    s.step(steps, None).await?
                } else {
                    tokio::time::sleep(Duration::from_millis(duration_ms)).await;
                    s.request(ClientMessage::GetSnapshot).await?
                }
            }
        }
        Ok(s.frame)
    }
}
