//! Folders: the tree that projects and their boards are sorted into. They nest; deleting one
//! moves what it held up to its parent, so deleting a folder never takes boards with it.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    boards::Board,
    error::{ApiError, line},
    events::{Change, NewEvent},
    patch::Patch,
    user::User,
};

const MAX_NAME: usize = 100;

#[derive(Serialize, FromRow, Debug)]
pub struct Folder {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub created_at: String,
}

#[derive(Serialize)]
struct Tree {
    folders: Vec<Folder>,
    boards: Vec<Board>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tree", get(tree))
        .route("/folders", post(create))
        .route("/folders/{id}", patch(update).delete(delete))
}

/// Every folder and board, for the sidebar.
async fn tree(_: User, State(state): State<AppState>) -> Result<Json<Tree>, ApiError> {
    let folders = sqlx::query_as("SELECT * FROM folders ORDER BY name COLLATE NOCASE, id")
        .fetch_all(&state.db)
        .await?;
    let boards = sqlx::query_as("SELECT * FROM boards ORDER BY name COLLATE NOCASE, id")
        .fetch_all(&state.db)
        .await?;
    Ok(Json(Tree { folders, boards }))
}

#[derive(Deserialize)]
struct NewFolder {
    name: String,
    #[serde(default)]
    parent_id: Option<i64>,
}

async fn create(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<NewFolder>,
) -> Result<(StatusCode, Json<Folder>), ApiError> {
    let name = line("name", &body.name, MAX_NAME)?;
    let mut change = Change::begin(&state, &user).await?;
    if let Some(parent) = body.parent_id {
        ensure_exists(change.conn(), parent).await?;
    }
    let folder: Folder =
        sqlx::query_as("INSERT INTO folders (parent_id, name) VALUES (?, ?) RETURNING *")
            .bind(body.parent_id)
            .bind(&name)
            .fetch_one(change.conn())
            .await?;
    change
        .record(NewEvent {
            board_id: None,
            task_id: None,
            kind: "folder.created",
            summary: format!("created the folder “{name}”"),
            data: json!({ "folder_id": folder.id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok((StatusCode::CREATED, Json(folder)))
}

#[derive(Deserialize)]
struct FolderChanges {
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
    Json(body): Json<FolderChanges>,
) -> Result<Json<Folder>, ApiError> {
    let name = body
        .name
        .as_deref()
        .map(|name| line("name", name, MAX_NAME))
        .transpose()?;
    let mut change = Change::begin(&state, &user).await?;
    let before = find(change.conn(), id).await?;
    if let Some(name) = &name {
        sqlx::query("UPDATE folders SET name = ? WHERE id = ?")
            .bind(name)
            .bind(id)
            .execute(change.conn())
            .await?;
    }
    if let Patch::Set(parent) = body.parent_id {
        if let Some(parent) = parent {
            ensure_exists(change.conn(), parent).await?;
            // The new parent can't be the folder or anything inside it.
            let cycle: bool = sqlx::query_scalar(
                "WITH RECURSIVE inside(id) AS (
                     SELECT ?1 UNION SELECT folders.id FROM folders JOIN inside ON folders.parent_id = inside.id
                 )
                 SELECT EXISTS (SELECT 1 FROM inside WHERE id = ?2)",
            )
            .bind(id)
            .bind(parent)
            .fetch_one(change.conn())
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
            .execute(change.conn())
            .await?;
    }
    let folder = find(change.conn(), id).await?;
    let summary = match &name {
        Some(name) if *name != before.name => {
            format!("renamed the folder “{}” to “{name}”", before.name)
        }
        _ => format!("moved the folder “{}”", folder.name),
    };
    change
        .record(NewEvent {
            board_id: None,
            task_id: None,
            kind: "folder.updated",
            summary,
            data: json!({ "folder_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(folder))
}

async fn delete(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let folder = find(change.conn(), id).await?;
    sqlx::query("UPDATE folders SET parent_id = ? WHERE parent_id = ?")
        .bind(folder.parent_id)
        .bind(id)
        .execute(change.conn())
        .await?;
    sqlx::query("UPDATE boards SET folder_id = ? WHERE folder_id = ?")
        .bind(folder.parent_id)
        .bind(id)
        .execute(change.conn())
        .await?;
    sqlx::query("DELETE FROM folders WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: None,
            task_id: None,
            kind: "folder.deleted",
            summary: format!("deleted the folder “{}”", folder.name),
            data: json!({ "folder_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn find(conn: &mut SqliteConnection, id: i64) -> Result<Folder, ApiError> {
    sqlx::query_as("SELECT * FROM folders WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::NotFound)
}

/// For a folder given in a body: a missing one is a bad request, not a missing page.
pub async fn ensure_exists(conn: &mut SqliteConnection, id: i64) -> Result<(), ApiError> {
    match find(conn, id).await {
        Err(ApiError::NotFound) => Err(ApiError::BadRequest(format!("there's no folder {id}"))),
        other => other.map(drop),
    }
}
