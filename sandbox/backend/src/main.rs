mod incus;
mod system;

use std::{env, net::SocketAddr, path::PathBuf};

use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use serde_json::Value;
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub incus: incus::Incus,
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

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Status {
    Running {
        version: String,
        storage: String,
        instances: usize,
    },
    /// Incus isn't there or doesn't answer, with why.
    Unavailable { error: String },
}

/// Whether Incus runs, and what it has.
async fn status(State(state): State<AppState>) -> Json<Status> {
    let status = async {
        let server = state.incus.get("/1.0").await?;
        let instances = state.incus.get("/1.0/instances").await?;
        let field = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        Ok::<_, String>(Status::Running {
            version: field(&server["environment"]["server_version"]),
            storage: field(&server["environment"]["storage"]),
            instances: instances.as_array().map_or(0, Vec::len),
        })
    };
    Json(
        status
            .await
            .unwrap_or_else(|error| Status::Unavailable { error }),
    )
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/status", get(status));
    let router = Router::new().nest("/api", api).with_state(state);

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
    // Where the entrypoint has incusd keep its state, in the package's data dir.
    let incus_dir = PathBuf::from(env::var_os("INCUS_DIR").unwrap_or_else(|| "/data/incus".into()));
    let state = AppState {
        incus: incus::Incus::new(incus_dir.join("unix.socket")),
    };

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
