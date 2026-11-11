//! Task types: each board's own kinds of task. A new board starts with Epic, Story, Task, Bug and
//! Chore.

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
    AppState, boards,
    error::{ApiError, line, tone},
    events::{Change, NewEvent},
    user::User,
};

/// The icons the frontend draws for types.
const ICONS: &[&str] = &[
    "diamond", "book", "check", "bug", "wrench", "flag", "star", "zap", "layers", "file",
];

/// What a new board starts with: name, colour, icon.
const DEFAULTS: &[(&str, &str, &str)] = &[
    ("Epic", "accent", "diamond"),
    ("Story", "blue", "book"),
    ("Task", "green", "check"),
    ("Bug", "rose", "bug"),
    ("Chore", "neutral", "wrench"),
];

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct TaskType {
    pub id: i64,
    pub board_id: i64,
    pub name: String,
    pub color: String,
    pub icon: String,
    pub position: i64,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/boards/{id}/task-types", get(list).post(create))
        .route("/task-types/{id}", patch(update).delete(remove))
}

/// Gives a new board the default types.
pub async fn seed(conn: &mut SqliteConnection, board_id: i64) -> Result<(), ApiError> {
    for (position, (name, color, icon)) in DEFAULTS.iter().enumerate() {
        sqlx::query(
            "INSERT INTO task_types (board_id, name, color, icon, position) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(board_id)
        .bind(name)
        .bind(color)
        .bind(icon)
        .bind(position as i64)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

pub async fn of_board(
    conn: &mut SqliteConnection,
    board_id: i64,
) -> Result<Vec<TaskType>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM task_types WHERE board_id = ? ORDER BY position, id")
            .bind(board_id)
            .fetch_all(conn)
            .await?,
    )
}

async fn list(
    _: User,
    State(state): State<AppState>,
    Path(board_id): Path<i64>,
) -> Result<Json<Vec<TaskType>>, ApiError> {
    let mut conn = state.db.acquire().await?;
    boards::find(&mut conn, board_id).await?;
    Ok(Json(of_board(&mut conn, board_id).await?))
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
    Path(board_id): Path<i64>,
    Json(body): Json<NewType>,
) -> Result<(StatusCode, Json<TaskType>), ApiError> {
    let name = line("name", &body.name, 40)?;
    let (color, icon) = (tone(&body.color)?, icon(&body.icon)?);
    let mut change = Change::begin(&state, &user).await?;
    let board = boards::find(change.conn(), board_id).await?;
    unique(change.conn(), board_id, &name, None).await?;
    let task_type: TaskType = sqlx::query_as(
        "INSERT INTO task_types (board_id, name, color, icon, position)
         VALUES (?1, ?2, ?3, ?4,
             (SELECT COALESCE(MAX(position) + 1, 0) FROM task_types WHERE board_id = ?1))
         RETURNING *",
    )
    .bind(board_id)
    .bind(&name)
    .bind(color)
    .bind(icon)
    .fetch_one(change.conn())
    .await?;
    change
        .record(NewEvent {
            board_id: Some(board_id),
            task_id: None,
            kind: "type.created",
            summary: format!("added the task type “{name}” to “{}”", board.name),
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
        unique(change.conn(), before.board_id, name, Some(id)).await?;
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
    let summary = if task_type.name != before.name {
        format!(
            "renamed the task type “{}” to “{}”",
            before.name, task_type.name
        )
    } else {
        format!("changed the task type “{}”", task_type.name)
    };
    change
        .record(NewEvent {
            board_id: Some(task_type.board_id),
            task_id: None,
            kind: "type.updated",
            summary,
            data: json!({ "type_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(task_type))
}

/// Deletes a type no task has; a board keeps at least one.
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
    if of_board(change.conn(), task_type.board_id).await?.len() == 1 {
        return Err(ApiError::Conflict(
            "a board needs at least one task type".into(),
        ));
    }
    sqlx::query("DELETE FROM task_types WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: Some(task_type.board_id),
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
    board_id: i64,
    name: &str,
    except: Option<i64>,
) -> Result<(), ApiError> {
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM task_types
             WHERE board_id = ? AND name = ? COLLATE NOCASE AND id IS NOT ?)",
    )
    .bind(board_id)
    .bind(name)
    .bind(except)
    .fetch_one(conn)
    .await?;
    if taken {
        return Err(ApiError::Conflict(format!(
            "the board already has a type “{name}”"
        )));
    }
    Ok(())
}

/// For a type given in a body: it must be one of the board's.
pub async fn ensure_on_board(
    conn: &mut SqliteConnection,
    id: i64,
    board_id: i64,
) -> Result<(), ApiError> {
    match find(conn, id).await {
        Ok(task_type) if task_type.board_id == board_id => Ok(()),
        _ => Err(ApiError::BadRequest(format!(
            "the board has no task type {id}"
        ))),
    }
}

/// The type new tasks on a board get: the one called Task, else the first.
pub async fn default(conn: &mut SqliteConnection, board_id: i64) -> Result<i64, ApiError> {
    sqlx::query_scalar(
        "SELECT id FROM task_types WHERE board_id = ?
         ORDER BY name = 'Task' COLLATE NOCASE DESC, position, id LIMIT 1",
    )
    .bind(board_id)
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| ApiError::Conflict("the board has no task types; add one first".into()))
}

/// The type a task moving to another board takes there: the one with its type's name, else the
/// board's default.
pub async fn counterpart(
    conn: &mut SqliteConnection,
    type_id: i64,
    board_id: i64,
) -> Result<i64, ApiError> {
    let same: Option<i64> = sqlx::query_scalar(
        "SELECT t.id FROM task_types t JOIN task_types o ON o.name = t.name COLLATE NOCASE
         WHERE o.id = ? AND t.board_id = ?",
    )
    .bind(type_id)
    .bind(board_id)
    .fetch_optional(&mut *conn)
    .await?;
    match same {
        Some(id) => Ok(id),
        None => default(conn, board_id).await,
    }
}
