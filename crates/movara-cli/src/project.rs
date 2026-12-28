use super::*;
use movara_server::{Host, Mode, Source};
use std::path::Path;

#[derive(clap::Subcommand)]
pub enum Project {
    /// List projects currently open in memory.
    List,
    /// List project folders on the server, including unopened projects.
    Local,
    New {
        name: String,
    },
    /// Load a server path or upload a local .movara.json, .xodr or .movara.zip.
    Open {
        #[arg(required_unless_present = "upload", conflicts_with = "upload")]
        path: Option<String>,
        #[arg(long)]
        upload: Option<PathBuf>,
        /// ZIP uploads only. For traffic, --project selects a matching base to clone.
        #[arg(long, requires="upload",conflicts_with="path", value_parser=["all","static","traffic"])]
        part: Option<String>,
    },
    Delete {
        project_id: Uuid,
    },
    /// Export an open project from the running service.
    Export {
        #[arg(long,value_parser=["project","xodr","package"])]
        format: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Build a portable .movara.zip from a project file or directory without a server.
    Pack {
        source: PathBuf,
        /// Defaults to a .movara.zip beside the input.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Optional asset root containing scenes/ and vehicles/.
        #[arg(long, default_value = ".local/assets")]
        assets_dir: PathBuf,
        /// Fail if there is no matching 3D scene in the asset library.
        #[arg(long)]
        require_scene: bool,
    },
}

fn zip_name(source: &Path) -> Result<PathBuf> {
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Missing project name")?;
    let stem = name
        .strip_suffix(".movara.json")
        .or_else(|| name.strip_suffix(".xodr"))
        .ok_or("Use a .movara.json project or .xodr road network")?;
    Ok(source.with_file_name(format!("{stem}.movara.zip")))
}

// A failed run must leave the previous distributable intact.
fn publish(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_file_name(format!(".{}.tmp", Uuid::new_v4()));
    let mut f = fs::File::create_new(&tmp)?;
    let result = (|| {
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    Ok(result?)
}

pub async fn pack(
    source: PathBuf,
    out: Option<PathBuf>,
    assets_dir: PathBuf,
    require_scene: bool,
) -> Result<V> {
    let source = movara_server::resolve_project_path(source)?;
    let out = out.unwrap_or(zip_name(&source)?);
    if !out
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Err("Package output must end with .zip".into());
    }
    let host = Host::new(Mode::Lockstep, 0.05, None)?.with_assets(&assets_dir)?;
    let info = host.load(Source::Path(source)).await?;
    let (bytes, manifest) = host.export_package(info.project_id).await?;
    if require_scene && !manifest.scene {
        return Err("Missing scene. Check --assets-dir and the project name".into());
    }
    publish(&out, &bytes)?;
    Ok(json!({"path":out,"bytes":bytes.len(),"manifest":manifest}))
}

async fn upload_zip(api: &Api, file: &Path, part: &str) -> Result<V> {
    let mut url = api.base.join("projects/import/package")?;
    url.query_pairs_mut().append_pair("part", part);
    if part == "traffic"
        && let Some(project) = api.opt.project
    {
        let id = project.to_string();
        let revision = match api.opt.revision {
            Some(value) => value,
            None => api
                .get("projects")
                .await?
                .as_array()
                .and_then(|items| items.iter().find(|p| p["project_id"] == id))
                .and_then(|p| p["revision"].as_u64())
                .ok_or("Unknown target project")?,
        };
        url.query_pairs_mut()
            .append_pair("target", &id)
            .append_pair("revision", &revision.to_string());
    }
    let req = api
        .http
        .post(url)
        .header("Content-Type", "application/zip")
        .body(fs::read(file)?);
    Ok(Api::send(req).await?.json().await?)
}

impl Project {
    pub async fn run(self, api: &Api) -> Result<V> {
        match self {
            Self::List => api.get("projects").await,
            Self::Local => api.get("local-projects").await,
            Self::New { name } => api.post("projects", json!({"blank":{"name":name}})).await,
            Self::Open { path, upload, part } => {
                let data = if let Some(file) = upload {
                    if file
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                    {
                        return upload_zip(api, &file, part.as_deref().unwrap_or("all")).await;
                    }
                    if part.is_some() {
                        return Err("--part requires a ZIP upload".into());
                    }
                    let text = fs::read_to_string(&file)?;
                    if file
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("xodr"))
                    {
                        json!({"xodr":text})
                    } else {
                        json!({"project":serde_json::from_str::<V>(&text)?})
                    }
                } else {
                    json!({"path":path.ok_or("Missing project path")?})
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
                publish(&out, &data)?;
                Ok(json!({"path":out,"bytes":data.len(),"warnings":warnings}))
            }
            Self::Pack { .. } => unreachable!("offline command handled before HTTP initialization"),
        }
    }
}

#[test]
fn package_filenames_preserve_scene_version() {
    for ext in ["movara.json", "xodr"] {
        assert_eq!(
            zip_name(Path::new(&format!("maps/站区.v2.{ext}"))).unwrap(),
            Path::new("maps/站区.v2.movara.zip")
        );
    }
    assert!(zip_name(Path::new("old.movara.zip")).is_err());
}

#[test]
fn partial_imports_require_an_upload() {
    for args in [
        "open --upload x.movara.zip --part dynamic",
        "open x.movara.zip --part static",
        "open --upload local.zip remote.zip",
        "open",
    ] {
        assert!(
            Cli::try_parse_from(
                ["movara", "project"]
                    .into_iter()
                    .chain(args.split_whitespace())
            )
            .is_err(),
            "{args}"
        );
    }
}
