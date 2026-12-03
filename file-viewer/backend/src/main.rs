mod source;
mod spa;
mod streams;

use std::{env, net::SocketAddr, path::PathBuf};

use axum::{Json, Router, routing::get};
use serde::Serialize;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use streams::{Streams, System};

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

fn app(streams: Streams, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .nest("/streams", streams::router().with_state(streams));
    let router = Router::new().nest("/api", api);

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

fn non_empty(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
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
    // What the system gives an installed package.
    let system = System::new(
        &non_empty("BRXSYS_URL").unwrap_or_else(|| "http://brxsys-system:8080".into()),
        non_empty("BRXSYS_TOKEN").unwrap_or_else(|| {
            tracing::warn!("BRXSYS_TOKEN isn't set; streams will be refused by the system");
            String::new()
        }),
        non_empty("BRXSYS_PKG_NAME").unwrap_or_else(|| "file-viewer".into()),
    );

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");

    axum::serve(listener, app(Streams::new(system, streams::TTL), static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
