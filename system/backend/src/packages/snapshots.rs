//! Snapshots: a package's image and data dir saved together, so restoring one also undoes the data
//! migrations of a later version. They're taken and restored by hand (by a user, or a package
//! upgrading another), never automatically.
//!
//! - The image is kept by a tag of its own, `brxsys-pkg/<name>:snap-<id>`.
//! - The data dir is a tar at `<data dir>/snapshots/<name>/<id>.tar`.
//! - The package's record (version, manifest, granted permissions, icon) is copied to the row.

use std::{path::PathBuf, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use sea_query::{Expr, ExprTrait, Iden, Order, Query};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};

use super::{Manager, PackageView, parse, parse_row, repo, runtime};
use crate::{
    AppState,
    auth::Caller,
    db::{BuildSqlite, utc},
    error::ApiError,
};

const MAX_LABEL_LEN: usize = 64;

#[derive(Iden)]
enum Snapshots {
    Table,
    Id,
    Package,
    Label,
    Version,
    Manifest,
    Permissions,
    ImageId,
    Icon,
    IconType,
    Size,
    CreatedAt,
}

const COLUMNS: [Snapshots; 9] = [
    Snapshots::Id,
    Snapshots::Package,
    Snapshots::Label,
    Snapshots::Version,
    Snapshots::Manifest,
    Snapshots::Permissions,
    Snapshots::ImageId,
    Snapshots::Size,
    Snapshots::CreatedAt,
];

#[derive(FromRow)]
struct SnapshotRow {
    id: i64,
    package: String,
    label: Option<String>,
    version: String,
    manifest: String,
    permissions: String,
    image_id: String,
    size: i64,
    created_at: String,
}

#[derive(Serialize)]
struct SnapshotView {
    id: i64,
    package: String,
    label: Option<String>,
    /// The package's version in the snapshot.
    version: String,
    /// Size of the saved data, in bytes.
    size: i64,
    created_at: String,
}

impl From<SnapshotRow> for SnapshotView {
    fn from(row: SnapshotRow) -> Self {
        Self {
            id: row.id,
            package: row.package,
            label: row.label,
            version: row.version,
            size: row.size,
            created_at: utc(&row.created_at),
        }
    }
}

#[derive(Serialize)]
struct SnapshotList {
    /// How many snapshots a package can have.
    limit: usize,
    /// Newest first.
    snapshots: Vec<SnapshotView>,
}

/// Newest first.
async fn list_rows(db: &SqlitePool, package: &str) -> Result<Vec<SnapshotRow>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Snapshots::Table)
        .and_where(Expr::col(Snapshots::Package).eq(package))
        .order_by(Snapshots::Id, Order::Desc)
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_all(db).await
}

async fn find_row(
    db: &SqlitePool,
    package: &str,
    id: i64,
) -> Result<Option<SnapshotRow>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Snapshots::Table)
        .and_where(Expr::col(Snapshots::Package).eq(package))
        .and_where(Expr::col(Snapshots::Id).eq(id))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

/// The icon bytes and their content type.
async fn icon(db: &SqlitePool, id: i64) -> Result<(Vec<u8>, String), sqlx::Error> {
    let (sql, values) = Query::select()
        .columns([Snapshots::Icon, Snapshots::IconType])
        .from(Snapshots::Table)
        .and_where(Expr::col(Snapshots::Id).eq(id))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_one(db).await
}

/// Copies the package's record into a new snapshot row and returns it.
async fn insert_row(
    db: &SqlitePool,
    package: &repo::PackageRow,
    label: Option<&str>,
    size: u64,
) -> Result<SnapshotRow, sqlx::Error> {
    let (icon, icon_type) = repo::icon(db, &package.name)
        .await?
        .ok_or(sqlx::Error::RowNotFound)?;
    let (sql, values) = Query::insert()
        .into_table(Snapshots::Table)
        .columns([
            Snapshots::Package,
            Snapshots::Label,
            Snapshots::Version,
            Snapshots::Manifest,
            Snapshots::Permissions,
            Snapshots::ImageId,
            Snapshots::Icon,
            Snapshots::IconType,
            Snapshots::Size,
        ])
        .values_panic([
            package.name.as_str().into(),
            label.into(),
            package.version.as_str().into(),
            package.manifest.as_str().into(),
            package.permissions.as_str().into(),
            package.image_id.as_str().into(),
            icon.into(),
            icon_type.into(),
            i64::try_from(size).unwrap_or(i64::MAX).into(),
        ])
        .returning(Query::returning().columns(COLUMNS))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_one(db).await
}

async fn delete_row(db: &SqlitePool, id: i64) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::delete()
        .from_table(Snapshots::Table)
        .and_where(Expr::col(Snapshots::Id).eq(id))
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}

/// Trimmed, `None` when empty.
fn validate_label(label: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(label) = label.map(|label| label.trim().to_owned()) else {
        return Ok(None);
    };
    if label.is_empty() {
        return Ok(None);
    }
    if label.chars().count() > MAX_LABEL_LEN || label.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(format!(
            "the label must be at most {MAX_LABEL_LEN} characters, without control characters"
        )));
    }
    Ok(Some(label))
}

impl Manager {
    fn snapshot_dir(&self, package: &str) -> PathBuf {
        self.data_dir.join("snapshots").join(package)
    }

    fn snapshot_archive(&self, package: &str, id: i64) -> PathBuf {
        self.snapshot_dir(package).join(format!("{id}.tar"))
    }

    async fn list_snapshots(&self, package: &str) -> Result<SnapshotList, ApiError> {
        repo::find(&self.db, package)
            .await?
            .ok_or(ApiError::NotFound)?;
        let rows = list_rows(&self.db, package).await?;
        Ok(SnapshotList {
            limit: self.snapshot_limit,
            snapshots: rows.into_iter().map(SnapshotView::from).collect(),
        })
    }

    /// Stops the package while its data dir is archived, so the snapshot is consistent, and starts
    /// it again if it was running.
    async fn create_snapshot(
        &self,
        package: &str,
        label: Option<String>,
        caller: &Caller,
    ) -> Result<SnapshotView, ApiError> {
        let label = validate_label(label)?;
        let _guard = self.lock.lock().await;
        let row = repo::find(&self.db, package)
            .await?
            .ok_or(ApiError::NotFound)?;
        // Over the limit is refused rather than dropping the oldest: nothing is deleted silently.
        if list_rows(&self.db, package).await?.len() >= self.snapshot_limit {
            return Err(ApiError::Conflict(format!(
                "{package} already has {} snapshots; delete one first",
                self.snapshot_limit
            )));
        }

        let archive = self.temp_file("snapshot-", ".tar")?;
        let mut out = tokio::fs::File::from_std(archive.reopen()?);
        let was_running = runtime::stop_container(&self.docker, package).await?;
        let archived = runtime::archive_data(&self.docker, package, &mut out).await;
        drop(out);
        if was_running {
            let started = async {
                let (manifest, permissions) = parse_row(&row)?;
                runtime::ensure_running(&self.db, &self.docker, &manifest, &permissions).await
            }
            .await;
            if let Err(err) = started {
                tracing::error!(?err, package, "failed to start package after snapshot");
            }
        }
        let size = archived?;

        let snapshot = insert_row(&self.db, &row, label.as_deref(), size).await?;
        let kept = async {
            runtime::tag_snapshot(&self.docker, package, snapshot.id, &row.image_id).await?;
            tokio::fs::create_dir_all(self.snapshot_dir(package)).await?;
            archive
                .persist(self.snapshot_archive(package, snapshot.id))
                .map_err(|err| ApiError::from(err.error))?;
            Ok::<_, ApiError>(())
        }
        .await;
        if let Err(err) = kept {
            runtime::remove_snapshot_image(&self.docker, package, snapshot.id).await;
            delete_row(&self.db, snapshot.id).await?;
            return Err(err);
        }

        tracing::info!(
            package,
            snapshot = snapshot.id,
            version = snapshot.version,
            size,
            by = %caller,
            "took snapshot"
        );
        Ok(snapshot.into())
    }

    /// Puts the package back as it was in the snapshot: image, data dir, manifest and permissions.
    async fn restore_snapshot(
        &self,
        package: &str,
        id: i64,
        caller: &Caller,
    ) -> Result<PackageView, ApiError> {
        let _guard = self.lock.lock().await;
        let current = repo::find(&self.db, package)
            .await?
            .ok_or(ApiError::NotFound)?;
        let snapshot = find_row(&self.db, package, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let archive = self.snapshot_archive(package, id);
        // Checked first, as the package's data is gone once restoring starts.
        tokio::fs::metadata(&archive).await.map_err(|err| {
            ApiError::internal(format!("snapshot {id} has no data archive: {err}"))
        })?;
        self.docker
            .client()
            .inspect_image(&snapshot.image_id)
            .await?;
        let (icon, icon_type) = icon(&self.db, id).await?;
        let (manifest, permissions) = parse(&snapshot.manifest, &snapshot.permissions)?;

        runtime::remove_container(&self.docker, package).await?;
        self.forget_crashes(package);
        let restored = async {
            runtime::restore_data(&self.docker, package, &archive).await?;
            runtime::retag(&self.docker, package, &snapshot.image_id).await?;
            repo::upsert(
                &self.db,
                repo::NewPackage {
                    name: package,
                    version: &snapshot.version,
                    manifest: &snapshot.manifest,
                    permissions: &snapshot.permissions,
                    image_id: &snapshot.image_id,
                    icon: &icon,
                    icon_type: &icon_type,
                },
            )
            .await?;
            runtime::create_container(&self.db, &self.docker, &manifest, &permissions).await
        }
        .await;
        if let Err(err) = restored {
            // Bring the package back as its record now stands, so it isn't left without a
            // container. Its data may be partly restored; restoring again replaces it.
            let recovered = async {
                let row = repo::find(&self.db, package)
                    .await?
                    .ok_or(ApiError::NotFound)?;
                let (manifest, permissions) = parse_row(&row)?;
                runtime::ensure_running(&self.db, &self.docker, &manifest, &permissions).await
            }
            .await;
            if let Err(err) = recovered {
                tracing::error!(
                    ?err,
                    package,
                    "failed to start package after a failed restore"
                );
            }
            return Err(err);
        }

        self.upstreams
            .write()
            .unwrap()
            .insert(package.to_owned(), runtime::upstream(&manifest));
        if current.image_id != snapshot.image_id {
            runtime::remove_if_untagged(&self.docker, &current.image_id).await;
        }
        tracing::info!(
            package,
            snapshot = id,
            from = current.version,
            to = snapshot.version,
            by = %caller,
            "restored snapshot"
        );
        self.get(package).await
    }

    async fn delete_snapshot(
        &self,
        package: &str,
        id: i64,
        caller: &Caller,
    ) -> Result<(), ApiError> {
        let _guard = self.lock.lock().await;
        find_row(&self.db, package, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        self.remove_snapshot(package, id).await?;
        tracing::info!(package, snapshot = id, by = %caller, "deleted snapshot");
        Ok(())
    }

    /// Deletes every snapshot of the package, when it's deleted. The caller holds the lock.
    pub(super) async fn delete_snapshots(&self, package: &str) -> Result<(), ApiError> {
        for row in list_rows(&self.db, package).await? {
            self.remove_snapshot(package, row.id).await?;
        }
        match tokio::fs::remove_dir(self.snapshot_dir(package)).await {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%err, package, "failed to remove the snapshot dir");
            }
            _ => {}
        }
        Ok(())
    }

    async fn remove_snapshot(&self, package: &str, id: i64) -> Result<(), ApiError> {
        delete_row(&self.db, id).await?;
        runtime::remove_snapshot_image(&self.docker, package, id).await;
        match tokio::fs::remove_file(self.snapshot_archive(package, id)).await {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%err, package, snapshot = id, "failed to remove snapshot archive");
            }
            _ => {}
        }
        Ok(())
    }
}

pub fn routes(router: Router<AppState>) -> Router<AppState> {
    router
        .route("/{name}/snapshots", get(list).post(create))
        .route("/{name}/snapshots/{id}", delete(remove))
        .route("/{name}/snapshots/{id}/restore", post(restore))
}

async fn list(
    _caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<SnapshotList>, ApiError> {
    Ok(Json(state.packages.list_snapshots(&name).await?))
}

#[derive(Deserialize, Default)]
struct CreateRequest {
    #[serde(default)]
    label: Option<String>,
}

// Snapshotting and restoring run as their own task, like installs: the package stops meanwhile,
// which cuts off its own request when it snapshots or restores itself.

async fn create(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<CreateRequest>,
) -> Result<(StatusCode, Json<SnapshotView>), ApiError> {
    let manager = Arc::clone(&state.packages);
    let snapshot =
        tokio::spawn(async move { manager.create_snapshot(&name, req.label, &caller).await })
            .await
            .map_err(ApiError::internal)??;
    Ok((StatusCode::CREATED, Json(snapshot)))
}

async fn restore(
    caller: Caller,
    State(state): State<AppState>,
    Path((name, id)): Path<(String, i64)>,
) -> Result<Json<PackageView>, ApiError> {
    let manager = Arc::clone(&state.packages);
    let package = tokio::spawn(async move { manager.restore_snapshot(&name, id, &caller).await })
        .await
        .map_err(ApiError::internal)??;
    Ok(Json(package))
}

async fn remove(
    caller: Caller,
    State(state): State<AppState>,
    Path((name, id)): Path<(String, i64)>,
) -> Result<StatusCode, ApiError> {
    state.packages.delete_snapshot(&name, id, &caller).await?;
    Ok(StatusCode::NO_CONTENT)
}
