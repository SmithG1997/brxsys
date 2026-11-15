//! Scripts and their runs over HTTP:
//! - `GET /scripts`: every script, the broken ones with their `error`, each with its `last_run`
//!   and `next_run_at` (the earliest of its enabled schedules);
//! - `POST /scripts/{name}/runs` `{"params": {...}, "wait_s": 0..60}`: starts a run, and with
//!   `wait_s` answers when it has ended or the time is up;
//! - `GET /runs?script=&limit=` (newest first, without output), `GET /runs/{id}` (with it),
//!   `POST /runs/{id}/stop`.

use std::{collections::HashMap, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::{
    AppState,
    error::ApiError,
    runner::{Source, Start},
    schedules::{self, LastRun},
    scripts::{self, Command, Image},
    user::User,
};

/// The longest a start may wait for its run to end.
const MAX_WAIT_S: u64 = 60;
/// How long a stop waits for the run to end before answering.
const STOP_WAIT: Duration = Duration::from_secs(15);
const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 500;

/// The run's columns, with `$output` as the output (`x''` to leave it out).
macro_rules! columns {
    ($output:literal) => {
        concat!(
            "id, script, status, params, exit_code, error, ",
            $output,
            " AS output, output_truncated, user_id, username, source, source_ref, created_at, ",
            "started_at, ended_at"
        )
    };
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/scripts", get(list_scripts))
        .route("/scripts/{name}/runs", post(start_run))
        .route("/runs", get(list_runs))
        .route("/runs/{id}", get(get_run))
        .route("/runs/{id}/stop", post(stop_run))
}

#[derive(Serialize)]
pub struct ScriptView {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<Command>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parameters: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout_s: Option<u64>,
    /// What's wrong with its folder or `script.yml`; it can't run until that's fixed.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_run: Option<LastRun>,
    /// When one of its schedules runs it next.
    #[serde(skip_serializing_if = "Option::is_none")]
    next_run_at: Option<String>,
}

/// A script's newest run.
#[derive(sqlx::FromRow)]
struct Latest {
    script: String,
    #[sqlx(flatten)]
    run: LastRun,
}

async fn list_scripts(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<Vec<ScriptView>>, ApiError> {
    Ok(Json(scripts(&state).await?))
}

/// Every script, the broken ones with their `error`, with its last run and next scheduled time.
pub async fn scripts(state: &AppState) -> Result<Vec<ScriptView>, ApiError> {
    let listed = scripts::list(state.runner.scripts_dir()).await?;
    let latest: Vec<Latest> = sqlx::query_as(
        "SELECT script, id, status, error, created_at, started_at, ended_at FROM runs
         WHERE id IN (SELECT MAX(id) FROM runs GROUP BY script)",
    )
    .fetch_all(state.runner.db())
    .await?;
    let mut last_runs: HashMap<String, LastRun> = latest
        .into_iter()
        .map(|latest| (latest.script, latest.run))
        .collect();
    let mut next_runs = schedules::next_runs(state).await?;
    let views = listed
        .into_iter()
        .map(|listed| {
            let last_run = last_runs.remove(&listed.name);
            let next_run_at = next_runs.remove(&listed.name);
            match listed.script {
                Ok(script) => {
                    let (image, build) = match script.image {
                        Image::Pull(image) => (Some(image), None),
                        Image::Build(dockerfile) => (None, Some(dockerfile)),
                    };
                    ScriptView {
                        name: listed.name,
                        description: script.description,
                        image,
                        build,
                        command: Some(script.command),
                        parameters: script.parameters,
                        timeout_s: Some(script.timeout_s),
                        error: None,
                        last_run,
                        next_run_at,
                    }
                }
                Err(error) => ScriptView {
                    name: listed.name,
                    description: None,
                    image: None,
                    build: None,
                    command: None,
                    parameters: None,
                    timeout_s: None,
                    error: Some(error),
                    last_run,
                    next_run_at,
                },
            }
        })
        .collect();
    Ok(views)
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartBody {
    #[serde(default)]
    params: Option<Value>,
    #[serde(default)]
    wait_s: Option<u64>,
}

async fn start_run(
    State(state): State<AppState>,
    user: User,
    Path(name): Path<String>,
    body: Option<Json<StartBody>>,
) -> Result<(StatusCode, Json<Run>), ApiError> {
    let body = body.map(|Json(body)| body).unwrap_or_default();
    let wait_s = body.wait_s.unwrap_or(0);
    if wait_s > MAX_WAIT_S {
        return Err(ApiError::BadRequest(format!(
            "wait_s can be at most {MAX_WAIT_S}"
        )));
    }
    let params = match body.params {
        None | Some(Value::Null) => json!({}),
        Some(params) => params,
    };
    let id = state
        .runner
        .start(Start {
            script: name,
            params,
            user_id: user.id,
            username: user.name,
            source: Source::Api,
            source_ref: None,
            env: Vec::new(),
        })
        .await?;
    if wait_s > 0 {
        state.runner.wait(id, Duration::from_secs(wait_s)).await;
    }
    Ok((StatusCode::CREATED, Json(run(&state, id).await?)))
}

#[derive(Deserialize)]
struct ListQuery {
    script: Option<String>,
    limit: Option<i64>,
}

async fn list_runs(
    State(state): State<AppState>,
    _user: User,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Run>>, ApiError> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(ApiError::BadRequest(format!(
            "limit must be 1 to {MAX_LIMIT}"
        )));
    }
    Ok(Json(list(&state, query.script, limit).await?))
}

/// The latest runs, of one script or of all, newest first, without their output.
pub async fn list(
    state: &AppState,
    script: Option<String>,
    limit: i64,
) -> Result<Vec<Run>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!("x''"),
        " FROM runs WHERE ?1 IS NULL OR script = ?1 ORDER BY id DESC LIMIT ?2"
    ))
    .bind(script)
    .bind(limit)
    .fetch_all(state.runner.db())
    .await?;
    Ok(rows.into_iter().map(|row| row.into_run(false)).collect())
}

async fn get_run(
    State(state): State<AppState>,
    _user: User,
    Path(id): Path<i64>,
) -> Result<Json<Run>, ApiError> {
    Ok(Json(run(&state, id).await?))
}

async fn stop_run(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<i64>,
) -> Result<Json<Run>, ApiError> {
    if !state.runner.stop(id, &user.name) {
        let ended = run(&state, id).await?;
        return Err(ApiError::Conflict(format!(
            "the run has already ended: {}",
            ended.status
        )));
    }
    state.runner.wait(id, STOP_WAIT).await;
    Ok(Json(run(&state, id).await?))
}

/// The run with its output: the live one while it's going on.
pub async fn run(state: &AppState, id: i64) -> Result<Run, ApiError> {
    let row = find(state.runner.db(), id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("there's no run {id}")))?;
    let mut run = row.into_run(true);
    if let Some((bytes, cut)) = state.runner.live_output(id) {
        run.output = Some(String::from_utf8_lossy(&bytes).into_owned());
        run.output_truncated = cut;
    }
    Ok(run)
}

async fn find(db: &SqlitePool, id: i64) -> Result<Option<Row>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT ",
        columns!("output"),
        " FROM runs WHERE id = ?"
    ))
    .bind(id)
    .fetch_optional(db)
    .await
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    script: String,
    status: String,
    params: String,
    exit_code: Option<i64>,
    error: Option<String>,
    output: Vec<u8>,
    output_truncated: bool,
    user_id: Option<i64>,
    username: String,
    source: String,
    source_ref: Option<String>,
    created_at: String,
    started_at: Option<String>,
    ended_at: Option<String>,
}

#[derive(Serialize)]
pub struct Run {
    pub id: i64,
    pub script: String,
    /// queued, running, succeeded, failed, timed_out or stopped.
    pub status: String,
    pub params: Value,
    pub exit_code: Option<i64>,
    /// Why it ended as it did, unless it exited 0.
    pub error: Option<String>,
    /// stdout and stderr together: the last 1 MB. Only on a single run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Whether the start of the output was cut off.
    pub output_truncated: bool,
    pub user_id: Option<i64>,
    pub username: String,
    pub source: String,
    pub source_ref: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

impl Run {
    /// Whether it has ended: its status won't change any more.
    pub fn ended(&self) -> bool {
        !matches!(self.status.as_str(), "queued" | "running")
    }
}

impl Row {
    fn into_run(self, with_output: bool) -> Run {
        Run {
            id: self.id,
            script: self.script,
            status: self.status,
            params: serde_json::from_str(&self.params).unwrap_or(Value::Null),
            exit_code: self.exit_code,
            error: self.error,
            output: with_output.then(|| String::from_utf8_lossy(&self.output).into_owned()),
            output_truncated: self.output_truncated,
            user_id: self.user_id,
            username: self.username,
            source: self.source,
            source_ref: self.source_ref,
            created_at: self.created_at,
            started_at: self.started_at,
            ended_at: self.ended_at,
        }
    }
}
