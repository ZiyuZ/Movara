mod query;
mod road;
mod sim;
mod study;
mod traffic;
mod view;
use clap::Parser;
use reqwest::Method;
use serde_json::{Value as V, json};
use std::io::{self, Write};
use std::{fs, path::PathBuf, time::Duration};
use uuid::Uuid;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Parser)]
#[command(name = "movara", about = "Control a running Movara workspace")]
struct Cli {
    #[command(flatten)]
    options: Options,
    #[command(subcommand)]
    action: Action,
}
#[derive(clap::Args)]
struct Options {
    /// Base URL (defaults to MOVARA_SERVER or http://127.0.0.1:8765)
    #[arg(long, global = true)]
    server: Option<String>,
    #[arg(long, global = true)]
    project: Option<Uuid>,
    #[arg(long, global = true)]
    session: Option<Uuid>,
    #[arg(long, global = true, alias = "client-id")]
    client: Option<Uuid>,
    #[arg(long, global = true)]
    revision: Option<u64>,
    /// Traffic revision or a full JSON TrafficVersion
    #[arg(long, global = true)]
    version: Option<String>,
    #[arg(long,global=true,default_value_t=15000,value_parser=clap::value_parser!(u64).range(1..=120000))]
    timeout_ms: u64,
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true, value_delimiter = ',')]
    fields: Vec<String>,
}
#[derive(clap::Subcommand)]
enum Action {
    Status,
    #[command(subcommand)]
    Project(Project),
    #[command(subcommand)]
    Road(road::Road),
    #[command(subcommand)]
    Traffic(traffic::Traffic),
    #[command(subcommand)]
    Study(study::Study),
    #[command(subcommand)]
    Sim(sim::Sim),
    #[command(subcommand)]
    Drive(sim::Drive),
    #[command(subcommand)]
    Query(query::Query),
    #[command(subcommand)]
    View(view::View),
}
struct Api {
    base: reqwest::Url,
    http: reqwest::Client,
    opt: Options,
}
impl Api {
    async fn request(
        &self,
        method: Method,
        path: &str,
        data: Option<V>,
    ) -> Result<reqwest::Response> {
        let req = self.http.request(method, self.base.join(path)?);
        let res = if let Some(v) = data {
            req.json(&v)
        } else {
            req
        }
        .send()
        .await?;
        if !res.status().is_success() {
            return Err(format!("{} {}", res.status(), res.text().await?).into());
        }
        Ok(res)
    }
    async fn get(&self, path: &str) -> Result<V> {
        Ok(self.request(Method::GET, path, None).await?.json().await?)
    }
    async fn post(&self, path: &str, body: V) -> Result<V> {
        Ok(self
            .request(Method::POST, path, Some(body))
            .await?
            .json()
            .await?)
    }
    async fn delete(&self, path: &str) -> Result<V> {
        self.request(Method::DELETE, path, None).await?;
        Ok(json!({"deleted":path}))
    }
    async fn select(&self, key: &str, id: Option<Uuid>) -> Result<String> {
        if let Some(id) = id {
            return Ok(format!("{key}s/{id}"));
        }
        let list = self.get(&format!("{key}s")).await?;
        let field = format!("{key}_id");
        let ids: Vec<_> = list
            .as_array()
            .ok_or("Expected a list")?
            .iter()
            .filter_map(|v| v[&field].as_str())
            .collect();
        match ids.as_slice() {
            [id] => Ok(format!("{key}s/{id}")),
            [] => Err(format!("No active {key}").into()),
            _ => Err(format!("Specify --{key} from {}", ids.join(", ")).into()),
        }
    }
    async fn project(&self) -> Result<String> {
        self.select("project", self.opt.project).await
    }
    async fn session(&self) -> Result<String> {
        self.select("session", self.opt.session).await
    }
}
fn payload(raw: Option<String>, file: Option<PathBuf>) -> Result<V> {
    let input = match (raw, file) {
        (Some(s), None) => s,
        (None, Some(p)) => fs::read_to_string(p)?,
        _ => return Err("Provide --json '<JSON>' or --file PATH".into()),
    };
    Ok(serde_json::from_str(&input)?)
}
fn numbers<T: std::str::FromStr, const N: usize>(
    s: &str,
    sep: char,
) -> std::result::Result<[T; N], String> {
    s.split(sep)
        .map(|n| n.trim().parse().map_err(|_| format!("Invalid number {n}")))
        .collect::<std::result::Result<Vec<T>, String>>()?
        .try_into()
        .map_err(|_| format!("Expected {N} numbers separated by {sep}"))
}
fn point(s: &str) -> std::result::Result<[f64; 2], String> {
    numbers(s, ',')
}
fn xyz(s: &str) -> std::result::Result<[f64; 3], String> {
    numbers(s, ',')
}
fn counts(s: &str) -> std::result::Result<[usize; 2], String> {
    numbers(s, ':')
}
#[derive(clap::Subcommand)]
enum Project {
    List,
    New {
        name: String,
    },
    Open {
        path: Option<String>,
        #[arg(long)]
        upload: Option<PathBuf>,
    },
    Delete {
        project_id: Uuid,
    },
    Export {
        #[arg(long,value_parser=["project","xodr"])]
        format: String,
        #[arg(long)]
        out: PathBuf,
    },
}
impl Project {
    async fn run(self, api: &Api) -> Result<V> {
        match self {
            Self::List => api.get("projects").await,
            Self::New { name } => api.post("projects", json!({"blank":{"name":name}})).await,
            Self::Open { path, upload } => {
                let data = match (path, upload) {
                    (Some(p), None) => json!({"path":p}),
                    (None, Some(file)) => {
                        let text = fs::read_to_string(&file)?;
                        if file
                            .extension()
                            .is_some_and(|x| x.eq_ignore_ascii_case("xodr"))
                        {
                            json!({"xodr":text})
                        } else {
                            json!({"project":serde_json::from_str::<V>(&text)?})
                        }
                    }
                    _ => return Err("Provide a server path or --upload FILE".into()),
                };
                api.post("projects", data).await
            }
            Self::Delete { project_id } => api.delete(&format!("projects/{project_id}")).await,
            Self::Export { format, out } => {
                let res = api
                    .request(
                        Method::GET,
                        &format!("{}/export/{format}", api.project().await?),
                        None,
                    )
                    .await?;
                let mut warnings = json!([]);
                let data = if format == "xodr" {
                    let doc = res.json::<V>().await?;
                    warnings = doc["warnings"].clone();
                    doc["xml"]
                        .as_str()
                        .ok_or("Missing XML")?
                        .as_bytes()
                        .to_vec()
                } else {
                    res.bytes().await?.to_vec()
                };
                fs::write(&out, &data)?;
                Ok(json!({"path":out,"bytes":data.len(),"warnings":warnings}))
            }
        }
    }
}
async fn run(cli: Cli) -> Result<V> {
    let opt = cli.options;
    let url = opt
        .server
        .clone()
        .or_else(|| std::env::var("MOVARA_SERVER").ok())
        .unwrap_or_else(|| "http://127.0.0.1:8765".into());
    let api = Api {
        base: format!("{}/api/", url.trim_end_matches('/')).parse()?,
        http: reqwest::Client::builder()
            .timeout(Duration::from_millis(opt.timeout_ms + 5000))
            .build()?,
        opt,
    };
    match cli.action {
        Action::Status => api.get("health").await,
        Action::Project(c) => c.run(&api).await,
        Action::Road(c) => c.run(&api).await,
        Action::Traffic(c) => c.run(&api).await,
        Action::Study(c) => c.run(&api).await,
        Action::Sim(c) => c.run(&api).await,
        Action::Drive(c) => c.run(&api).await,
        Action::Query(c) => c.run(&api).await,
        Action::View(c) => c.run(&api).await,
    }
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    let compact = cli.options.json || matches!(cli.action, Action::Query(_));
    match run(cli).await {
        Ok(v) => {
            let mut out = io::stdout().lock();
            let result = if compact {
                writeln!(out, "{v}")
            } else {
                writeln!(out, "{v:#}")
            };
            match result.and_then(|_| out.flush()) {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => std::process::ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::ExitCode::FAILURE
                }
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[test]
fn quickstart_commands_parse_without_a_server() {
    let guide = include_str!("../../../docs/zh/cli.md");
    let mut commands = 0;
    for line in guide.lines() {
        // The walkthrough uses simple arguments and two shell captures.
        let command = line.strip_prefix("movara ").or_else(|| {
            line.split_once("=$(movara ")?
                .1
                .split_once(" | ")
                .map(|(cmd, _)| cmd)
        });
        if let Some(command) = command {
            let command = command
                .replace("\"$project\"", "00000000-0000-4000-8000-000000000000")
                .replace("\"$session\"", "00000000-0000-4000-8000-000000000001");
            Cli::try_parse_from(std::iter::once("movara").chain(command.split_whitespace()))
                .unwrap_or_else(|e| panic!("{line}\n{e}"));
            commands += 1;
        }
    }
    assert!(commands > 0);
}
