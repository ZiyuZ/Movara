use super::*;

#[derive(clap::Subcommand)]
pub enum View {
    Clients,
    State,
    OpenProject {
        project_id: Uuid,
    },
    OpenSession {
        session_id: Uuid,
        #[arg(long)]
        mode: Option<String>,
    },
    Mode {
        mode: String,
    },
    Projection {
        projection: String,
        #[arg(long,action=clap::ArgAction::Set)]
        ortho: Option<bool>,
    },
    Camera {
        #[arg(long)]
        preset: Option<String>,
        #[arg(long)]
        focus_road: Option<String>,
        #[arg(long)]
        focus_junction: Option<String>,
        #[arg(long)]
        focus_entity: Option<u64>,
        #[arg(long,allow_hyphen_values=true,value_parser=xyz)]
        eye: Option<[f64; 3]>,
        #[arg(long,allow_hyphen_values=true,value_parser=xyz)]
        target: Option<[f64; 3]>,
    },
    Display {
        #[arg(long)]
        lighting: Option<String>,
        #[arg(long,action=clap::ArgAction::Set)]
        city: Option<bool>,
        #[arg(long)]
        scenery: Option<String>,
        #[arg(long)]
        windows: Option<String>,
        #[arg(long)]
        model_quality: Option<String>,
        #[arg(long)]
        theme: Option<String>,
        #[arg(long)]
        lang: Option<String>,
    },
    Capture {
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        no_wait: bool,
    },
}

impl View {
    pub async fn run(self, api: &Api) -> Result<V> {
        let mut output = None;
        let command = match self {
            Self::Clients => return api.get("workspace/clients").await,
            Self::State => json!({"type":"GetState"}),
            Self::OpenProject { project_id } => {
                json!({"type":"OpenProject","project_id":project_id})
            }
            Self::OpenSession { session_id, mode } => {
                json!({"type":"OpenSession","session_id":session_id,"mode":mode})
            }
            Self::Mode { mode } => json!({"type":"SetMode","mode":mode}),
            Self::Projection { projection, ortho } => {
                json!({"type":"SetProjection","projection":projection,"ortho":ortho})
            }
            Self::Camera {
                preset,
                focus_road,
                focus_junction,
                focus_entity,
                eye,
                target,
            } => {
                json!({
                    "type": "Camera", "preset": preset,
                    "focus_road": focus_road, "focus_junction": focus_junction,
                    "focus_entity": focus_entity, "eye": eye, "target": target
                })
            }
            Self::Display {
                lighting,
                city,
                scenery,
                windows,
                model_quality,
                theme,
                lang,
            } => {
                json!({
                    "type": "SetDisplay", "lighting": lighting, "city": city,
                    "scenery": scenery, "windows": windows, "model_quality": model_quality,
                    "theme": theme, "language": lang
                })
            }
            Self::Capture { out, no_wait } => {
                output = Some(out);
                json!({"type":"Capture","wait_ready":!no_wait})
            }
        };
        let request = movara_server::workspace::ViewRequest {
            command: serde_json::from_value(command)?,
            client_id: api.opt.client,
            timeout_ms: Some(api.opt.timeout_ms),
        };
        let res = api
            .request(
                Method::POST,
                "workspace/view",
                Some(serde_json::to_value(request)?),
            )
            .await?;
        if let Some(path) = output {
            let state: V = serde_json::from_str(
                res.headers()
                    .get("x-movara-viewport")
                    .ok_or("Missing viewport metadata")?
                    .to_str()?,
            )?;
            let bytes = res.bytes().await?;
            fs::write(&path, &bytes)?;
            Ok(json!({"path":path,"bytes":bytes.len(),"state":state}))
        } else {
            Ok(res.json().await?)
        }
    }
}
