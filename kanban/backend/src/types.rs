//! Task types (Epic, Story, Task, Bug, Chore to start with): the same on every board.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    error::{ApiError, line, tone},
    events::{Change, NewEvent},
    user::User,
};

/// The icons the frontend draws for types.
const ICONS: &[&str] = &[
    "diamond", "book", "check", "bug", "wrench", "flag", "star", "zap", "layers", "file",
];

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct TaskType {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub icon: String,
    pub position: i64,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/task-types", get(list).post(create))
        .route("/task-types/{id}", patch(update).delete(remove))
}

async fn list(_: User, State(state): State<AppState>) -> Result<Json<Vec<TaskType>>, ApiError> {
    Ok(Json(
        sqlx::query_as("SELECT * FROM task_types ORDER BY position, id")
            .fetch_all(&state.db)
            .await?,
    ))
}

fn icon(value: &str) -> Result<String, ApiError> {
    if ICONS.contains(&value) {
        Ok(value.to_owned())
    } else {
        Err(ApiError::BadRequest(format!(
            "the icon must be one of {}",
            ICONS.join(", ")
        )))
    }
}

#[derive(Deserialize)]
struct NewType {
    name: String,
    color: String,
    icon: String,
}

async fn create(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<NewType>,
) -> Result<(StatusCode, Json<TaskType>), ApiError> {
    let name = line("name", &body.name, 40)?;
    let (color, icon) = (tone(&body.color)?, icon(&body.icon)?);
    let mut change = Change::begin(&state, &user).await?;
    unique(change.conn(), &name, None).await?;
    let task_type: TaskType = sqlx::query_as(
        "INSERT INTO task_types (name, color, icon, position)
         VALUES (?, ?, ?, (SELECT COALESCE(MAX(position) + 1, 0) FROM task_types)) RETURNING *",
    )
    .bind(&name)
    .bind(color)
    .bind(icon)
    .fetch_one(change.conn())
    .await?;
    change
        .record(NewEvent {
            board_id: None,
            task_id: None,
            kind: "type.created",
            summary: format!("added the task type “{name}”"),
            data: json!({ "type_id": task_type.id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok((StatusCode::CREATED, Json(task_type)))
}

#[derive(Deserialize)]
struct TypeChanges {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    icon: Option<String>,
}

async fn update(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<TypeChanges>,
) -> Result<Json<TaskType>, ApiError> {
    let name = body
        .name
        .as_deref()
        .map(|name| line("name", name, 40))
        .transpose()?;
    let color = body.color.as_deref().map(tone).transpose()?;
    let icon = body.icon.as_deref().map(icon).transpose()?;
    let mut change = Change::begin(&state, &user).await?;
    let before = find(change.conn(), id).await?;
    if let Some(name) = &name {
        unique(change.conn(), name, Some(id)).await?;
    }
    let task_type: TaskType = sqlx::query_as(
        "UPDATE task_types SET name = COALESCE(?2, name), color = COALESCE(?3, color),
             icon = COALESCE(?4, icon)
         WHERE id = ?1 RETURNING *",
    )
    .bind(id)
    .bind(&name)
    .bind(&color)
    .bind(&icon)
    .fetch_one(change.conn())
    .await?;
    change
        .record(NewEvent {
            board_id: None,
            task_id: None,
            kind: "type.updated",
            summary: format!("changed the task type “{}”", before.name),
            data: json!({ "type_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(task_type))
}

/// Deletes a type no task has.
async fn remove(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let task_type = find(change.conn(), id).await?;
    let used: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE type_id = ?")
        .bind(id)
        .fetch_one(change.conn())
        .await?;
    if used > 0 {
        return Err(ApiError::Conflict(format!(
            "{used} task(s) are of the type “{}”; change them first",
            task_type.name
        )));
    }
    sqlx::query("DELETE FROM task_types WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: None,
            task_id: None,
            kind: "type.deleted",
            summary: format!("deleted the task type “{}”", task_type.name),
            data: json!({ "type_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn find(conn: &mut SqliteConnection, id: i64) -> Result<TaskType, ApiError> {
    sqlx::query_as("SELECT * FROM task_types WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::NotFound)
}

async fn unique(
    conn: &mut SqliteConnection,
    name: &str,
    except: Option<i64>,
) -> Result<(), ApiError> {
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM task_types WHERE name = ? COLLATE NOCASE AND id IS NOT ?)",
    )
    .bind(name)
    .bind(except)
    .fetch_one(conn)
    .await?;
    if taken {
        return Err(ApiError::Conflict(format!(
            "there's already a type “{name}”"
        )));
    }
    Ok(())
}

/// For a type given in a body: a missing one is a bad request.
pub async fn ensure_exists(conn: &mut SqliteConnection, id: i64) -> Result<(), ApiError> {
    find(conn, id)
        .await
        .map(drop)
        .map_err(|_| ApiError::BadRequest(format!("there's no task type {id}")))
}

/// The type new tasks get: the one called Task, else the first.
pub async fn default(conn: &mut SqliteConnection) -> Result<i64, ApiError> {
    sqlx::query_scalar(
        "SELECT id FROM task_types ORDER BY name = 'Task' DESC, position, id LIMIT 1",
    )
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| ApiError::Conflict("there are no task types; add one first".into()))
}
