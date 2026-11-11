//! Folders: a user's tree for sorting sessions. They nest; deleting one moves what it held up to
//! its parent, so deleting never takes sessions with it.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch},
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use crate::{AppState, error::ApiError, patch::Patch, user::User};

const MAX_NAME_LEN: usize = 100;

#[derive(Serialize, FromRow)]
pub struct Folder {
    id: i64,
    parent_id: Option<i64>,
    name: String,
    created_at: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/folders", get(list).post(create))
        .route("/folders/{id}", patch(update).delete(delete))
}

async fn list(user: User, State(state): State<AppState>) -> Result<Json<Vec<Folder>>, ApiError> {
    let folders = sqlx::query_as(
        "SELECT id, parent_id, name, created_at FROM folders WHERE user_id = ? ORDER BY name, id",
    )
    .bind(user.0)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(folders))
}

#[derive(Deserialize)]
struct CreateFolder {
    name: String,
    #[serde(default)]
    parent_id: Option<i64>,
}

async fn create(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<CreateFolder>,
) -> Result<(StatusCode, Json<Folder>), ApiError> {
    let name = validate_name(&body.name)?;
    if let Some(parent) = body.parent_id {
        ensure_owned(&state.db, user, parent).await?;
    }
    let folder = sqlx::query_as(
        "INSERT INTO folders (user_id, parent_id, name) VALUES (?, ?, ?)
         RETURNING id, parent_id, name, created_at",
    )
    .bind(user.0)
    .bind(body.parent_id)
    .bind(name)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(folder)))
}

#[derive(Deserialize)]
struct UpdateFolder {
    #[serde(default)]
    name: Option<String>,
    /// `null` moves the folder to the top of the tree.
    #[serde(default)]
    parent_id: Patch<i64>,
}

async fn update(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<UpdateFolder>,
) -> Result<Json<Folder>, ApiError> {
    ensure_owned(&state.db, user, id).await?;
    let mut tx = state.db.begin().await?;

    if let Some(name) = &body.name {
        sqlx::query("UPDATE folders SET name = ? WHERE id = ?")
            .bind(validate_name(name)?)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Patch::Set(parent) = body.parent_id {
        if let Some(parent) = parent {
            ensure_owned(&mut *tx, user, parent).await?;
            // The new parent can't be the folder or anything inside it.
            let (cycle,): (bool,) = sqlx::query_as(
                "WITH RECURSIVE inside(id) AS (
                     SELECT ? UNION SELECT folders.id FROM folders JOIN inside ON folders.parent_id = inside.id
                 )
                 SELECT EXISTS (SELECT 1 FROM inside WHERE id = ?)",
            )
            .bind(id)
            .bind(parent)
            .fetch_one(&mut *tx)
            .await?;
            if cycle {
                return Err(ApiError::BadRequest(
                    "a folder can't be moved into itself".into(),
                ));
            }
        }
        sqlx::query("UPDATE folders SET parent_id = ? WHERE id = ?")
            .bind(parent)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }

    let folder = sqlx::query_as("SELECT id, parent_id, name, created_at FROM folders WHERE id = ?")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(folder))
}

async fn delete(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.db.begin().await?;
    let (parent,): (Option<i64>,) =
        sqlx::query_as("SELECT parent_id FROM folders WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(user.0)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    sqlx::query("UPDATE folders SET parent_id = ? WHERE parent_id = ?")
        .bind(parent)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE sessions SET folder_id = ? WHERE folder_id = ?")
        .bind(parent)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM folders WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The user's folder of that name at the top of their tree, made if it isn't there.
pub async fn top_level(db: &sqlx::SqlitePool, user: User, name: &str) -> Result<i64, ApiError> {
    let name = validate_name(name)?;
    let mut tx = db.begin().await?;
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM folders WHERE user_id = ? AND parent_id IS NULL AND name = ?
         ORDER BY id LIMIT 1",
    )
    .bind(user.0)
    .bind(name)
    .fetch_optional(&mut *tx)
    .await?;
    let id = match found {
        Some(id) => id,
        None => {
            sqlx::query_scalar("INSERT INTO folders (user_id, name) VALUES (?, ?) RETURNING id")
                .bind(user.0)
                .bind(name)
                .fetch_one(&mut *tx)
                .await?
        }
    };
    tx.commit().await?;
    Ok(id)
}

/// Not found unless the folder exists and is the user's.
pub async fn ensure_owned<'e>(
    db: impl sqlx::SqliteExecutor<'e>,
    user: User,
    id: i64,
) -> Result<(), ApiError> {
    sqlx::query("SELECT 1 FROM folders WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .fetch_optional(db)
        .await?
        .map(|_| ())
        .ok_or(ApiError::NotFound)
}

fn validate_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_LEN || name.chars().any(char::is_control)
    {
        return Err(ApiError::BadRequest(format!(
            "invalid name: must be 1-{MAX_NAME_LEN} characters on one line"
        )));
    }
    Ok(name)
}
