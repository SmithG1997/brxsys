//! brxsys dev client: tunnels an app under development to a brxsys system, so it's served at
//! `/pkg/<name>/` as if it were installed. Runs next to the app in its dev compose.

mod config;
mod flow;
mod protocol;
mod tunnel;

use std::time::Duration;

use tracing_subscriber::EnvFilter;

use crate::config::Config;

const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(30);

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            tracing::error!("{err}");
            std::process::exit(2);
        }
    };

    tokio::select! {
        _ = keep_connected(&config) => {}
        _ = shutdown_signal() => {}
    }
}

/// Reconnects whenever the tunnel drops, backing off while the server can't be reached or
/// rejects the tunnel (e.g. until a package with the same name is uninstalled).
async fn keep_connected(config: &Config) {
    let client = tunnel::app_client();
    let mut backoff = MIN_BACKOFF;
    loop {
        match tunnel::run(config, &client).await {
            Ok(tunnel::Ended::Closed) => {
                tracing::info!("tunnel closed, reconnecting");
                backoff = MIN_BACKOFF;
            }
            // Reconnecting would take the name back, and the two clients would keep swapping it.
            Ok(tunnel::Ended::Replaced) => {
                tracing::error!(
                    "another dev client connected with the same name and took the tunnel over; \
                     stopping (use NAME_PREFIX to run both)"
                );
                std::process::exit(1);
            }
            Err(err) => tracing::warn!(retry_in = ?backoff, "{err}"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

async fn shutdown_signal() {
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("failed to install SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = term.recv() => {},
    }
}
