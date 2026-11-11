//! Comments on tasks, in Markdown. Only their author can edit or delete them.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{patch, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    error::{ApiError, text},
    events::{Change, NewEvent},
    tasks::{self, MAX_TEXT},
    user::User,
};

#[derive(Serialize, FromRow, Debug)]
pub struct Comment {
    pub id: i64,
    pub task_id: i64,
    pub author: String,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tasks/{id}/comments", post(create))
        .route("/comments/{id}", patch(update).delete(remove))
}

pub async fn of_task(conn: &mut SqliteConnection, task_id: i64) -> Result<Vec<Comment>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM comments WHERE task_id = ? ORDER BY id")
            .bind(task_id)
            .fetch_all(conn)
            .await?,
    )
}

#[derive(Deserialize)]
struct Body {
    body: String,
}

fn check(body: &str) -> Result<(), ApiError> {
    if body.trim().is_empty() {
        return Err(ApiError::BadRequest("a comment can't be empty".into()));
    }
    text("comment", body, MAX_TEXT)
}

async fn create(
    user: User,
    State(state): State<AppState>,
    Path(task_id): Path<i64>,
    Json(body): Json<Body>,
) -> Result<(StatusCode, Json<Comment>), ApiError> {
    check(&body.body)?;
    let mut change = Change::begin(&state, &user).await?;
    let task = tasks::find(change.conn(), task_id).await?;
    let comment: Comment =
        sqlx::query_as("INSERT INTO comments (task_id, author, body) VALUES (?, ?, ?) RETURNING *")
            .bind(task_id)
            .bind(change.actor.clone())
            .bind(body.body.trim_end())
            .fetch_one(change.conn())
            .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task_id),
            kind: "comment.created",
            summary: format!("commented on #{task_id} “{}”", task.title),
            data: json!({ "comment_id": comment.id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok((StatusCode::CREATED, Json(comment)))
}

/// The comment, if it's the user's: someone else's can't be changed.
async fn own(conn: &mut SqliteConnection, id: i64, user: &User) -> Result<Comment, ApiError> {
    let comment: Comment = sqlx::query_as("SELECT * FROM comments WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::NotFound)?;
    if comment.author != user.name {
        return Err(ApiError::Conflict(
            "only its author can change a comment".into(),
        ));
    }
    Ok(comment)
}

async fn update(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Body>,
) -> Result<Json<Comment>, ApiError> {
    check(&body.body)?;
    let mut change = Change::begin(&state, &user).await?;
    let before = own(change.conn(), id, &user).await?;
    let task = tasks::find(change.conn(), before.task_id).await?;
    let comment: Comment = sqlx::query_as(
        "UPDATE comments SET body = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1 RETURNING *",
    )
    .bind(id)
    .bind(body.body.trim_end())
    .fetch_one(change.conn())
    .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task.id),
            kind: "comment.updated",
            summary: format!("edited a comment on #{} “{}”", task.id, task.title),
            data: json!({ "comment_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(comment))
}

async fn remove(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let comment = own(change.conn(), id, &user).await?;
    let task = tasks::find(change.conn(), comment.task_id).await?;
    sqlx::query("DELETE FROM comments WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task.id),
            kind: "comment.deleted",
            summary: format!("deleted a comment on #{} “{}”", task.id, task.title),
            data: json!({ "comment_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}
