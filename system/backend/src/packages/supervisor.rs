//! Restarting crashed packages, with crash-loop protection, and stopping them all on shutdown.
//!
//! Docker doesn't restart package containers (their restart policy is `no`); the system watches
//! Docker's events instead. A container that exits without being stopped through Docker's stop API
//! crashed, whatever its exit code: packages are long-running services. It's restarted after a
//! delay that doubles with each recent crash. After [`MAX_CRASHES`] within [`CRASH_WINDOW`] the
//! package is marked crashed and left stopped until it's restarted by hand, upgraded or restored.
//! The mark is stored, so a broken package stays down across system restarts too.
//!
//! Stops are told apart from crashes by Docker's `stop` event, which the system's own stops and
//! `docker stop` by hand both send. Depending on the Docker version it comes just before or just
//! after `die`, so a crash is only decided once the restart delay is over.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json,
    extract::{Path, State},
    routing::{get, post},
};
use bollard::models::EventMessage;
use futures_util::StreamExt;
use serde::Serialize;

use super::{Manager, PackageView, parse_row, repo, runtime};
use crate::{AppState, auth::Caller, docker::PACKAGE_LABEL, error::ApiError};

/// This many crashes within [`CRASH_WINDOW`] mark the package crashed.
const MAX_CRASHES: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(10 * 60);
/// How long the event stream waits before reconnecting, e.g. while the Docker daemon restarts.
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
/// How many lines of a package's output the logs endpoint returns.
const LOG_LINES: usize = 200;

#[derive(Default)]
pub(super) struct Supervision {
    packages: HashMap<String, Crashes>,
    /// Containers stopped through Docker's stop API since they last started: their exit isn't a
    /// crash.
    stopped: HashSet<String>,
}

#[derive(Default)]
struct Crashes {
    /// The recent crashes, oldest first.
    times: VecDeque<Instant>,
    /// The container a restart is waiting for.
    pending: Option<String>,
}

impl Crashes {
    /// The crashes within the window.
    fn recent(&mut self, now: Instant) -> usize {
        while self
            .times
            .front()
            .is_some_and(|time| now.duration_since(*time) > CRASH_WINDOW)
        {
            self.times.pop_front();
        }
        self.times.len()
    }
}

impl Manager {
    /// Watches the package containers until the system shuts down, and starts the packages once it
    /// watches, so a crash right after starting isn't missed.
    pub async fn supervise(self: Arc<Self>) {
        let mut since = timestamp(SystemTime::now());
        tokio::spawn({
            let manager = Arc::clone(&self);
            async move { manager.reconcile().await }
        });
        loop {
            // A reconnect replays what happened since the last event seen, e.g. while the daemon
            // restarted; one seen twice changes nothing.
            let mut events = runtime::events(&self.docker, &since);
            while let Some(event) = events.next().await {
                match event {
                    Ok(event) => {
                        if let Some(nanos) = event.time_nano {
                            since =
                                format!("{}.{:09}", nanos / 1_000_000_000, nanos % 1_000_000_000);
                        }
                        self.on_event(event);
                    }
                    Err(err) => {
                        tracing::warn!(%err, "lost Docker's events, reconnecting");
                        break;
                    }
                }
            }
            if self.shutting_down.load(Ordering::SeqCst) {
                return;
            }
            tokio::time::sleep(RECONNECT_DELAY).await;
        }
    }

    fn on_event(self: &Arc<Self>, event: EventMessage) {
        let Some(actor) = event.actor else { return };
        let Some(id) = actor.id else { return };
        let attributes = actor.attributes.unwrap_or_default();
        let Some(package) = attributes.get(PACKAGE_LABEL).cloned() else {
            return;
        };
        let mut supervision = self.supervision.lock().unwrap();
        match event.action.as_deref() {
            Some("start") => {
                supervision.stopped.remove(&id);
            }
            Some("stop" | "destroy") => {
                if event.action.as_deref() == Some("stop") {
                    supervision.stopped.insert(id.clone());
                } else {
                    supervision.stopped.remove(&id);
                }
                if let Some(crashes) = supervision.packages.get_mut(&package)
                    && crashes.pending.as_deref() == Some(&id)
                {
                    crashes.pending = None;
                }
            }
            Some("die") => {
                if supervision.stopped.contains(&id) || self.shutting_down.load(Ordering::SeqCst) {
                    return;
                }
                let exit_code = attributes
                    .get("exitCode")
                    .and_then(|code| code.parse().ok())
                    .unwrap_or(-1);
                let crashes = supervision.packages.entry(package.clone()).or_default();
                let recent = crashes.recent(Instant::now());
                // 1 s, 2 s, 4 s, ... The last crash before the mark isn't worth waiting for.
                let delay = match recent + 1 >= MAX_CRASHES {
                    true => Duration::from_secs(1),
                    false => Duration::from_secs(1 << recent.min(6)),
                };
                crashes.pending = Some(id.clone());
                let manager = Arc::clone(self);
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    manager.on_crash(&package, &id, exit_code).await;
                });
            }
            _ => {}
        }
    }

    /// A restart's delay is over: restarts the package, or marks it crashed, unless it turned out
    /// not to be a crash (it was stopped, removed, started again or deleted meanwhile).
    async fn on_crash(&self, package: &str, id: &str, exit_code: i64) {
        let _guard = self.lock.lock().await;
        if !self.is_pending(package, id) || self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        let result = async {
            let Some(row) = repo::find(&self.db, package).await? else {
                return Ok(());
            };
            if row.crashed_at.is_some()
                || runtime::is_running(&self.docker, id).await? != Some(false)
            {
                return Ok(());
            }
            let crashes = {
                let mut supervision = self.supervision.lock().unwrap();
                let crashes = supervision.packages.entry(package.to_owned()).or_default();
                let now = Instant::now();
                crashes.times.push_back(now);
                crashes.recent(now)
            };
            if crashes >= MAX_CRASHES {
                tracing::error!(
                    package,
                    exit_code,
                    crashes,
                    "package keeps crashing, leaving it stopped"
                );
                self.forget_crashes(package);
                repo::mark_crashed(&self.db, package, exit_code).await?;
                return Ok(());
            }
            tracing::warn!(
                package,
                exit_code,
                crashes,
                "package crashed, restarting it"
            );
            let (manifest, permissions) = parse_row(&row)?;
            runtime::ensure_running(&self.db, &self.docker, &manifest, &permissions).await
        }
        .await;
        if let Err(err) = result {
            tracing::error!(?err, package, "failed to restart crashed package");
        }
        // Only now, so the package shows as restarting until it's running again.
        let mut supervision = self.supervision.lock().unwrap();
        if let Some(crashes) = supervision.packages.get_mut(package)
            && crashes.pending.as_deref() == Some(id)
        {
            crashes.pending = None;
        }
    }

    fn is_pending(&self, package: &str, id: &str) -> bool {
        self.supervision
            .lock()
            .unwrap()
            .packages
            .get(package)
            .is_some_and(|crashes| crashes.pending.as_deref() == Some(id))
    }

    /// Clears the package's recent crashes and any pending restart, e.g. when it's replaced.
    pub(super) fn forget_crashes(&self, package: &str) {
        self.supervision.lock().unwrap().packages.remove(package);
    }

    /// Whether a restart is waiting for its delay.
    pub(super) fn restart_pending(&self, package: &str) -> bool {
        self.supervision
            .lock()
            .unwrap()
            .packages
            .get(package)
            .is_some_and(|crashes| crashes.pending.is_some())
    }

    /// Stops and starts the package again. Clears its crash mark, so this is also how a crashed
    /// package comes back.
    async fn restart(&self, name: &str, caller: &Caller) -> Result<PackageView, ApiError> {
        {
            let _guard = self.lock.lock().await;
            let row = repo::find(&self.db, name)
                .await?
                .ok_or(ApiError::NotFound)?;
            let (manifest, permissions) = parse_row(&row)?;
            self.forget_crashes(name);
            repo::clear_crashed(&self.db, name).await?;
            runtime::stop_container(&self.docker, name).await?;
            runtime::ensure_running(&self.db, &self.docker, &manifest, &permissions).await?;
            tracing::info!(package = name, by = %caller, "restarted package");
        }
        self.get(name).await
    }

    /// Stops every package, with no restarts from then on. They're started again when the system
    /// starts.
    pub async fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        tracing::info!("stopping packages");
        runtime::stop_all(&self.docker).await;
    }
}

/// Docker's `since` format: Unix seconds with nanoseconds.
fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    format!("{}.{:09}", since.as_secs(), since.subsec_nanos())
}

pub fn routes(router: axum::Router<AppState>) -> axum::Router<AppState> {
    router
        .route("/{name}/restart", post(restart))
        .route("/{name}/logs", get(logs))
}

async fn restart(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<PackageView>, ApiError> {
    // Its own task, like install: a package restarting itself stops the container making the request.
    let manager = Arc::clone(&state.packages);
    let package = tokio::spawn(async move { manager.restart(&name, &caller).await })
        .await
        .map_err(ApiError::internal)??;
    Ok(Json(package))
}

#[derive(Serialize)]
struct Logs {
    /// The last lines, stdout and stderr together.
    output: String,
}

/// The package's recent output.
async fn logs(
    _caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Logs>, ApiError> {
    let manager = &state.packages;
    repo::find(&manager.db, &name)
        .await?
        .ok_or(ApiError::NotFound)?;
    let output = runtime::logs(&manager.docker, &name, LOG_LINES).await?;
    Ok(Json(Logs { output }))
}
