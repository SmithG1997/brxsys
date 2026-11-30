mod agents;
mod automations;
mod brx;
mod db;
mod drafts;
mod error;
mod files;
mod folders;
mod images;
mod patch;
mod providers;
mod queue;
mod runs;
mod sessions;
mod settings;
mod shared;
mod skills;
mod spa;
mod system;
mod system_api;
mod tools;
mod transcripts;
mod user;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{Json, Router, routing::get};
use serde::Serialize;
use sqlx::SqlitePool;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub providers: providers::Providers,
    pub tools: tools::Tools,
    pub runs: Arc<runs::Runs>,
}

impl AppState {
    pub fn run_context(&self) -> runs::Context {
        runs::Context {
            db: self.db.clone(),
            providers: self.providers.clone(),
            tools: self.tools.clone(),
            runs: self.runs.clone(),
        }
    }
}

/// The app around a run, for what it starts when it ends (see `queue.rs`).
impl From<runs::Context> for AppState {
    fn from(context: runs::Context) -> Self {
        Self {
            db: context.db,
            providers: context.providers,
            tools: context.tools,
            runs: context.runs,
        }
    }
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(folders::router())
        .merge(sessions::router())
        .merge(queue::router())
        .merge(drafts::router())
        .merge(providers::router())
        .merge(automations::router())
        .merge(settings::router())
        .with_state(state);
    let router = Router::new().nest("/api", api);

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => router.fallback_service(spa::router(&dir)),
        None => router,
    };

    router
        .layer(axum::middleware::from_fn(brx::refuse_own_calls))
        .layer(TraceLayer::new_for_http())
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

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let data_dir = PathBuf::from(env::var_os("DATA_DIR").unwrap_or_else(|| "/data".into()));
    let shared_dir = PathBuf::from(env::var_os("SHARED_DIR").unwrap_or_else(|| "/shared".into()));

    let shared = shared::Shared::new(shared_dir);
    let skills = skills::Skills::new(shared.clone());
    skills.install();

    let db = db::open(&data_dir.join("state.db"))
        .await
        .expect("failed to open the database");
    sessions::mark_cut_off(&db)
        .await
        .expect("failed to mark the runs a restart cut off");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    let system_api = system_api::SystemApi::from_env();
    let providers = providers::Providers::new(system_api.clone());
    let state = AppState {
        db: db.clone(),
        providers: providers.clone(),
        tools: tools::Tools::new(db, system_api, providers, shared, skills),
        runs: Arc::default(),
    };
    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
