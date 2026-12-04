//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`, and their
//! username in `X-Brxsys-Username`.

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, request::Parts},
    middleware::Next,
    response::Response,
};
use sqlx::SqlitePool;

use crate::{AppState, error::ApiError};

/// The signed-in user's id. Everything in the chat belongs to one user and is only shown to them.
#[derive(Clone, Copy)]
pub struct User(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        user_id(&parts.headers).map(Self).ok_or(ApiError::Unauthorized)
    }
}

fn user_id(headers: &HeaderMap) -> Option<i64> {
    headers
        .get("x-brxsys-user")
        .and_then(|value| value.to_str().ok())
        .and_then(|id| id.parse().ok())
}

/// Keeps the username the proxy names with a request, for the runs' system prompt: the agent only
/// learns it from requests, and a run may start without one (a queued message, a subagent). It's
/// only written when it's new or changed, so most requests just read it.
pub async fn remember_username(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let username = headers
        .get("x-brxsys-username")
        .and_then(|value| value.to_str().ok())
        .filter(|name| !name.is_empty());
    if let (Some(user), Some(username)) = (user_id(headers), username)
        && let Err(err) = remember(&state.db, user, username).await
    {
        tracing::warn!(user, ?err, "couldn't keep the user's name");
    }
    next.run(request).await
}

async fn remember(db: &SqlitePool, user: i64, username: &str) -> Result<(), sqlx::Error> {
    if username_of(db, user).await?.as_deref() == Some(username) {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO usernames (user_id, username) VALUES (?, ?) \
         ON CONFLICT (user_id) DO UPDATE SET username = excluded.username",
    )
    .bind(user)
    .bind(username)
    .execute(db)
    .await?;
    Ok(())
}

/// The user's name as the proxy last gave it, if it ever did.
pub async fn username_of(
    db: impl sqlx::SqliteExecutor<'_>,
    user: i64,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT username FROM usernames WHERE user_id = ?")
        .bind(user)
        .fetch_optional(db)
        .await
}
