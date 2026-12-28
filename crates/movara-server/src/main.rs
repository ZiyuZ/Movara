use clap::Parser;
use movara_server::{Host, Mode, SessionRequest, Source};
use std::{net::SocketAddr, path::PathBuf};

/// Host shared Movara projects and simulation sessions.
#[derive(Parser)]
struct Options {
    #[arg(long, default_value = "127.0.0.1:8765")]
    listen: SocketAddr,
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
            result = axum::serve(listener, host.clone().router(args.allow_origin)) => result?,
            _ = term.recv() => host.save_dev(&path).await?,
        }
        return Ok(());
    }
    println!("Listening on http://{}", listener.local_addr()?);
    axum::serve(listener, host.router(args.allow_origin))
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c()
                .await
                .expect("install Ctrl+C handler");
        })
        .await?;
    Ok(())
}
