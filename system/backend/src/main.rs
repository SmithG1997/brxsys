mod auth;
mod db;
mod docker;
mod error;
mod settings;
mod users;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use db::BuildSqlite;
use sea_query::{Expr, Query};
use serde::Serialize;
use sqlx::SqlitePool;
use tower_http::{
    services::{ServeDir, ServeFile},
    trace::TraceLayer,
};
use tracing_subscriber::EnvFilter;

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

#[derive(Clone)]
struct AppState {
    db: SqlitePool,
    jwt: Arc<auth::Jwt>,
    #[expect(dead_code, reason = "used by the package manager, not written yet")]
    docker: docker::Docker,
}

async fn health(State(state): State<AppState>) -> (StatusCode, Json<Health>) {
    let (sql, values) = Query::select().expr(Expr::val(1)).build_sqlite();
    let db_ok = sqlx::query_with(sql, values)
        .fetch_one(&state.db)
        .await
        .inspect_err(|err| tracing::error!(%err, "database health check failed"))
        .is_ok();

    let (code, status) = match db_ok {
        true => (StatusCode::OK, "ok"),
        false => (StatusCode::SERVICE_UNAVAILABLE, "database unavailable"),
    };
    (
        code,
        Json(Health {
            status,
            version: env!("CARGO_PKG_VERSION"),
        }),
    )
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .nest("/auth", auth::router())
        .with_state(state);
    let router = Router::new().nest("/api", api);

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

fn required_env(name: &str) -> String {
    match env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => panic!("{name} must be set"),
    }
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
    let database_path = env::var_os("DATABASE_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/data/db.sqlite"));
    let admin_username = required_env("ADMIN_USERNAME");
    let admin_password = required_env("ADMIN_PASSWORD");

    let db = db::connect(&database_path)
        .await
        .expect("failed to open database");
    db::migrate(&db).await.expect("failed to run migrations");
    tracing::info!(path = %database_path.display(), "database ready");

    auth::seed_admin(&db, &admin_username, &admin_password)
        .await
        .expect("failed to seed admin user");
    tracing::info!(username = %admin_username, "admin user ready");
    let jwt = Arc::new(
        auth::load_jwt(&db)
            .await
            .expect("failed to load JWT secret"),
    );
    let docker = docker::Docker::init(&db)
        .await
        .expect("failed to set up Docker (is /var/run/docker.sock mounted?)");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");

    axum::serve(
        listener,
        app(
            AppState {
                db: db.clone(),
                jwt,
                docker,
            },
            static_dir,
        ),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .expect("server error");

    db.close().await;
}
