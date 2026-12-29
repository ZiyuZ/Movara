use clap::Parser;
use movara_server::{Host, Mode, SessionRequest, Source};
use std::{net::SocketAddr, path::PathBuf};

/// Host shared Movara projects and simulation sessions.
#[derive(Parser)]
struct Options {
    #[arg(long, default_value = "127.0.0.1:8765")]
    listen: SocketAddr,
    /// Serve a built web app from this directory on the API port.
    /// All files in this directory will be public.
    #[arg(long)]
    web_dir: Option<PathBuf>,
    /// Preload a project and create its first session.
    #[arg(long)]
    scene: Option<PathBuf>,
    /// Optional GLB library root (defaults to .local/assets).
    #[arg(long, default_value = ".local/assets")]
    assets_dir: PathBuf,
    /// Default initial conditions for new sessions.
    #[arg(long)]
    scenario: Option<PathBuf>,
    #[arg(long, conflicts_with = "lockstep")]
    realtime: bool,
    #[arg(long)]
    lockstep: bool,
    #[arg(long, default_value_t = 0.02)]
    dt: f64,
    /// Exact browser origin. Defaults to loopback origins on any port.
    #[arg(long)]
    allow_origin: Option<axum::http::HeaderValue>,
}

fn with_workbench(router: axum::Router, dir: Option<PathBuf>) -> std::io::Result<axum::Router> {
    let Some(dir) = dir else {
        return Ok(router);
    };
    if !dir.join("index.html").is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "--web-dir must contain a built index.html: {}",
                dir.display()
            ),
        ));
    }
    Ok(router.fallback_service(tower_http::services::ServeDir::new(dir)))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Options::parse();
    let scenario = match args.scenario {
        Some(path) => Some(serde_json::from_slice(&std::fs::read(path)?)?),
        None => Default::default(),
    };
    let mode = if args.realtime {
        Mode::Realtime
    } else {
        Mode::Lockstep
    };
    let host = Host::new(mode, args.dt, scenario)?.with_assets(&args.assets_dir)?;
    let router = with_workbench(host.clone().router(args.allow_origin), args.web_dir)?;
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    #[cfg(all(unix, debug_assertions))]
    let handoff = std::env::var_os("MOVARA_DEV_RELOAD").map(PathBuf::from);
    #[cfg(all(unix, debug_assertions))]
    let restoring = handoff.as_ref().is_some_and(|p| p.exists());
    #[cfg(not(all(unix, debug_assertions)))]
    let restoring = false;
    #[cfg(all(unix, debug_assertions))]
    if let Some(path) = handoff.as_ref().filter(|_| restoring) {
        host.restore_dev(path).await?;
        std::fs::remove_file(path)?;
    }
    if let Some(path) = args.scene.filter(|_| !restoring) {
        let project = host.load(Source::Path(path)).await?;
        let frame = host
            .create(SessionRequest {
                project_id: project.project_id,
                scenario: None,
                plan_index: None,
                start_paused: None,
                wait_for_client: None,
                mode: None,
                dt: None,
            })
            .await?;
        println!(
            "Project {} session {}",
            project.project_id, frame.info.session_id
        );
    }
    #[cfg(all(unix, debug_assertions))]
    if let Some(path) = handoff {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        println!("Listening on http://{}", listener.local_addr()?);
        tokio::select! {
            result = axum::serve(listener, router) => result?,
            _ = term.recv() => host.save_dev(&path).await?,
        }
        return Ok(());
    }
    println!("Listening on http://{}", listener.local_addr()?);
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c()
                .await
                .expect("install Ctrl+C handler");
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::with_workbench;
    use axum::{
        Router,
        body::{Body, to_bytes},
        http::{Request, StatusCode, header::CONTENT_TYPE},
        routing::get,
    };
    use std::fs;
    use tower::ServiceExt;

    #[tokio::test]
    async fn only_serve_the_requested_build_and_prioritize_api_routes() {
        let dir = std::env::temp_dir().join(format!("movara-web-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let app = || Router::new().route("/api/health", get(|| async { "health" }));
        assert!(with_workbench(app(), Some(dir.clone())).is_err());
        fs::write(dir.join("index.html"), "workbench").unwrap();
        fs::create_dir(dir.join("api")).unwrap();
        fs::write(dir.join("api/health"), "shadow").unwrap();
        fs::write(dir.join("worker.js"), "self.close()").unwrap();
        let router = with_workbench(app(), Some(dir.clone())).unwrap();
        let request = |path| Request::get(path).body(Body::empty()).unwrap();
        let status = with_workbench(app(), None)
            .unwrap()
            .oneshot(request("/"))
            .await
            .unwrap()
            .status();
        assert_eq!(status, StatusCode::NOT_FOUND);
        for (path, expected) in [
            ("/", "workbench"),
            ("/api/health", "health"),
            ("/worker.js", "self.close()"),
        ] {
            let response = router.clone().oneshot(request(path)).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            if path.ends_with(".js") {
                assert!(
                    response.headers()[CONTENT_TYPE]
                        .to_str()
                        .unwrap()
                        .contains("javascript")
                );
            }
            assert_eq!(to_bytes(response.into_body(), 128).await.unwrap(), expected);
        }
        let missing = router.oneshot(request("/api/missing")).await.unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        fs::remove_dir_all(dir).unwrap();
    }
}
