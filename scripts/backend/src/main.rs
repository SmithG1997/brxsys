mod api;
mod db;
mod engine;
mod error;
mod files;
mod runner;
mod runs;
mod schedules;
mod scripts;
mod skills;
mod spa;
mod system;
mod tools;
mod user;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::Router;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use crate::engine::Engine;

/// The scripts' folders, in the shared folder: the same path in the package's container and in a
/// run's.
const SCRIPTS_DIR: &str = "/shared/scripts";

#[derive(Clone)]
pub struct AppState {
    pub runner: Arc<runner::Runner>,
    pub scheduler: Arc<schedules::Scheduler>,
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    // The agent's tools and skills are at the app's root, beside `/api` (see `brxsys-tool-api`).
    let router = Router::new()
        .nest("/api", api::router(state.clone()))
        .merge(tools::router().with_state(state))
        .merge(skills::router());

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => router.fallback_service(spa::router(&dir)),
        None => router,
    };

    router.layer(TraceLayer::new_for_http())
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("failed to install SIGTERM handler");
    tokio::select! {
        _ = ctrl_c => {},
        _ = term.recv() => {},
    }
    tracing::info!("shutting down");
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    // reqwest's TLS (for a remote system in dev) needs a crypto provider; it's ring.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let data_dir = PathBuf::from(env::var_os("DATA_DIR").unwrap_or_else(|| "/data".into()));
    let package = system::non_empty("BRXSYS_PKG_NAME").unwrap_or_else(|| "scripts".into());

    let db = db::open(&data_dir.join("scripts.db"))
        .await
        .expect("failed to open the database");
    if let Err(err) = tokio::fs::create_dir_all(SCRIPTS_DIR).await {
        tracing::warn!(%err, dir = SCRIPTS_DIR, "couldn't create the scripts folder");
    }
    let engine: Arc<dyn Engine> = match engine::docker::Docker::connect(&package).await {
        Ok(docker) => Arc::new(docker),
        Err(err) => {
            tracing::error!(err, "Docker isn't available; runs will fail");
            Arc::new(engine::Unavailable(format!(
                "Docker isn't available: {err}"
            )))
        }
    };
    let runner = Arc::new(runner::Runner::new(
        db,
        engine,
        runner::Config {
            scripts_dir: SCRIPTS_DIR.into(),
            container_scripts_dir: SCRIPTS_DIR.into(),
            brx_url: system::non_empty("BRXSYS_URL").unwrap_or_default(),
            brx_api_key: system::non_empty("BRXSYS_TOKEN").unwrap_or_default(),
        },
    ));
    runner
        .recover()
        .await
        .expect("failed to clean up after the last start");
    runner.prune_regularly();
    let scheduler = Arc::new(schedules::Scheduler::new(runner.clone()));
    scheduler.start();

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, ?data_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(AppState { runner, scheduler }, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
