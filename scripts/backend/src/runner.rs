//! Runs scripts: each run is a row in `runs` and, while it goes on, a task here that waits for a
//! slot (at most [`MAX_RUNNING`] at once, the others stay `queued`), gets the image, runs the
//! container with its timeout and saves its output as it comes.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::{Semaphore, watch};

use crate::{
    engine::{Engine, Launch, Output},
    error::ApiError,
    scripts::{self, RESERVED_ENV, Script},
};

/// Runs going on at once; the others wait as `queued`.
pub const MAX_RUNNING: usize = 4;
/// Pulling or building an image may take this long.
const PREPARE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// The most params a run takes, as JSON: they're also one env var (`SCRIPT_PARAMS`), and Linux
/// refuses to start a program with an env var over 128 KB.
pub const MAX_PARAMS: usize = 64 * 1024;
/// How often a running run's output is saved.
const SAVE_EVERY: Duration = Duration::from_secs(1);
/// How often old runs are deleted (see [`prune`]).
const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);

/// What started a run. Runs started by the agent's tools, which are gone, have the source `tool`:
/// it's kept as text, so they still load.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Api,
    Schedule,
    /// The kanban's script steps.
    Kanban,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Schedule => "schedule",
            Self::Kanban => "kanban",
        }
    }
}

/// A run to start.
#[derive(Clone)]
pub struct Start {
    pub script: String,
    pub params: Value,
    /// Who it's for: the script gets them as `BRX_USER_ID` and `BRX_USERNAME`.
    pub user_id: Option<i64>,
    pub username: String,
    pub source: Source,
    /// E.g. the kanban step's id.
    pub source_ref: Option<String>,
    /// Extra env vars, over the script's own; they can't override the runner's.
    pub env: Vec<(String, String)>,
    /// Overrides the script's own `timeout_s`.
    pub timeout_s: Option<u64>,
}

/// Where scripts are and what their containers are given.
pub struct Config {
    /// The scripts' folders, as the package sees them.
    pub scripts_dir: PathBuf,
    /// The same folder in a run's container.
    pub container_scripts_dir: String,
    /// The system's URL and the package's token, the script's `BRX_URL` and `BRX_API_KEY`.
    pub brx_url: String,
    pub brx_api_key: String,
}

/// A run going on.
struct Active {
    output: Output,
    /// Who stopped it, once someone did.
    stop: watch::Sender<Option<String>>,
    /// Whether it has ended and its row is final.
    done: watch::Receiver<bool>,
}

pub struct Runner {
    db: SqlitePool,
    engine: Arc<dyn Engine>,
    config: Config,
    slots: Arc<Semaphore>,
    active: Mutex<HashMap<i64, Active>>,
}

/// How a run ended.
struct Ended {
    status: &'static str,
    exit_code: Option<i64>,
    error: Option<String>,
}

impl Ended {
    fn failed(error: impl Into<String>) -> Self {
        Self {
            status: "failed",
            exit_code: None,
            error: Some(error.into()),
        }
    }

    fn stopped(by: String) -> Self {
        Self {
            status: "stopped",
            exit_code: None,
            error: Some(format!("stopped by {by}")),
        }
    }
}

/// Why a container was killed.
enum Kill {
    Timeout,
    Stop(String),
}

impl Runner {
    pub fn new(db: SqlitePool, engine: Arc<dyn Engine>, config: Config) -> Self {
        Self {
            db,
            engine,
            config,
            slots: Arc::new(Semaphore::new(MAX_RUNNING)),
            active: Mutex::default(),
        }
    }

    pub fn db(&self) -> &SqlitePool {
        &self.db
    }

    pub fn scripts_dir(&self) -> &std::path::Path {
        &self.config.scripts_dir
    }

    /// After a restart: runs that were going on have lost their task, so they fail, and their
    /// containers are removed.
    pub async fn recover(&self) -> Result<(), sqlx::Error> {
        let result = sqlx::query(
            "UPDATE runs SET status = 'failed', error = 'package restarted',
             ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE status IN ('queued', 'running')",
        )
        .execute(&self.db)
        .await?;
        if result.rows_affected() > 0 {
            tracing::info!(
                runs = result.rows_affected(),
                "failed the runs cut off by a restart"
            );
        }
        self.engine.clean_up().await;
        Ok(())
    }

    /// Deletes old runs now and then, from now on.
    pub fn prune_regularly(self: &Arc<Self>) {
        let runner = self.clone();
        tokio::spawn(async move {
            loop {
                match prune(&runner.db).await {
                    Ok(0) => {}
                    Ok(count) => tracing::info!(count, "deleted old runs"),
                    Err(err) => tracing::error!(%err, "couldn't delete old runs"),
                }
                tokio::time::sleep(PRUNE_EVERY).await;
            }
        });
    }

    /// Starts a run, and answers its id. A script without a folder is a 404, and params over
    /// [`MAX_PARAMS`] or that its schema refuses are a 400; a broken `script.yml` makes a run that failed at once, saying why.
    pub async fn start(self: &Arc<Self>, start: Start) -> Result<i64, ApiError> {
        let script = scripts::load(&self.config.scripts_dir, &start.script)
            .await
            .ok_or_else(|| {
                ApiError::NotFound(format!("there's no script named {:?}", start.script))
            })?;
        let size = start.params.to_string().len();
        if size > MAX_PARAMS {
            return Err(ApiError::BadRequest(format!(
                "params are {size} bytes as JSON, over the limit of {MAX_PARAMS}"
            )));
        }
        // A run that fails before it's queued has ended at once.
        let insert = |status: &'static str| {
            sqlx::query_scalar::<_, i64>(
                "INSERT INTO runs (script, status, params, user_id, username, source, source_ref,
                 ended_at, error)
                 VALUES (?, ?, ?, ?, ?, ?, ?,
                 CASE WHEN ? THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END, ?)
                 RETURNING id",
            )
            .bind(start.script.clone())
            .bind(status)
            .bind(start.params.to_string())
            .bind(start.user_id)
            .bind(start.username.clone())
            .bind(start.source.as_str())
            .bind(start.source_ref.clone())
            .bind(status == "failed")
        };
        let script = match script {
            Ok(script) => script,
            Err(error) => {
                return Ok(insert("failed")
                    .bind(format!("{}: {error}", scripts::FILE))
                    .fetch_one(&self.db)
                    .await?);
            }
        };
        script
            .check_params(&start.params)
            .map_err(ApiError::BadRequest)?;
        let id = insert("queued")
            .bind(None::<String>)
            .fetch_one(&self.db)
            .await?;

        let output = Output::default();
        let (stop, stopped) = watch::channel(None);
        let (finished, done) = watch::channel(false);
        self.active.lock().unwrap().insert(
            id,
            Active {
                output: output.clone(),
                stop,
                done,
            },
        );
        tokio::spawn(
            self.clone()
                .drive(id, script, start, output, stopped, finished),
        );
        Ok(id)
    }

    /// Records a run that failed before it could start, e.g. a schedule's whose script is gone.
    pub async fn fail(&self, start: &Start, error: &str) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "INSERT INTO runs (script, status, params, user_id, username, source, source_ref,
             error, ended_at)
             VALUES (?, 'failed', ?, ?, ?, ?, ?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             RETURNING id",
        )
        .bind(&start.script)
        .bind(start.params.to_string())
        .bind(start.user_id)
        .bind(&start.username)
        .bind(start.source.as_str())
        .bind(&start.source_ref)
        .bind(error)
        .fetch_one(&self.db)
        .await
    }

    /// Asks a run to stop, and tells whether it was going on.
    pub fn stop(&self, id: i64, by: &str) -> bool {
        match self.active.lock().unwrap().get(&id) {
            Some(active) => {
                active.stop.send_if_modified(|stopped| {
                    let first = stopped.is_none();
                    if first {
                        *stopped = Some(by.to_owned());
                    }
                    first
                });
                true
            }
            None => false,
        }
    }

    /// Waits until the run has ended, for at most `limit`.
    pub async fn wait(&self, id: i64, limit: Duration) {
        let done = self
            .active
            .lock()
            .unwrap()
            .get(&id)
            .map(|active| active.done.clone());
        if let Some(mut done) = done {
            let _ = tokio::time::timeout(limit, done.wait_for(|done| *done)).await;
        }
    }

    /// A running run's output so far, which is newer than what's saved.
    pub fn live_output(&self, id: i64) -> Option<(Vec<u8>, bool)> {
        let active = self.active.lock().unwrap();
        let (bytes, cut, _) = active.get(&id)?.output.snapshot();
        Some((bytes, cut))
    }

    async fn drive(
        self: Arc<Self>,
        id: i64,
        script: Script,
        start: Start,
        output: Output,
        mut stopped: watch::Receiver<Option<String>>,
        finished: watch::Sender<bool>,
    ) {
        let saving = tokio::spawn(self.clone().save_output(id, output.clone()));
        let ended = self
            .execute(id, &script, &start, &output, &mut stopped)
            .await;
        saving.abort();

        let (bytes, cut, _) = output.snapshot();
        let result = sqlx::query(
            "UPDATE runs SET status = ?, exit_code = ?, error = ?, output = ?, output_truncated = ?,
             ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?",
        )
        .bind(ended.status)
        .bind(ended.exit_code)
        .bind(ended.error)
        .bind(bytes)
        .bind(cut)
        .bind(id)
        .execute(&self.db)
        .await;
        if let Err(err) = result {
            tracing::error!(%err, id, "couldn't save a run's end");
        }
        self.active.lock().unwrap().remove(&id);
        let _ = finished.send(true);
    }

    async fn execute(
        &self,
        id: i64,
        script: &Script,
        start: &Start,
        output: &Output,
        stopped: &mut watch::Receiver<Option<String>>,
    ) -> Ended {
        let _slot = tokio::select! {
            slot = self.slots.clone().acquire_owned() => slot.expect("the slots are never closed"),
            by = stopped_by(stopped) => return Ended::stopped(by),
        };
        let result = sqlx::query(
            "UPDATE runs SET status = 'running', started_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?",
        )
        .bind(id)
        .execute(&self.db)
        .await;
        if let Err(err) = result {
            tracing::error!(%err, id, "couldn't mark a run as running");
        }

        let image = tokio::select! {
            image = tokio::time::timeout(PREPARE_TIMEOUT, self.engine.prepare(script, output)) => {
                match image {
                    Ok(Ok(image)) => image,
                    Ok(Err(error)) => return Ended::failed(error),
                    Err(_) => return Ended::failed("getting the image took over 30 minutes"),
                }
            }
            by = stopped_by(stopped) => return Ended::stopped(by),
        };

        let launch = Launch {
            run_id: id,
            script: script.name.clone(),
            image,
            command: script.command.argv(),
            workdir: format!("{}/{}", self.config.container_scripts_dir, script.name),
            env: self.env(id, script, start),
            stdin: start.params.to_string().into_bytes(),
        };
        let kill = Mutex::new(None);
        let timeout_s = start.timeout_s.unwrap_or(script.timeout_s);
        let timeout = Duration::from_secs(timeout_s);
        let stop = async {
            let why = tokio::select! {
                () = tokio::time::sleep(timeout) => Kill::Timeout,
                by = stopped_by(stopped) => Kill::Stop(by),
            };
            *kill.lock().unwrap() = Some(why);
        };
        let result = self.engine.run(launch, output, Box::pin(stop)).await;
        let kill = kill.into_inner().unwrap();
        match (kill, result) {
            (Some(Kill::Timeout), result) => Ended {
                status: "timed_out",
                exit_code: result.ok(),
                error: Some(format!("timed out after {timeout_s} s")),
            },
            (Some(Kill::Stop(by)), result) => Ended {
                exit_code: result.ok(),
                ..Ended::stopped(by)
            },
            (None, Ok(0)) => Ended {
                status: "succeeded",
                exit_code: Some(0),
                error: None,
            },
            (None, Ok(code)) => Ended {
                exit_code: Some(code),
                ..Ended::failed(format!("exited with code {code}"))
            },
            (None, Err(error)) => Ended::failed(error),
        }
    }

    /// The run's env: `HOME`, the script's `env`, the caller's extra env, then the runner's own,
    /// which the others can't override.
    fn env(&self, id: i64, script: &Script, start: &Start) -> Vec<String> {
        let mut env: Vec<(String, String)> = vec![("HOME".into(), "/tmp".into())];
        let mut set = |key: &str, value: String| {
            env.retain(|(existing, _)| existing != key);
            env.push((key.to_owned(), value));
        };
        for (key, value) in script.env.iter().chain(&start.env) {
            if !RESERVED_ENV.contains(&key.as_str()) {
                set(key, value.clone());
            }
        }
        set("BRX_URL", self.config.brx_url.clone());
        set("BRX_API_KEY", self.config.brx_api_key.clone());
        set(
            "BRX_USER_ID",
            start.user_id.map(|id| id.to_string()).unwrap_or_default(),
        );
        set("BRX_USERNAME", start.username.clone());
        set("SCRIPT_NAME", script.name.clone());
        set("SCRIPT_RUN_ID", id.to_string());
        set("SCRIPT_PARAMS", start.params.to_string());
        env.into_iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect()
    }

    /// Saves the output every second while it changes, until aborted.
    async fn save_output(self: Arc<Self>, id: i64, output: Output) {
        let mut saved = 0;
        loop {
            tokio::time::sleep(SAVE_EVERY).await;
            let (bytes, cut, version) = output.snapshot();
            if version == saved {
                continue;
            }
            let result =
                sqlx::query("UPDATE runs SET output = ?, output_truncated = ? WHERE id = ?")
                    .bind(bytes)
                    .bind(cut)
                    .bind(id)
                    .execute(&self.db)
                    .await;
            match result {
                Ok(_) => saved = version,
                Err(err) => tracing::warn!(%err, id, "couldn't save a run's output"),
            }
        }
    }
}

/// Resolves with who stopped the run, once someone does.
async fn stopped_by(stopped: &mut watch::Receiver<Option<String>>) -> String {
    let by = match stopped.wait_for(Option::is_some).await {
        Ok(by) => by.clone(),
        // The sender lives as long as the run: never stopped.
        Err(_) => None,
    };
    match by {
        Some(by) => by,
        None => std::future::pending().await,
    }
}

/// Deletes the runs started over 30 days ago, except each script's last 50. Answers how many.
pub async fn prune(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "DELETE FROM runs
         WHERE status NOT IN ('queued', 'running')
           AND created_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-30 days')
           AND id NOT IN (
               SELECT id FROM (
                   SELECT id, ROW_NUMBER() OVER (PARTITION BY script ORDER BY id DESC) AS newer
                   FROM runs
               ) WHERE newer <= 50
           )",
    )
    .execute(db)
    .await?;
    Ok(result.rows_affected())
}
