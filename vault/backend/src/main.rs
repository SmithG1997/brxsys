mod crypto;
mod entries;
mod error;
mod skills;
mod store;
mod system;
mod user;
mod v1;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{Json, Router, routing::get};
use serde::Serialize;
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    /// Why it isn't there, when it couldn't be opened: the API says so on every call.
    pub store: Result<Arc<store::Store>, String>,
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
        .merge(entries::router())
        .merge(v1::router());
    // The app's own API under /api; the skills API (for the agent) at its own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(skills::router())
        .with_state(state);

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => {
            let spa = ServeDir::new(&dir).fallback(ServeFile::new(dir.join("index.html")));
            router.fallback_service(spa)
        }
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

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let data_dir = PathBuf::from(env::var_os("DATA_DIR").unwrap_or_else(|| "/data".into()));
    // The app runs without it, so the page can say what's wrong.
    let store = store::Store::open(&data_dir).await.map(Arc::new);
    if let Err(err) = &store {
        tracing::error!(%err, "the vault isn't available");
    }

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(AppState { store }, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
