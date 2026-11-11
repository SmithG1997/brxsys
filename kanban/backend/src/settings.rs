//! The kanban's own settings, which hold for every board: for now, how many agent sessions
//! automations may run at once. Automations read them with [`load`] before starting a session.

use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    error::ApiError,
    events::{Change, NewEvent},
    patch::Patch,
    user::User,
};

/// The highest limit that can be set; more than this many agents at once is surely a typo.
const MAX_LIMIT: i64 = 100;

#[derive(Serialize, FromRow, Debug, Clone, PartialEq)]
pub struct Settings {
    /// How many agent sessions may run at once across all boards; `None` is no limit.
    pub max_agents: Option<i64>,
    /// How many may run at once for the tasks of any one board.
    pub max_agents_per_board: Option<i64>,
    /// How many may run at once for any one task, e.g. two first steps of its pipeline.
    pub max_agents_per_task: Option<i64>,
    pub updated_at: String,
}

impl Settings {
    /// Whether another session may start, with these many running: in total, on the task's board,
    /// and for the task itself. A limit counts only where it's set; the tightest one wins.
    #[allow(dead_code)] // Automations will call it.
    pub fn allows_another(&self, total: i64, on_board: i64, on_task: i64) -> bool {
        let under = |limit: Option<i64>, running: i64| limit.is_none_or(|limit| running < limit);
        under(self.max_agents, total)
            && under(self.max_agents_per_board, on_board)
            && under(self.max_agents_per_task, on_task)
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/settings", get(show).patch(update))
}

/// The settings as they are now. The row always exists: the migration makes it.
pub async fn load(conn: &mut SqliteConnection) -> Result<Settings, ApiError> {
    Ok(sqlx::query_as(
        "SELECT max_agents, max_agents_per_board, max_agents_per_task, updated_at
         FROM settings WHERE id = 1",
    )
    .fetch_one(conn)
    .await?)
}

async fn show(_: User, State(state): State<AppState>) -> Result<Json<Settings>, ApiError> {
    let mut conn = state.db.acquire().await?;
    Ok(Json(load(&mut conn).await?))
}

/// Changes to the settings; a field left out stays, `null` removes the limit.
#[derive(Deserialize)]
struct SettingsChanges {
    #[serde(default)]
    max_agents: Patch<i64>,
    #[serde(default)]
    max_agents_per_board: Patch<i64>,
    #[serde(default)]
    max_agents_per_task: Patch<i64>,
}

/// A limit to set: 1 to [`MAX_LIMIT`], or none.
fn limit(what: &str, value: Option<i64>) -> Result<Option<i64>, ApiError> {
    match value {
        Some(n) if !(1..=MAX_LIMIT).contains(&n) => Err(ApiError::BadRequest(format!(
            "the {what} must be from 1 to {MAX_LIMIT}, or no limit"
        ))),
        _ => Ok(value),
    }
}

async fn update(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<SettingsChanges>,
) -> Result<Json<Settings>, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let before = load(change.conn()).await?;
    let pick = |what: &str, patch: Patch<i64>, old: Option<i64>| match patch {
        Patch::Missing => Ok(old),
        Patch::Set(value) => limit(what, value),
    };
    let total = pick("total limit", body.max_agents, before.max_agents)?;
    let per_board = pick(
        "limit per board",
        body.max_agents_per_board,
        before.max_agents_per_board,
    )?;
    let per_task = pick(
        "limit per task",
        body.max_agents_per_task,
        before.max_agents_per_task,
    )?;
    if (total, per_board, per_task)
        == (
            before.max_agents,
            before.max_agents_per_board,
            before.max_agents_per_task,
        )
    {
        return Ok(Json(before));
    }

    let after: Settings = sqlx::query_as(
        "UPDATE settings SET max_agents = ?, max_agents_per_board = ?, max_agents_per_task = ?,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = 1
         RETURNING max_agents, max_agents_per_board, max_agents_per_task, updated_at",
    )
    .bind(total)
    .bind(per_board)
    .bind(per_task)
    .fetch_one(change.conn())
    .await?;
    let shown = |limit: Option<i64>| limit.map_or_else(|| "no limit".to_owned(), |n| n.to_string());
    change
        .record(NewEvent {
            board_id: None,
            task_id: None,
            kind: "settings.updated",
            summary: format!(
                "set the agent limits to {} in total, {} per board and {} per task",
                shown(total),
                shown(per_board),
                shown(per_task)
            ),
            data: json!({
                "before": {
                    "max_agents": before.max_agents,
                    "max_agents_per_board": before.max_agents_per_board,
                    "max_agents_per_task": before.max_agents_per_task,
                },
                "after": {
                    "max_agents": total,
                    "max_agents_per_board": per_board,
                    "max_agents_per_task": per_task,
                },
            }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(after))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(total: Option<i64>, board: Option<i64>, task: Option<i64>) -> Settings {
        Settings {
            max_agents: total,
            max_agents_per_board: board,
            max_agents_per_task: task,
            updated_at: String::new(),
        }
    }

    #[test]
    fn the_tightest_limit_wins() {
        let settings = limits(Some(4), Some(2), Some(1));
        assert!(settings.allows_another(0, 0, 0));
        assert!(!settings.allows_another(0, 0, 1), "the task has one");
        assert!(!settings.allows_another(0, 2, 0), "the board has two");
        assert!(!settings.allows_another(4, 0, 0), "four in total");
        assert!(settings.allows_another(3, 1, 0));
    }

    #[test]
    fn no_limit_is_no_limit() {
        let settings = limits(None, None, None);
        assert!(settings.allows_another(1_000, 1_000, 1_000));
        let only_total = limits(Some(1), None, None);
        assert!(!only_total.allows_another(1, 0, 0));
        assert!(only_total.allows_another(0, 50, 50));
    }
}
