//! Files on tasks: images pasted into a description or comment, and documents. The bytes are in
//! the data dir under attachments/<id>; Markdown links to them as `api/attachments/<id>`.
//!
//! Reading one needs a signed-in user like everything else, so the page fetches them with its
//! token and shows them from blob URLs.

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    error::{ApiError, line},
    events::{Change, NewEvent},
    tasks,
    user::User,
};

pub const MAX_SIZE: usize = 25 * 1024 * 1024;

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct Attachment {
    pub id: i64,
    pub task_id: i64,
    pub filename: String,
    pub content_type: String,
    pub size: i64,
    pub uploaded_by: String,
    pub created_at: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/tasks/{id}/attachments",
            post(upload).layer(DefaultBodyLimit::max(MAX_SIZE)),
        )
        .route("/attachments/{id}", get(download).delete(remove))
}

pub async fn of_task(
    conn: &mut SqliteConnection,
    task_id: i64,
) -> Result<Vec<Attachment>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM attachments WHERE task_id = ? ORDER BY id")
            .bind(task_id)
            .fetch_all(conn)
            .await?,
    )
}

pub async fn of_board(conn: &mut SqliteConnection, board_id: i64) -> Result<Vec<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT a.id FROM attachments a JOIN tasks t ON t.id = a.task_id WHERE t.board_id = ?",
    )
    .bind(board_id)
    .fetch_all(conn)
    .await?)
}

fn path(state: &AppState, id: i64) -> std::path::PathBuf {
    state.files.join("attachments").join(id.to_string())
}

/// Removes deleted attachments' files. Their rows are already gone; a file that can't be removed
/// is only logged.
pub async fn remove_files(state: &AppState, ids: &[i64]) {
    for &id in ids {
        if let Err(err) = tokio::fs::remove_file(path(state, id)).await
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(id, %err, "couldn't remove an attachment's file");
        }
    }
}

#[derive(Deserialize)]
struct UploadQuery {
    filename: String,
}

/// Stores the request body as a file of the task, typed by its Content-Type.
async fn upload(
    user: User,
    State(state): State<AppState>,
    Path(task_id): Path<i64>,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Attachment>), ApiError> {
    if body.is_empty() {
        return Err(ApiError::BadRequest("the file is empty".into()));
    }
    // Only the name: no directories from the uploader's machine.
    let filename = query
        .filename
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    let filename = line("file name", filename, 200)?;
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .filter(|value| {
            value.split_once('/').is_some_and(|(kind, sub)| {
                !kind.is_empty()
                    && !sub.is_empty()
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "/.+-_".contains(c))
            })
        })
        .unwrap_or_else(|| "application/octet-stream".into());

    let mut change = Change::begin(&state, &user).await?;
    let task = tasks::find(change.conn(), task_id).await?;
    let attachment: Attachment = sqlx::query_as(
        "INSERT INTO attachments (task_id, filename, content_type, size, uploaded_by)
         VALUES (?, ?, ?, ?, ?) RETURNING *",
    )
    .bind(task_id)
    .bind(&filename)
    .bind(&content_type)
    .bind(body.len() as i64)
    .bind(change.actor.clone())
    .fetch_one(change.conn())
    .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task_id),
            kind: "attachment.created",
            summary: format!("attached “{filename}” to #{task_id} “{}”", task.title),
            data: json!({ "attachment_id": attachment.id }),
        })
        .await?;
    // The file first, then the row: a file without a row is only clutter, a row without its file
    // is a broken link.
    let file = path(&state, attachment.id);
    tokio::fs::create_dir_all(file.parent().expect("attachments live in a directory")).await?;
    tokio::fs::write(&file, &body).await?;
    if let Err(err) = change.commit(&state).await {
        let _ = tokio::fs::remove_file(&file).await;
        return Err(err);
    }
    Ok((StatusCode::CREATED, Json(attachment)))
}

/// Images that are safe to show inline; everything else downloads.
const INLINE: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
];

async fn download(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let attachment: Attachment = sqlx::query_as("SELECT * FROM attachments WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let bytes = match tokio::fs::read(path(&state, id)).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Err(ApiError::NotFound),
        Err(err) => return Err(err.into()),
    };
    let inline = INLINE.contains(&attachment.content_type.as_str());
    let encoded: String = attachment
        .filename
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let disposition = format!(
        "{}; filename*=UTF-8''{encoded}",
        if inline { "inline" } else { "attachment" }
    );
    let value = |text: &str| {
        HeaderValue::from_str(text)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"))
    };
    Ok((
        [
            (header::CONTENT_TYPE, value(&attachment.content_type)),
            (header::CONTENT_DISPOSITION, value(&disposition)),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            // Opened directly, a file can't run anything in the system's origin.
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("default-src 'none'; img-src 'self'; sandbox"),
            ),
            // A file never changes: a new upload is a new id.
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=31536000, immutable"),
            ),
        ],
        bytes,
    )
        .into_response())
}

async fn remove(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let attachment: Attachment = sqlx::query_as("SELECT * FROM attachments WHERE id = ?")
        .bind(id)
        .fetch_optional(change.conn())
        .await?
        .ok_or(ApiError::NotFound)?;
    let task = tasks::find(change.conn(), attachment.task_id).await?;
    sqlx::query("DELETE FROM attachments WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task.id),
            kind: "attachment.deleted",
            summary: format!(
                "removed “{}” from #{} “{}”",
                attachment.filename, task.id, task.title
            ),
            data: json!({ "attachment_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    remove_files(&state, &[id]).await;
    Ok(StatusCode::NO_CONTENT)
}
