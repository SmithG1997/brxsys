//! The agent's own settings, the same for every user: the subagent limits (see `agents.rs`) and
//! how long temporary sessions are kept (see `sessions::remove_expired`). Any signed-in user may
//! read and change them, as the system tells packages who the user is but not whether they're an
//! admin.

use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, SqlitePool};

use crate::{AppState, error::ApiError, user::User};

/// The settings' names, as the API takes them, with the least and the most each may be.
const FIELDS: [(&str, i64, i64); 3] = [
    ("max_subagents_per_session", 1, i64::MAX),
    ("max_subagents", 1, i64::MAX),
    ("temporary_session_days", 1, 90),
];

#[derive(Serialize, FromRow, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How many subagents one session may have running at once.
    pub max_subagents_per_session: i64,
    /// How many subagents may run at once in all.
    pub max_subagents: i64,
    /// How many days a session that isn't saved is kept without activity.
    pub temporary_session_days: i64,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/settings", get(show).patch(update))
}

/// The settings as they are now.
pub async fn load(db: &SqlitePool) -> Result<Settings, ApiError> {
    Ok(
        sqlx::query_as(
            "SELECT max_subagents_per_session, max_subagents, temporary_session_days
             FROM settings WHERE id = 1",
        )
        .fetch_one(db)
        .await?,
    )
}

async fn show(_user: User, State(state): State<AppState>) -> Result<Json<Settings>, ApiError> {
    Ok(Json(load(&state.db).await?))
}

/// Changes the settings given; the others stay. Each limit is a whole number of at least 1, the
/// days from 1 to 90; a bad value or an unknown field is a 400.
async fn update(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Json<Settings>, ApiError> {
    let Some(fields) = body.as_object() else {
        return Err(ApiError::BadRequest(
            "expected an object of settings".into(),
        ));
    };
    if let Some(unknown) = fields
        .keys()
        .find(|key| !FIELDS.iter().any(|(name, ..)| name == key))
    {
        return Err(ApiError::BadRequest(format!(
            "there's no setting called {unknown}"
        )));
    }
    let value = |name: &str| {
        let (_, min, max) = FIELDS.iter().find(|(field, ..)| *field == name).unwrap();
        match fields.get(name) {
            None => Ok(None),
            Some(value) => match value.as_i64() {
                Some(value) if (*min..=*max).contains(&value) => Ok(Some(value)),
                _ if *max == i64::MAX => Err(ApiError::BadRequest(format!(
                    "{name} must be a whole number of at least {min}"
                ))),
                _ => Err(ApiError::BadRequest(format!(
                    "{name} must be a whole number from {min} to {max}"
                ))),
            },
        }
    };
    let per_session = value("max_subagents_per_session")?;
    let total = value("max_subagents")?;
    let days = value("temporary_session_days")?;
    sqlx::query(
        "UPDATE settings SET
             max_subagents_per_session = COALESCE(?, max_subagents_per_session),
             max_subagents = COALESCE(?, max_subagents),
             temporary_session_days = COALESCE(?, temporary_session_days)
         WHERE id = 1",
    )
    .bind(per_session)
    .bind(total)
    .bind(days)
    .execute(&state.db)
    .await?;
    Ok(Json(load(&state.db).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    /// Changed limits outlast a restart: opening the db again (and running the migrations) keeps
    /// them rather than going back to the defaults.
    #[tokio::test]
    async fn survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let pool = db::open(&path).await.unwrap();
        assert_eq!(
            load(&pool).await.unwrap(),
            Settings {
                max_subagents_per_session: 3,
                max_subagents: 6,
                temporary_session_days: 3,
            }
        );
        sqlx::query(
            "UPDATE settings SET max_subagents_per_session = 1, max_subagents = 9, \
             temporary_session_days = 30",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let pool = db::open(&path).await.unwrap();
        assert_eq!(
            load(&pool).await.unwrap(),
            Settings {
                max_subagents_per_session: 1,
                max_subagents: 9,
                temporary_session_days: 30,
            }
        );
        pool.close().await;
    }
}
