mod api;
mod board;
mod db;
mod error;
mod system;
mod user;

use std::{env, net::SocketAddr, path::PathBuf};

use axum::Router;
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing_subscriber::EnvFilter;

fn app(board: board::Board, static_dir: Option<PathBuf>) -> Router {
    let router = Router::new().nest("/api", api::router(board));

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

    let pool = db::open(&data_dir.join("board.db"))
        .await
        .expect("failed to open the database");
    let board = board::Board::new(pool);

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, ?data_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(board, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
