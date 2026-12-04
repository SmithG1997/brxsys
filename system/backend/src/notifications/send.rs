//! `POST /api/notifications`: a notification to every device of a user.

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{Json, extract::State};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::future::join_all;
use sea_query::{Expr, ExprTrait, Query};
use serde::{Deserialize, Serialize};

use super::{
    Notifications,
    devices::PushDevices,
    history,
    push::{self, MAX_PAYLOAD_LEN, Outcome, Subscription},
};
use crate::{auth::Caller, db::BuildSqlite, error::ApiError, users};

const MAX_TITLE_LEN: usize = 200;
const MAX_BODY_LEN: usize = 2000;
const MAX_URL_LEN: usize = 500;
const MAX_TAG_LEN: usize = 100;

/// Notifications per recipient within [`RATE_WINDOW`].
const RATE_LIMIT: usize = 30;
const RATE_WINDOW: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
pub struct SendRequest {
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    tag: Option<String>,
    /// The recipient's username; the caller's user by default.
    #[serde(default)]
    user: Option<String>,
}

/// What the service worker gets, encrypted.
#[derive(Serialize)]
struct Payload<'a> {
    title: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<&'a str>,
}

#[derive(Serialize)]
pub struct SendResult {
    /// The stored notification's, in the recipient's history.
    id: i64,
    delivered: usize,
    failed: usize,
}

/// Stores a notification in the recipient's history and sends it to every device of theirs (none is
/// fine): `user` if given, else the caller's user. Devices whose push service says the subscription is gone are deleted; other failures are
/// logged and counted, and don't fail the call.
pub async fn send(
    caller: Caller,
    State(state): State<Notifications>,
    Json(req): Json<SendRequest>,
) -> Result<Json<SendResult>, ApiError> {
    if req.title.trim().is_empty() {
        return Err(ApiError::BadRequest("title is required".into()));
    }
    check_len("title", Some(&req.title), MAX_TITLE_LEN)?;
    check_len("body", req.body.as_deref(), MAX_BODY_LEN)?;
    check_len("url", req.url.as_deref(), MAX_URL_LEN)?;
    check_len("tag", req.tag.as_deref(), MAX_TAG_LEN)?;
    let payload = serde_json::to_vec(&Payload {
        title: &req.title,
        body: req.body.as_deref(),
        url: req.url.as_deref(),
        tag: req.tag.as_deref(),
    })
    .map_err(ApiError::internal)?;
    // Multi-byte characters and JSON escapes can take it over what fits in one push.
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(ApiError::BadRequest(format!(
            "the notification is too large: {} bytes of JSON, at most {MAX_PAYLOAD_LEN}",
            payload.len()
        )));
    }

    let (user_id, username) = match (&req.user, caller.user()) {
        (Some(username), _) => {
            let user = users::find_by_username(&state.db, username)
                .await?
                .ok_or(ApiError::NotFound)?;
            (user.id, user.username)
        }
        (None, Some(user)) => (user.id, user.username.clone()),
        (None, None) => return Err(ApiError::BadRequest("no user: pass \"user\"".into())),
    };
    if !state.rate_limit.allow(user_id) {
        return Err(ApiError::TooManyRequests(format!(
            "more than {RATE_LIMIT} notifications a minute to {username}"
        )));
    }
    let id = history::store(
        &state.db,
        history::New {
            user_id,
            title: &req.title,
            body: req.body.as_deref(),
            url: req.url.as_deref(),
            tag: req.tag.as_deref(),
        },
    )
    .await?;

    let (sql, values) = Query::select()
        .columns([
            PushDevices::Id,
            PushDevices::Endpoint,
            PushDevices::P256dh,
            PushDevices::Auth,
        ])
        .from(PushDevices::Table)
        .and_where(Expr::col(PushDevices::UserId).eq(user_id))
        .build_sqlite();
    let devices: Vec<(i64, String, String, String)> = sqlx::query_as_with(sql, values)
        .fetch_all(&state.db)
        .await?;

    // In parallel, each with its own timeout, so a slow push service holds up only itself.
    let outcomes = join_all(devices.into_iter().map(|(id, endpoint, p256dh, auth)| {
        let state = &state;
        let payload = &payload;
        async move {
            let outcome = match (URL_SAFE_NO_PAD.decode(p256dh), URL_SAFE_NO_PAD.decode(auth)) {
                (Ok(p256dh), Ok(auth)) => {
                    let subscription = Subscription {
                        endpoint,
                        p256dh,
                        auth,
                    };
                    push::send(
                        &state.http,
                        &state.vapid,
                        &subscription,
                        payload,
                        state.push_timeout,
                    )
                    .await
                }
                _ => Outcome::Failed("the stored keys aren't base64url".into()),
            };
            (id, outcome)
        }
    }))
    .await;

    let mut delivered = Vec::new();
    let mut gone = Vec::new();
    let mut failed = 0;
    for (id, outcome) in outcomes {
        match outcome {
            Outcome::Delivered => delivered.push(id),
            Outcome::Gone => {
                tracing::info!(device = id, user = %username, "push subscription gone, deleting the device");
                gone.push(id);
                failed += 1;
            }
            Outcome::Failed(err) => {
                tracing::warn!(device = id, user = %username, %err, "push failed");
                failed += 1;
            }
        }
    }
    if !delivered.is_empty() {
        let (sql, values) = Query::update()
            .table(PushDevices::Table)
            .value(PushDevices::LastUsedAt, Expr::current_timestamp())
            .and_where(Expr::col(PushDevices::Id).is_in(delivered.iter().copied()))
            .build_sqlite();
        sqlx::query_with(sql, values).execute(&state.db).await?;
    }
    if !gone.is_empty() {
        let (sql, values) = Query::delete()
            .from_table(PushDevices::Table)
            .and_where(Expr::col(PushDevices::Id).is_in(gone))
            .build_sqlite();
        sqlx::query_with(sql, values).execute(&state.db).await?;
    }
    Ok(Json(SendResult {
        id,
        delivered: delivered.len(),
        failed,
    }))
}

fn check_len(field: &str, value: Option<&str>, max: usize) -> Result<(), ApiError> {
    match value {
        Some(value) if value.chars().count() > max => Err(ApiError::BadRequest(format!(
            "{field} is longer than {max} characters"
        ))),
        _ => Ok(()),
    }
}

/// Notifications sent to each user in the last [`RATE_WINDOW`], kept in memory.
#[derive(Default)]
pub struct RateLimit {
    sent: Mutex<HashMap<i64, VecDeque<Instant>>>,
}

impl RateLimit {
    /// Counts a notification to `user` if it's within the limit.
    fn allow(&self, user: i64) -> bool {
        let now = Instant::now();
        let mut sent = self.sent.lock().unwrap();
        // Forget users with nothing in the window, so the map doesn't grow.
        sent.retain(|_, times| {
            while times
                .front()
                .is_some_and(|time| now.duration_since(*time) >= RATE_WINDOW)
            {
                times.pop_front();
            }
            !times.is_empty()
        });
        let times = sent.entry(user).or_default();
        if times.len() >= RATE_LIMIT {
            return false;
        }
        times.push_back(now);
        true
    }
}
