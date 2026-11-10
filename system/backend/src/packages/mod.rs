//! Package management: installing `.brx` files, listing and removing packages.

mod archive;
mod manifest;
mod repo;
mod runtime;
mod snapshots;
mod storage;
mod supervisor;

use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{Arc, RwLock, atomic::AtomicBool},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use serde::Serialize;
use sqlx::SqlitePool;
use tempfile::NamedTempFile;
use tokio::{io::AsyncWriteExt, sync::Mutex};

pub use self::manifest::{Manifest, is_valid_name};
use self::repo::PackageRow;
use crate::{
    AppState,
    auth::{Caller, package_tokens},
    db::utc,
    docker::Docker,
    error::ApiError,
    labels::{LabelQuery, Labels},
    tunnels,
};

pub struct Manager {
    db: SqlitePool,
    docker: Docker,
    data_dir: PathBuf,
    /// Serializes installs, upgrades and deletes, so they never race on a container or image tag.
    lock: Mutex<()>,
    /// Where the proxy sends each package's requests: `host:port` on the package network.
    upstreams: RwLock<HashMap<String, String>>,
    /// Connected dev tunnels; a package can't take a name a tunnel is using.
    tunnels: Arc<tunnels::Registry>,
    /// How many snapshots a package can have.
    snapshot_limit: usize,
    /// Recent crashes and pending restarts.
    supervision: std::sync::Mutex<supervisor::Supervision>,
    /// Set once the system is stopping its packages: they aren't restarted anymore.
    shutting_down: AtomicBool,
}

/// A package as the API returns it.
#[derive(Serialize)]
pub struct PackageView {
    name: String,
    version: String,
    port: u16,
    data_dir: String,
    /// Granted permissions.
    permissions: Vec<String>,
    /// From the manifest.
    labels: Labels,
    icon_url: String,
    /// The container's state (`running`, `exited`, ...), `missing`, `restarting` while a restart
    /// after a crash waits, or `crashed` when it crashed too often and was left stopped.
    status: String,
    /// Set when `status` is `crashed`.
    crash: Option<Crash>,
    installed_at: String,
    updated_at: String,
}

#[derive(Serialize)]
struct Crash {
    at: String,
    /// How the container exited the last time.
    exit_code: i64,
}

impl Manager {
    pub async fn new(
        db: SqlitePool,
        docker: Docker,
        data_dir: PathBuf,
        tunnels: Arc<tunnels::Registry>,
        snapshot_limit: usize,
    ) -> Result<Self, ApiError> {
        // Uploads and snapshots in the making land here; whatever is left over was interrupted by a
        // restart.
        let tmp = data_dir.join("tmp");
        match tokio::fs::remove_dir_all(&tmp).await {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
            _ => {}
        }
        tokio::fs::create_dir_all(&tmp).await?;
        package_tokens::revoke_orphans(&db).await?;
        runtime::remove_helpers(&docker).await;

        let mut upstreams = HashMap::new();
        for row in repo::list(&db).await? {
            match parse_row(&row) {
                Ok((manifest, _)) => {
                    upstreams.insert(row.name, runtime::upstream(&manifest));
                }
                Err(err) => tracing::error!(?err, package = row.name, "failed to load package"),
            }
        }
        Ok(Self {
            db,
            docker,
            data_dir,
            lock: Mutex::new(()),
            upstreams: RwLock::new(upstreams),
            tunnels,
            snapshot_limit,
            supervision: Default::default(),
            shutting_down: AtomicBool::new(false),
        })
    }

    /// The `host:port` the package serves on, if it's installed.
    pub fn upstream(&self, name: &str) -> Option<String> {
        self.upstreams.read().unwrap().get(name).cloned()
    }

    /// Makes sure every installed package has a running container, e.g. after one was removed by
    /// hand, except the crashed ones. Failures are logged per package, so one broken package doesn't
    /// block the others.
    async fn reconcile(&self) {
        let _guard = self.lock.lock().await;
        let rows = match repo::list(&self.db).await {
            Ok(rows) => rows,
            Err(err) => return tracing::error!(%err, "failed to list packages"),
        };
        for row in rows.into_iter().filter(|row| row.crashed_at.is_none()) {
            let result = async {
                let (manifest, permissions) = parse_row(&row)?;
                runtime::ensure_running(&self.db, &self.docker, &manifest, &permissions).await
            }
            .await;
            if let Err(err) = result {
                tracing::error!(?err, package = row.name, "failed to start package");
            }
        }
    }

    /// A file in the data dir's `tmp`, deleted when dropped unless it's persisted. It's on the same
    /// file system as the rest of the data dir, so persisting it is a rename.
    fn temp_file(&self, prefix: &str, suffix: &str) -> io::Result<NamedTempFile> {
        tempfile::Builder::new()
            .prefix(prefix)
            .suffix(suffix)
            .tempfile_in(self.data_dir.join("tmp"))
    }

    async fn list(&self) -> Result<Vec<PackageView>, ApiError> {
        let states = runtime::container_states(&self.docker).await?;
        repo::list(&self.db)
            .await?
            .into_iter()
            .map(|row| self.view(row, &states))
            .collect()
    }

    async fn get(&self, name: &str) -> Result<PackageView, ApiError> {
        let row = repo::find(&self.db, name)
            .await?
            .ok_or(ApiError::NotFound)?;
        self.view(row, &runtime::container_states(&self.docker).await?)
    }

    /// Installs the uploaded package, or upgrades it when a package with its name exists.
    /// Every permission the manifest requests must be in `grants`.
    /// Returns the package and whether it was newly installed.
    async fn install(
        &self,
        upload: NamedTempFile,
        grants: Vec<String>,
        caller: &Caller,
    ) -> Result<(PackageView, bool), ApiError> {
        let path = upload.path().to_owned();
        let package = tokio::task::spawn_blocking(move || archive::read(&path))
            .await
            .map_err(ApiError::internal)?
            .map_err(ApiError::BadRequest)?;
        let manifest = &package.manifest;
        let name = manifest.name.as_str();

        let mut permissions = manifest.permissions.clone();
        permissions.sort();
        permissions.dedup();
        let missing: Vec<String> = permissions
            .iter()
            .filter(|permission| !grants.contains(permission))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(ApiError::PermissionsRequired(missing));
        }

        let _guard = self.lock.lock().await;
        if self.tunnels.contains(name) {
            return Err(ApiError::Conflict(format!(
                "a dev tunnel named {name} is connected"
            )));
        }
        let previous = repo::find(&self.db, name).await?;

        let image_id = runtime::load_image(
            &self.docker,
            name,
            archive::image_stream(upload.path().to_owned()),
        )
        .await?;
        drop(upload);

        self.forget_crashes(name);
        if let Err(err) =
            runtime::create_container(&self.db, &self.docker, manifest, &permissions).await
        {
            self.roll_back(name, &image_id, previous.as_ref()).await;
            return Err(err);
        }

        repo::upsert(
            &self.db,
            repo::NewPackage {
                name,
                version: &manifest.version,
                manifest: &package.manifest_json,
                permissions: &serde_json::to_string(&permissions).map_err(ApiError::internal)?,
                image_id: &image_id,
                icon: &package.icon,
                icon_type: package.icon_type,
            },
        )
        .await?;
        self.upstreams
            .write()
            .unwrap()
            .insert(name.to_owned(), runtime::upstream(manifest));

        // The old image lost its tag to the new one; delete it unless something else tags it.
        if let Some(previous) = &previous
            && previous.image_id != image_id
        {
            runtime::remove_if_untagged(&self.docker, &previous.image_id).await;
        }

        match &previous {
            Some(previous) => tracing::info!(
                package = name,
                from = previous.version,
                to = manifest.version,
                by = %caller,
                "upgraded package"
            ),
            None => tracing::info!(
                package = name,
                version = manifest.version,
                by = %caller,
                "installed package"
            ),
        }
        Ok((self.get(name).await?, previous.is_none()))
    }

    /// Undoes a failed install: removes the new container and image, and brings back the
    /// previous version on an upgrade.
    async fn roll_back(&self, name: &str, image_id: &str, previous: Option<&PackageRow>) {
        let result = async {
            runtime::remove_container(&self.docker, name).await?;
            match previous {
                Some(previous) => {
                    runtime::retag(&self.docker, name, &previous.image_id).await?;
                    let (manifest, permissions) = parse_row(previous)?;
                    runtime::create_container(&self.db, &self.docker, &manifest, &permissions)
                        .await?;
                }
                None => {
                    runtime::remove_image(&self.docker, name).await;
                    package_tokens::revoke(&self.db, name).await?;
                }
            }
            runtime::remove_if_untagged(&self.docker, image_id).await;
            Ok::<_, ApiError>(())
        }
        .await;
        if let Err(err) = result {
            tracing::error!(?err, package = name, "failed to roll back install");
        }
    }

    /// Removes the container, the image, the snapshots and the record. The package's data is kept,
    /// so reinstalling it picks it up again.
    async fn delete(&self, name: &str, caller: &Caller) -> Result<(), ApiError> {
        let _guard = self.lock.lock().await;
        repo::find(&self.db, name)
            .await?
            .ok_or(ApiError::NotFound)?;
        runtime::remove_container(&self.docker, name).await?;
        self.forget_crashes(name);
        runtime::remove_image(&self.docker, name).await;
        self.delete_snapshots(name).await?;
        repo::delete(&self.db, name).await?;
        package_tokens::revoke(&self.db, name).await?;
        crate::pages::delete_for_package(&self.db, name).await?;
        self.upstreams.write().unwrap().remove(name);
        tracing::info!(package = name, by = %caller, "deleted package");
        Ok(())
    }
}

fn parse_row(row: &PackageRow) -> Result<(Manifest, Vec<String>), ApiError> {
    parse(&row.manifest, &row.permissions)
}

/// A stored manifest and its granted permissions (a JSON array).
fn parse(manifest: &str, permissions: &str) -> Result<(Manifest, Vec<String>), ApiError> {
    let manifest = Manifest::parse(manifest).map_err(ApiError::internal)?;
    let permissions = serde_json::from_str(permissions).map_err(ApiError::internal)?;
    Ok((manifest, permissions))
}

impl Manager {
    fn view(
        &self,
        row: PackageRow,
        states: &HashMap<String, String>,
    ) -> Result<PackageView, ApiError> {
        let (manifest, permissions) = parse_row(&row)?;
        let crash = row.crashed_at.as_deref().map(|at| Crash {
            at: utc(at),
            exit_code: row.crash_exit_code.unwrap_or(-1),
        });
        let status = match &crash {
            Some(_) => "crashed".into(),
            None if self.restart_pending(&row.name) => "restarting".into(),
            None => states
                .get(&row.name)
                .cloned()
                .unwrap_or_else(|| "missing".into()),
        };
        Ok(PackageView {
            icon_url: format!("/api/packages/{}/icon", row.name),
            status,
            crash,
            name: row.name,
            version: row.version,
            port: manifest.port,
            data_dir: manifest.data_dir,
            permissions,
            labels: manifest.labels,
            installed_at: utc(&row.installed_at),
            updated_at: utc(&row.updated_at),
        })
    }
}

pub fn router() -> Router<AppState> {
    let router = Router::new()
        .route(
            "/",
            // Packages carry whole Docker images; the upload is streamed to disk, not buffered.
            get(list).post(install).layer(DefaultBodyLimit::disable()),
        )
        .route("/{name}", get(show).delete(delete))
        .route("/{name}/icon", get(icon));
    supervisor::routes(snapshots::routes(router))
}

/// Every package, or those with the labels asked for (`?label=<key>` or `?label=<key>=<value>`).
async fn list(
    _caller: Caller,
    State(state): State<AppState>,
    labels: LabelQuery,
) -> Result<Json<Vec<PackageView>>, ApiError> {
    let mut packages = state.packages.list().await?;
    packages.retain(|package| labels.matches(&package.labels));
    Ok(Json(packages))
}

async fn show(
    _caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<PackageView>, ApiError> {
    Ok(Json(state.packages.get(&name).await?))
}

/// `multipart/form-data` with a `file` field holding the `.brx`, and a `grant` field for each
/// permission the package requests (e.g. `grant=docker`).
async fn install(
    caller: Caller,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<PackageView>), ApiError> {
    let bad_multipart =
        |err: axum::extract::multipart::MultipartError| ApiError::BadRequest(err.body_text());
    let mut upload = None;
    let mut grants = Vec::new();
    while let Some(mut field) = multipart.next_field().await.map_err(bad_multipart)? {
        match field.name() {
            Some("file") => {
                let file = state.packages.temp_file("upload-", ".brx")?;
                let mut writer = tokio::fs::File::from_std(file.reopen()?);
                while let Some(chunk) = field.chunk().await.map_err(bad_multipart)? {
                    writer.write_all(&chunk).await?;
                }
                writer.flush().await?;
                upload = Some(file);
            }
            Some("grant") => grants.push(field.text().await.map_err(bad_multipart)?),
            _ => {}
        }
    }
    let upload = upload.ok_or_else(|| ApiError::BadRequest("missing the file field".into()))?;

    // Run the install as its own task: if the client disconnects (or the package being upgraded
    // made this request and gets stopped), it still finishes or rolls back instead of stopping halfway.
    let manager = Arc::clone(&state.packages);
    let (package, created) =
        tokio::spawn(async move { manager.install(upload, grants, &caller).await })
            .await
            .map_err(ApiError::internal)??;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(package)))
}

async fn delete(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    // Its own task, like install: a package deleting itself stops the container making the request.
    let manager = Arc::clone(&state.packages);
    tokio::spawn(async move { manager.delete(&name, &caller).await })
        .await
        .map_err(ApiError::internal)??;
    Ok(StatusCode::NO_CONTENT)
}

/// Public, so the UI can use it in an `<img>`. Icons are package-supplied SVGs, so the response
/// gets a CSP that blocks scripts in case one is opened directly.
async fn icon(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let (icon, icon_type) = repo::icon(&state.packages.db, &name)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, icon_type),
            (header::CACHE_CONTROL, "no-cache".into()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; sandbox".into(),
            ),
        ],
        icon,
    ))
}
