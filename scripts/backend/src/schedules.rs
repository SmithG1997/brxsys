//! Scripts run on a cron schedule, and the schedules over HTTP:
//! - `GET /schedules` (each with `next_run_at` and its `last_run`), `GET /schedules/{id}`;
//! - `POST /schedules` `{"script", "cron", "timezone"?, "params"?, "enabled"?, "note"?}`;
//! - `PATCH /schedules/{id}` with any of those fields, `DELETE /schedules/{id}`.
//!
//! The [`Scheduler`] keeps each enabled schedule's next time in memory, counted from when it
//! first saw it: times missed while the package was down (or the schedule was disabled) aren't
//! run afterwards. A schedule whose last run is still queued or running skips its time.

use std::{
    collections::HashMap,
    str::FromStr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use croner::{
    Cron,
    parser::{CronParser, Seconds, Year},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::sync::Notify;

use crate::{
    AppState,
    error::ApiError,
    runner::{MAX_PARAMS, Runner, Source, Start},
    scripts,
    user::User,
};

/// The longest the scheduler sleeps without looking at the schedules again.
const MAX_SLEEP: Duration = Duration::from_secs(60);
/// A time the scheduler wakes up to this much later (the host was suspended, or busy) is
/// missed rather than run late.
const GRACE: chrono::TimeDelta = chrono::TimeDelta::seconds(60);

/// Parses a cron expression: 5 fields (minute, hour, day of month, month, day of week).
pub fn parse_cron(cron: &str) -> Result<Cron, String> {
    CronParser::builder()
        .seconds(Seconds::Disallowed)
        .year(Year::Disallowed)
        .build()
        .parse(cron)
        .map_err(|err| format!("invalid cron expression {cron:?}: {err}"))
}

/// Parses an IANA time zone name, e.g. `Europe/Budapest`.
pub fn parse_timezone(timezone: &str) -> Result<Tz, String> {
    Tz::from_str(timezone).map_err(|_| format!("unknown time zone {timezone:?}"))
}

/// The schedule's first time after `after`, as the wall clock in `timezone` reads it.
pub fn next_after(cron: &Cron, timezone: Tz, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
    cron.find_next_occurrence(&after.with_timezone(&timezone), false)
        .ok()
        .map(|next| next.with_timezone(&Utc))
}

/// A time as the db keeps them.
fn timestamp(time: DateTime<Utc>) -> String {
    time.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// A schedule as stored.
#[derive(Clone, sqlx::FromRow)]
struct Row {
    id: i64,
    script: String,
    cron: String,
    timezone: String,
    params: String,
    enabled: bool,
    note: String,
    user_id: Option<i64>,
    username: String,
    last_skipped_at: Option<String>,
    created_at: String,
    updated_at: String,
}

/// `SELECT` of the schedules' columns, then `$rest`.
macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, script, cron, timezone, params, enabled, note, user_id, username, ",
            "last_skipped_at, created_at, updated_at FROM schedules ",
            $rest
        )
    };
}

impl Row {
    fn params(&self) -> Value {
        serde_json::from_str(&self.params).unwrap_or(Value::Null)
    }

    /// Its next time after `now`, when it's enabled.
    fn next_after(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        if !self.enabled {
            return None;
        }
        let cron = parse_cron(&self.cron).ok()?;
        let timezone = parse_timezone(&self.timezone).ok()?;
        next_after(&cron, timezone, now)
    }
}

/// A schedule's next time, and what it was counted for: a changed cron expression or time zone
/// counts again from now.
struct Due {
    cron: String,
    timezone: String,
    at: Option<DateTime<Utc>>,
}

/// Starts the schedules' runs when they're due.
pub struct Scheduler {
    runner: Arc<Runner>,
    due: Mutex<HashMap<i64, Due>>,
    /// Woken when a schedule changes, so its new time counts.
    changed: Notify,
}

impl Scheduler {
    pub fn new(runner: Arc<Runner>) -> Self {
        Self {
            runner,
            due: Mutex::default(),
            changed: Notify::new(),
        }
    }

    fn db(&self) -> &SqlitePool {
        self.runner.db()
    }

    /// Runs the schedules from now on.
    pub fn start(self: &Arc<Self>) {
        let scheduler = self.clone();
        tokio::spawn(async move {
            loop {
                let now = Utc::now();
                let next = match scheduler.tick(now).await {
                    Ok(next) => next,
                    Err(err) => {
                        tracing::error!(%err, "couldn't run the schedules");
                        None
                    }
                };
                // A time that has passed meanwhile (starting the runs took a while) is due now.
                let sleep = next.map_or(MAX_SLEEP, |next| {
                    (next - Utc::now())
                        .to_std()
                        .unwrap_or(Duration::ZERO)
                        .min(MAX_SLEEP)
                });
                tokio::select! {
                    () = tokio::time::sleep(sleep) => {}
                    () = scheduler.changed.notified() => {}
                }
            }
        });
    }

    /// Tells the loop that a schedule changed.
    fn wake(&self) {
        self.changed.notify_one();
    }

    /// Starts the runs due by `now`, and answers when the next one is due. A schedule seen for
    /// the first time (after a start, or once enabled) only counts its times after `now`.
    pub async fn tick(&self, now: DateTime<Utc>) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
        let schedules: Vec<Row> = sqlx::query_as(select!("WHERE enabled ORDER BY id"))
            .fetch_all(self.db())
            .await?;

        let mut fire = Vec::new();
        let mut earliest: Option<DateTime<Utc>> = None;
        {
            let mut due = self.due.lock().unwrap();
            due.retain(|id, _| schedules.iter().any(|schedule| schedule.id == *id));
            for schedule in &schedules {
                let entry = due.entry(schedule.id).or_insert_with(|| Due {
                    cron: schedule.cron.clone(),
                    timezone: schedule.timezone.clone(),
                    at: schedule.next_after(now),
                });
                if entry.cron != schedule.cron || entry.timezone != schedule.timezone {
                    *entry = Due {
                        cron: schedule.cron.clone(),
                        timezone: schedule.timezone.clone(),
                        at: schedule.next_after(now),
                    };
                }
                if let Some(at) = entry.at.filter(|at| *at <= now) {
                    if now - at <= GRACE {
                        fire.push(schedule.clone());
                    } else {
                        tracing::warn!(id = schedule.id, %at, "missed a schedule's time");
                    }
                    entry.at = schedule.next_after(now);
                }
                if let Some(at) = entry.at {
                    earliest = Some(earliest.map_or(at, |earliest| earliest.min(at)));
                }
            }
        }

        for schedule in fire {
            if let Err(err) = self.fire(&schedule, now).await {
                tracing::error!(%err, id = schedule.id, "couldn't start a schedule's run");
            }
        }
        Ok(earliest)
    }

    /// Starts the schedule's run, unless its last one is still going on. A missing script or
    /// params its schema refuses make a run that failed, saying why.
    async fn fire(&self, schedule: &Row, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
        let source_ref = schedule.id.to_string();
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM runs WHERE source = ? AND source_ref = ?
             AND status IN ('queued', 'running'))",
        )
        .bind(Source::Schedule.as_str())
        .bind(&source_ref)
        .fetch_one(self.db())
        .await?;
        if busy {
            tracing::info!(
                id = schedule.id,
                "skipped a schedule: its last run is going on"
            );
            sqlx::query("UPDATE schedules SET last_skipped_at = ? WHERE id = ?")
                .bind(timestamp(now))
                .bind(schedule.id)
                .execute(self.db())
                .await?;
            return Ok(());
        }

        let start = Start {
            script: schedule.script.clone(),
            params: schedule.params(),
            user_id: schedule.user_id,
            username: schedule.username.clone(),
            source: Source::Schedule,
            source_ref: Some(source_ref),
            env: Vec::new(),
            timeout_s: None,
        };
        match self.runner.start(start.clone()).await {
            Ok(_) => Ok(()),
            Err(ApiError::NotFound(error) | ApiError::BadRequest(error)) => {
                self.runner.fail(&start, &error).await.map(|_| ())
            }
            Err(err) => {
                tracing::error!(?err, id = schedule.id, "couldn't start a schedule's run");
                Ok(())
            }
        }
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/schedules", get(list).post(create))
        .route("/schedules/{id}", get(show).patch(update).delete(delete))
}

/// A schedule's (or a script's) last run, in short.
#[derive(Serialize, sqlx::FromRow)]
pub struct LastRun {
    id: i64,
    /// queued, running, succeeded, failed, timed_out or stopped.
    status: String,
    error: Option<String>,
    created_at: String,
    started_at: Option<String>,
    ended_at: Option<String>,
}

#[derive(Serialize)]
pub struct ScheduleView {
    id: i64,
    script: String,
    cron: String,
    timezone: String,
    params: Value,
    enabled: bool,
    note: String,
    /// Who made it: its runs run as them.
    user_id: Option<i64>,
    username: String,
    /// When it's due next; none while it's disabled.
    next_run_at: Option<String>,
    last_run: Option<LastRun>,
    /// The last time it was due while its last run was still going on.
    last_skipped_at: Option<String>,
    created_at: String,
    updated_at: String,
}

async fn view(db: &SqlitePool, row: Row, now: DateTime<Utc>) -> Result<ScheduleView, ApiError> {
    let last_run: Option<LastRun> = sqlx::query_as(
        "SELECT id, status, error, created_at, started_at, ended_at FROM runs
         WHERE source = ? AND source_ref = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(Source::Schedule.as_str())
    .bind(row.id.to_string())
    .fetch_optional(db)
    .await?;
    Ok(ScheduleView {
        next_run_at: row.next_after(now).map(timestamp),
        params: row.params(),
        last_run,
        id: row.id,
        script: row.script,
        cron: row.cron,
        timezone: row.timezone,
        enabled: row.enabled,
        note: row.note,
        user_id: row.user_id,
        username: row.username,
        last_skipped_at: row.last_skipped_at,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

async fn find(db: &SqlitePool, id: i64) -> Result<Row, ApiError> {
    sqlx::query_as(select!("WHERE id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("there's no schedule {id}")))
}

async fn list(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<Vec<ScheduleView>>, ApiError> {
    Ok(Json(views(&state, None).await?))
}

/// The schedules, or only the script's.
pub async fn views(state: &AppState, script: Option<&str>) -> Result<Vec<ScheduleView>, ApiError> {
    let db = state.runner.db();
    let rows: Vec<Row> = sqlx::query_as(select!("WHERE ?1 IS NULL OR script = ?1 ORDER BY id"))
        .bind(script)
        .fetch_all(db)
        .await?;
    let now = Utc::now();
    let mut views = Vec::with_capacity(rows.len());
    for row in rows {
        views.push(view(db, row, now).await?);
    }
    Ok(views)
}

/// Each script's next scheduled time, of its enabled schedules.
pub async fn next_runs(state: &AppState) -> Result<HashMap<String, String>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(select!("WHERE enabled"))
        .fetch_all(state.runner.db())
        .await?;
    let now = Utc::now();
    let mut next: HashMap<String, DateTime<Utc>> = HashMap::new();
    for row in rows {
        if let Some(at) = row.next_after(now) {
            next.entry(row.script)
                .and_modify(|earliest| *earliest = (*earliest).min(at))
                .or_insert(at);
        }
    }
    Ok(next
        .into_iter()
        .map(|(script, at)| (script, timestamp(at)))
        .collect())
}

async fn show(
    State(state): State<AppState>,
    _user: User,
    Path(id): Path<i64>,
) -> Result<Json<ScheduleView>, ApiError> {
    let db = state.runner.db();
    let row = find(db, id).await?;
    Ok(Json(view(db, row, Utc::now()).await?))
}

/// Checks that the script is there and takes the params; a schedule is saved only then.
async fn check_script(runner: &Runner, name: &str, params: &Value) -> Result<(), ApiError> {
    let script = scripts::load(runner.scripts_dir(), name)
        .await
        .ok_or_else(|| ApiError::BadRequest(format!("there's no script named {name:?}")))?
        .map_err(|error| ApiError::BadRequest(format!("{name}/{}: {error}", scripts::FILE)))?;
    let size = params.to_string().len();
    if size > MAX_PARAMS {
        return Err(ApiError::BadRequest(format!(
            "params are {size} bytes as JSON, over the limit of {MAX_PARAMS}"
        )));
    }
    script.check_params(params).map_err(ApiError::BadRequest)
}

fn bad_request(error: String) -> ApiError {
    ApiError::BadRequest(error)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSchedule {
    pub script: String,
    pub cron: String,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
}

async fn create(
    State(state): State<AppState>,
    user: User,
    Json(body): Json<NewSchedule>,
) -> Result<(StatusCode, Json<ScheduleView>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(insert(&state, &user, body).await?),
    ))
}

/// Makes a schedule whose runs run as `user`.
pub async fn insert(
    state: &AppState,
    user: &User,
    body: NewSchedule,
) -> Result<ScheduleView, ApiError> {
    let cron = body.cron.trim().to_owned();
    parse_cron(&cron).map_err(bad_request)?;
    let timezone =
        parse_timezone(body.timezone.as_deref().unwrap_or("UTC").trim()).map_err(bad_request)?;
    let params = body.params.unwrap_or_else(|| json!({}));
    check_script(&state.runner, &body.script, &params).await?;

    let db = state.runner.db();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO schedules (script, cron, timezone, params, enabled, note, user_id, username)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&body.script)
    .bind(&cron)
    .bind(timezone.name())
    .bind(params.to_string())
    .bind(body.enabled.unwrap_or(true))
    .bind(body.note.unwrap_or_default())
    .bind(user.id)
    .bind(&user.name)
    .fetch_one(db)
    .await?;
    state.scheduler.wake();
    let row = find(db, id).await?;
    view(db, row, Utc::now()).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleChange {
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub cron: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Changes the fields given. The script and params are checked again only when one of them
/// changes, so a schedule whose script is gone can still be disabled.
async fn update(
    State(state): State<AppState>,
    _user: User,
    Path(id): Path<i64>,
    Json(change): Json<ScheduleChange>,
) -> Result<Json<ScheduleView>, ApiError> {
    Ok(Json(change_schedule(&state, id, change).await?))
}

/// Changes the fields given (see [`update`]).
pub async fn change_schedule(
    state: &AppState,
    id: i64,
    change: ScheduleChange,
) -> Result<ScheduleView, ApiError> {
    let db = state.runner.db();
    let mut row = find(db, id).await?;
    if let Some(cron) = change.cron {
        let cron = cron.trim().to_owned();
        parse_cron(&cron).map_err(bad_request)?;
        row.cron = cron;
    }
    if let Some(timezone) = change.timezone {
        row.timezone = parse_timezone(timezone.trim())
            .map_err(bad_request)?
            .name()
            .to_owned();
    }
    if change.script.is_some() || change.params.is_some() {
        let params = change.params.unwrap_or_else(|| row.params());
        let script = change.script.unwrap_or(row.script);
        check_script(&state.runner, &script, &params).await?;
        row.script = script;
        row.params = params.to_string();
    }
    if let Some(enabled) = change.enabled {
        row.enabled = enabled;
    }
    if let Some(note) = change.note {
        row.note = note;
    }

    sqlx::query(
        "UPDATE schedules SET script = ?, cron = ?, timezone = ?, params = ?, enabled = ?,
         note = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?",
    )
    .bind(&row.script)
    .bind(&row.cron)
    .bind(&row.timezone)
    .bind(&row.params)
    .bind(row.enabled)
    .bind(&row.note)
    .bind(id)
    .execute(db)
    .await?;
    state.scheduler.wake();
    let row = find(db, id).await?;
    view(db, row, Utc::now()).await
}

/// Deletes the schedule; its runs stay.
async fn delete(
    State(state): State<AppState>,
    _user: User,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    remove(&state, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes the schedule; its runs stay.
pub async fn remove(state: &AppState, id: i64) -> Result<(), ApiError> {
    let result = sqlx::query("DELETE FROM schedules WHERE id = ?")
        .bind(id)
        .execute(state.runner.db())
        .await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound(format!("there's no schedule {id}")));
    }
    state.scheduler.wake();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(time).unwrap().to_utc()
    }

    fn next(cron: &str, timezone: &str, after: &str) -> String {
        let cron = parse_cron(cron).unwrap();
        let timezone = parse_timezone(timezone).unwrap();
        timestamp(next_after(&cron, timezone, at(after)).unwrap())
    }

    #[test]
    fn next_times_in_utc() {
        assert_eq!(
            next("*/15 * * * *", "UTC", "2026-11-15T10:07:30Z"),
            "2026-11-15T10:15:00.000Z"
        );
        // Strictly after: a time that's due now counts the next one.
        assert_eq!(
            next("* * * * *", "UTC", "2026-11-15T10:07:00Z"),
            "2026-11-15T10:08:00.000Z"
        );
        assert_eq!(
            next("0 9 * * 1", "UTC", "2026-11-15T10:00:00Z"),
            "2026-11-16T09:00:00.000Z"
        );
        assert_eq!(
            next("30 4 1 1 *", "UTC", "2026-11-15T10:00:00Z"),
            "2027-01-01T04:30:00.000Z"
        );
    }

    #[test]
    fn next_times_follow_the_time_zone() {
        // 9:00 in New York is 14:00 UTC in winter and 13:00 in summer.
        assert_eq!(
            next("0 9 * * *", "America/New_York", "2026-11-15T10:00:00Z"),
            "2026-11-15T14:00:00.000Z"
        );
        assert_eq!(
            next("0 9 * * *", "America/New_York", "2026-07-01T10:00:00Z"),
            "2026-07-01T13:00:00.000Z"
        );
        assert_eq!(
            next("0 9 * * *", "Asia/Kolkata", "2026-11-15T00:00:00Z"),
            "2026-11-15T03:30:00.000Z"
        );
    }

    #[test]
    fn next_times_across_daylight_saving_changes() {
        // Budapest springs forward at 2:00 on 2026-03-29 (to 3:00): 2:30 doesn't happen that
        // day, and the job runs right after the gap instead.
        assert_eq!(
            next("30 2 * * *", "Europe/Budapest", "2026-03-28T23:00:00Z"),
            "2026-03-29T01:00:00.000Z"
        );
        // And falls back at 3:00 on 2026-10-25 (to 2:00): 2:30 happens twice, the job runs once.
        let first = next("30 2 * * *", "Europe/Budapest", "2026-10-24T23:00:00Z");
        assert_eq!(first, "2026-10-25T00:30:00.000Z");
        assert_eq!(
            next("30 2 * * *", "Europe/Budapest", "2026-10-25T00:30:00Z"),
            "2026-10-26T01:30:00.000Z"
        );
        // An hourly job runs every real hour through both.
        assert_eq!(
            next("0 * * * *", "Europe/Budapest", "2026-03-29T00:30:00Z"),
            "2026-03-29T01:00:00.000Z"
        );
        assert_eq!(
            next("0 * * * *", "Europe/Budapest", "2026-10-25T00:30:00Z"),
            "2026-10-25T01:00:00.000Z"
        );
    }

    #[test]
    fn bad_cron_expressions_and_time_zones_are_refused() {
        for cron in [
            "",
            "* * * *",
            "* * * * * *",
            "61 * * * *",
            "* * * * mon-xyz",
            "nonsense",
        ] {
            assert!(parse_cron(cron).is_err(), "{cron:?}");
        }
        for cron in [
            "* * * * *",
            "*/15 9-17 * * 1-5",
            "0 0 1 jan *",
            "0 12 * * sun",
        ] {
            assert!(parse_cron(cron).is_ok(), "{cron:?}");
        }
        assert!(parse_timezone("Europe/Budapest").is_ok());
        assert!(parse_timezone("UTC").is_ok());
        assert_eq!(
            parse_timezone("Mars/Olympus").unwrap_err(),
            "unknown time zone \"Mars/Olympus\""
        );
    }
}
