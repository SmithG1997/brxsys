//! The notifications each user was sent, for the notification center: stored by
//! `POST /api/notifications`, listed, marked as seen and cleared by their user, and deleted after
//! [`EXPIRY`].

use std::time::Duration;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
};
use sea_query::{Expr, ExprTrait, Iden, Order, Query};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};

use super::Notifications;
use crate::{
    auth::AuthUser,
    db::{BuildSqlite, utc},
    error::ApiError,
};

/// How long a notification is kept: older ones are left out of the list and swept.
pub const EXPIRY: Duration = Duration::from_secs(3 * 24 * 60 * 60);
/// How often expired notifications are deleted.
const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// The most notifications kept per user: a new one deletes the oldest over it.
pub(super) const MAX_PER_USER: u64 = 500;
/// The most ids one `seen` call takes.
const MAX_SEEN_IDS: usize = 1000;

#[derive(Iden)]
enum History {
    #[iden = "notifications"]
    Table,
    Id,
    UserId,
    Title,
    Body,
    Url,
    Tag,
    CreatedAt,
    SeenAt,
}

const COLUMNS: [History; 7] = [
    History::Id,
    History::Title,
    History::Body,
    History::Url,
    History::Tag,
    History::CreatedAt,
    History::SeenAt,
];

/// `created_at` is newer than [`EXPIRY`]: notifications the user still sees.
fn not_expired() -> Expr {
    Expr::col(History::CreatedAt).gt(Expr::cust_with_values(
        "datetime('now', ?)",
        [format!("-{} seconds", EXPIRY.as_secs())],
    ))
}

/// A notification to store.
pub(super) struct New<'a> {
    pub user_id: i64,
    pub title: &'a str,
    pub body: Option<&'a str>,
    pub url: Option<&'a str>,
    pub tag: Option<&'a str>,
}

/// Stores a notification for its user and returns its id. One with the same tag is replaced, and
/// the oldest over [`MAX_PER_USER`] are deleted.
pub(super) async fn store(db: &SqlitePool, new: New<'_>) -> Result<i64, sqlx::Error> {
    // IMMEDIATE takes the write lock up front, so two notifications with one tag at once can't
    // both stay.
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(tag) = new.tag {
        let (sql, values) = Query::delete()
            .from_table(History::Table)
            .and_where(Expr::col(History::UserId).eq(new.user_id))
            .and_where(Expr::col(History::Tag).eq(tag))
            .build_sqlite();
        sqlx::query_with(sql, values).execute(&mut *tx).await?;
    }
    let (sql, values) = Query::insert()
        .into_table(History::Table)
        .columns([
            History::UserId,
            History::Title,
            History::Body,
            History::Url,
            History::Tag,
        ])
        .values_panic([
            new.user_id.into(),
            new.title.into(),
            new.body.map(str::to_owned).into(),
            new.url.map(str::to_owned).into(),
            new.tag.map(str::to_owned).into(),
        ])
        .returning_col(History::Id)
        .build_sqlite();
    let id: i64 = sqlx::query_scalar_with(sql, values)
        .fetch_one(&mut *tx)
        .await?;
    let (sql, values) = Query::delete()
        .from_table(History::Table)
        .and_where(Expr::col(History::UserId).eq(new.user_id))
        .and_where(
            Expr::col(History::Id).not_in_subquery(
                Query::select()
                    .column(History::Id)
                    .from(History::Table)
                    .and_where(Expr::col(History::UserId).eq(new.user_id))
                    .order_by(History::Id, Order::Desc)
                    .limit(MAX_PER_USER)
                    .take(),
            ),
        )
        .build_sqlite();
    sqlx::query_with(sql, values).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(id)
}

#[derive(FromRow)]
struct NotificationRow {
    id: i64,
    title: String,
    body: Option<String>,
    url: Option<String>,
    tag: Option<String>,
    created_at: String,
    seen_at: Option<String>,
}

#[derive(Serialize)]
pub struct NotificationView {
    id: i64,
    title: String,
    body: Option<String>,
    url: Option<String>,
    tag: Option<String>,
    created_at: String,
    seen_at: Option<String>,
}

impl From<NotificationRow> for NotificationView {
    fn from(row: NotificationRow) -> Self {
        Self {
            id: row.id,
            title: row.title,
            body: row.body,
            url: row.url,
            tag: row.tag,
            created_at: utc(&row.created_at),
            seen_at: row.seen_at.as_deref().map(utc),
        }
    }
}

#[derive(Serialize)]
pub struct NotificationList {
    /// Newest first.
    notifications: Vec<NotificationView>,
    /// How many of them aren't seen yet.
    unseen: usize,
}

/// The caller's own notifications from the last [`EXPIRY`], newest first, even before the sweep
/// has deleted older ones.
pub async fn list(
    user: AuthUser,
    State(state): State<Notifications>,
) -> Result<Json<NotificationList>, ApiError> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(History::Table)
        .and_where(Expr::col(History::UserId).eq(user.id))
        .and_where(not_expired())
        .order_by(History::Id, Order::Desc)
        .build_sqlite();
    let rows: Vec<NotificationRow> = sqlx::query_as_with(sql, values)
        .fetch_all(&state.db)
        .await?;
    let unseen = rows.iter().filter(|row| row.seen_at.is_none()).count();
    Ok(Json(NotificationList {
        notifications: rows.into_iter().map(NotificationView::from).collect(),
        unseen,
    }))
}

#[derive(Deserialize)]
struct SeenRequest {
    /// Just these; all of the caller's if left out.
    #[serde(default)]
    ids: Option<Vec<i64>>,
}

/// Marks the caller's notifications as seen: all of them with no body (or no `ids`), else the
/// given ones. Ids that aren't the caller's are left alone; ones seen already keep their time.
pub async fn seen(
    user: AuthUser,
    State(state): State<Notifications>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    // Parsed by hand, so a call without a body (or without a Content-Type) means "all".
    let req = if body.iter().all(u8::is_ascii_whitespace) {
        SeenRequest { ids: None }
    } else {
        serde_json::from_slice(&body)
            .map_err(|err| ApiError::BadRequest(format!("invalid body: {err}")))?
    };
    let mut update = Query::update();
    update
        .table(History::Table)
        .value(History::SeenAt, Expr::current_timestamp())
        .and_where(Expr::col(History::UserId).eq(user.id))
        .and_where(Expr::col(History::SeenAt).is_null());
    if let Some(ids) = req.ids {
        if ids.len() > MAX_SEEN_IDS {
            return Err(ApiError::BadRequest(format!(
                "at most {MAX_SEEN_IDS} ids at once"
            )));
        }
        if ids.is_empty() {
            return Ok(StatusCode::NO_CONTENT);
        }
        update.and_where(Expr::col(History::Id).is_in(ids));
    }
    let (sql, values) = update.build_sqlite();
    sqlx::query_with(sql, values).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Clears one of the caller's notifications.
pub async fn remove(
    user: AuthUser,
    State(state): State<Notifications>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let (sql, values) = Query::delete()
        .from_table(History::Table)
        .and_where(Expr::col(History::Id).eq(id))
        .and_where(Expr::col(History::UserId).eq(user.id))
        .build_sqlite();
    let result = sqlx::query_with(sql, values).execute(&state.db).await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Clears all of the caller's notifications.
pub async fn clear(
    user: AuthUser,
    State(state): State<Notifications>,
) -> Result<StatusCode, ApiError> {
    let (sql, values) = Query::delete()
        .from_table(History::Table)
        .and_where(Expr::col(History::UserId).eq(user.id))
        .build_sqlite();
    sqlx::query_with(sql, values).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes every notification older than [`EXPIRY`], returning how many.
pub async fn sweep(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let (sql, values) = Query::delete()
        .from_table(History::Table)
        .and_where(not_expired().not())
        .build_sqlite();
    Ok(sqlx::query_with(sql, values)
        .execute(db)
        .await?
        .rows_affected())
}

/// Sweeps expired notifications now and then every [`SWEEP_INTERVAL`], for as long as the system
/// runs.
pub async fn sweep_periodically(db: SqlitePool) {
    let mut interval = tokio::time::interval(SWEEP_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        // The first tick is immediate: one sweep at start.
        interval.tick().await;
        match sweep(&db).await {
            Ok(0) => {}
            Ok(deleted) => tracing::info!(deleted, "swept expired notifications"),
            Err(err) => tracing::warn!(%err, "failed to sweep expired notifications"),
        }
    }
}
