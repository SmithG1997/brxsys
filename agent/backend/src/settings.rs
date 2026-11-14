//! The agent's own settings, the same for every user: for now the subagent limits (see
//! `agents.rs`). Any signed-in user may read and change them, as the system tells packages who
//! the user is but not whether they're an admin.

use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, SqlitePool};

use crate::{AppState, error::ApiError, user::User};

/// The settings' names, as the API takes them.
const LIMITS: [&str; 2] = ["max_subagents_per_session", "max_subagents"];

#[derive(Serialize, FromRow, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How many subagents one session may have running at once.
    pub max_subagents_per_session: i64,
    /// How many subagents may run at once in all.
    pub max_subagents: i64,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/settings", get(show).patch(update))
}

/// The settings as they are now.
pub async fn load(db: &SqlitePool) -> Result<Settings, ApiError> {
    Ok(
        sqlx::query_as(
            "SELECT max_subagents_per_session, max_subagents FROM settings WHERE id = 1",
        )
        .fetch_one(db)
        .await?,
    )
}

async fn show(_user: User, State(state): State<AppState>) -> Result<Json<Settings>, ApiError> {
    Ok(Json(load(&state.db).await?))
}

/// Changes the settings given; the others stay. Each limit is a whole number of at least 1; a bad
/// value or an unknown field is a 400.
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
    if let Some(unknown) = fields.keys().find(|key| !LIMITS.contains(&key.as_str())) {
        return Err(ApiError::BadRequest(format!(
            "there's no setting called {unknown}"
        )));
    }
    let limit = |name: &str| match fields.get(name) {
        None => Ok(None),
        Some(value) => match value.as_i64() {
            Some(value) if value >= 1 => Ok(Some(value)),
            _ => Err(ApiError::BadRequest(format!(
                "{name} must be a whole number of at least 1"
            ))),
        },
    };
    let per_session = limit("max_subagents_per_session")?;
    let total = limit("max_subagents")?;
    sqlx::query(
        "UPDATE settings SET
             max_subagents_per_session = COALESCE(?, max_subagents_per_session),
             max_subagents = COALESCE(?, max_subagents)
         WHERE id = 1",
    )
    .bind(per_session)
    .bind(total)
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
                max_subagents: 6
            }
        );
        sqlx::query("UPDATE settings SET max_subagents_per_session = 1, max_subagents = 9")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let pool = db::open(&path).await.unwrap();
        assert_eq!(
            load(&pool).await.unwrap(),
            Settings {
                max_subagents_per_session: 1,
                max_subagents: 9
            }
        );
        pool.close().await;
    }
}
