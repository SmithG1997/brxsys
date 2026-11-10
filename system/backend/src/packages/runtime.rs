//! Docker side of packages: images and containers.

use std::{collections::HashMap, io, path::Path};

use bollard::{
    models::{
        ContainerCreateBody, ContainerSummary, ContainerSummaryStateEnum, ContainerUpdateBody,
        EventMessage, HostConfig, Mount, MountType, NetworkConnectRequest, RestartPolicy,
        RestartPolicyNameEnum,
    },
    query_parameters::{
        CreateContainerOptions, DownloadFromContainerOptions, EventsOptions, ImportImageOptions,
        ListContainersOptions, ListImagesOptions, LogsOptions, RemoveContainerOptions,
        RemoveImageOptions, StopContainerOptions, TagImageOptions, UploadToContainerOptions,
    },
};
use bytes::Bytes;
use futures_util::{Stream, StreamExt, TryStreamExt};
use sqlx::SqlitePool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{
    manifest::{self, Manifest},
    storage,
};
use crate::{
    auth::package_tokens,
    docker::{self, Docker, PACKAGE_LABEL, SYSTEM_LABEL, TYPE_LABEL, status_code},
    error::ApiError,
};

const DOCKER_SOCKET: &str = "/var/run/docker.sock";

fn container_name(package: &str) -> String {
    format!("brxsys-pkg-{package}")
}

/// The package's address on the package network, where the proxy reaches it.
/// The container name resolves through Docker's DNS on the network.
pub fn upstream(manifest: &Manifest) -> String {
    format!("{}:{}", container_name(&manifest.name), manifest.port)
}

/// The tag of the package's current image. Containers are created from it.
pub fn image_tag(package: &str) -> (String, &'static str) {
    (format!("brxsys-pkg/{package}"), "latest")
}

fn image_ref(package: &str) -> String {
    let (repo, tag) = image_tag(package);
    format!("{repo}:{tag}")
}

/// The tag that keeps a snapshot's image, so removing other tags never deletes it.
fn snapshot_ref(package: &str, snapshot: i64) -> String {
    format!("{}:snap-{snapshot}", image_tag(package).0)
}

/// Loads a `docker save` tarball, tags it as the package's current image and returns its id.
///
/// The tags stored in the tarball are whatever the packager used. `docker load` applies them to
/// the host, possibly moving a tag the host already had (e.g. `nginx:latest`). Afterwards, tags
/// that didn't exist before are removed and moved ones are pointed back where they were, so a
/// package can't clobber host images and old package images don't stay referenced.
pub async fn load_image<S>(docker: &Docker, package: &str, tarball: S) -> Result<String, ApiError>
where
    S: Stream<Item = io::Result<Bytes>> + Send + 'static,
{
    let client = docker.client();
    let bad_image =
        |message: String| ApiError::BadRequest(format!("image.tar could not be loaded: {message}"));

    let tags_before = image_tags(docker).await?;
    let mut output = client.import_image_stream(
        ImportImageOptions {
            quiet: true,
            ..Default::default()
        },
        tarball,
        None,
    );
    let mut loaded = Vec::new();
    while let Some(info) = output.next().await {
        let info = info.map_err(|err| bad_image(err.to_string()))?;
        if let Some(detail) = info.error_detail {
            return Err(bad_image(detail.message.unwrap_or_default()));
        }
        // One line per image: "Loaded image: repo:tag", or "Loaded image ID: sha256:..." when untagged.
        for line in info.stream.iter().flat_map(|stream| stream.lines()) {
            if let Some(reference) = line
                .strip_prefix("Loaded image ID: ")
                .or_else(|| line.strip_prefix("Loaded image: "))
            {
                loaded.push(reference.trim().to_owned());
            }
        }
    }

    let mut ids = Vec::new();
    for reference in &loaded {
        let id = client
            .inspect_image(reference)
            .await?
            .id
            .unwrap_or_default();
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let [id] = ids.as_slice() else {
        return Err(bad_image(format!(
            "expected exactly one image, found {}",
            ids.len()
        )));
    };

    let own = image_ref(package);
    tag(docker, id, &own).await?;
    for reference in loaded
        .iter()
        .filter(|reference| !reference.starts_with("sha256:") && **reference != own)
    {
        match tags_before.get(reference) {
            Some(before) if before == id => {}
            Some(before) => {
                if let Err(err) = tag(docker, before, reference).await {
                    tracing::warn!(
                        ?err,
                        reference,
                        "failed to restore an image tag overwritten by a package"
                    );
                }
            }
            None => untag(docker, reference).await,
        }
    }
    Ok(id.clone())
}

/// Every image tag on the host, with the image id it points to.
async fn image_tags(docker: &Docker) -> Result<HashMap<String, String>, ApiError> {
    let images = docker
        .client()
        .list_images(None::<ListImagesOptions>)
        .await?;
    Ok(images
        .into_iter()
        .flat_map(|image| {
            let id = image.id;
            image
                .repo_tags
                .into_iter()
                .map(move |reference| (reference, id.clone()))
        })
        .collect())
}

/// Points `reference` (`repo:tag`) at `image_id`.
async fn tag(docker: &Docker, image_id: &str, reference: &str) -> Result<(), ApiError> {
    let (repo, tag) = reference
        .rsplit_once(':')
        .filter(|(_, tag)| !tag.contains('/'))
        .unwrap_or((reference, "latest"));
    docker
        .client()
        .tag_image(
            image_id,
            Some(TagImageOptions {
                repo: Some(repo.into()),
                tag: Some(tag.into()),
            }),
        )
        .await?;
    Ok(())
}

/// Points the package's image tag back at `image_id`, e.g. to roll back a failed upgrade.
pub async fn retag(docker: &Docker, package: &str, image_id: &str) -> Result<(), ApiError> {
    tag(docker, image_id, &image_ref(package)).await
}

/// Removes a tag; Docker deletes the image too when that was its last tag. Failures are logged: a
/// leftover image wastes space but breaks nothing, and a 409 means a container still uses it.
async fn untag(docker: &Docker, reference: &str) {
    let result = docker
        .client()
        .remove_image(reference, None::<RemoveImageOptions>, None)
        .await;
    match result {
        Ok(_) => {}
        Err(err) if matches!(status_code(&err), Some(404 | 409)) => {}
        Err(err) => tracing::warn!(%err, reference, "failed to remove image"),
    }
}

/// Removes the package's image tag, and the image unless something else uses it.
pub async fn remove_image(docker: &Docker, package: &str) {
    untag(docker, &image_ref(package)).await;
}

/// Tags `image_id` for the snapshot, so it's kept as long as the snapshot is.
pub async fn tag_snapshot(
    docker: &Docker,
    package: &str,
    snapshot: i64,
    image_id: &str,
) -> Result<(), ApiError> {
    tag(docker, image_id, &snapshot_ref(package, snapshot)).await
}

/// Removes the snapshot's tag, and its image unless something else uses it.
pub async fn remove_snapshot_image(docker: &Docker, package: &str, snapshot: i64) {
    untag(docker, &snapshot_ref(package, snapshot)).await;
}

/// Deletes an image by id if it has no tags left, e.g. a package's previous image after an
/// upgrade. Deleting by id would also drop tags, so tagged images (the host's own, or later a
/// snapshot's) are left alone.
pub async fn remove_if_untagged(docker: &Docker, image_id: &str) {
    match docker.client().inspect_image(image_id).await {
        Ok(image) if image.repo_tags.as_ref().is_none_or(Vec::is_empty) => {
            untag(docker, image_id).await
        }
        Ok(_) => {}
        Err(err) if status_code(&err) == Some(404) => {}
        Err(err) => tracing::warn!(%err, image_id, "failed to inspect image"),
    }
}

/// Creates and starts the package's container from its current image, replacing the package's
/// existing container if there is one. The container gets a new package token.
pub async fn create_container(
    db: &SqlitePool,
    docker: &Docker,
    manifest: &Manifest,
    permissions: &[String],
) -> Result<(), ApiError> {
    let mounts = storage::mounts(docker, manifest).await?;
    create(db, docker, manifest, permissions, mounts).await
}

/// [`create_container`] with the package's storage already set up.
async fn create(
    db: &SqlitePool,
    docker: &Docker,
    manifest: &Manifest,
    permissions: &[String],
    mut mounts: Vec<Mount>,
) -> Result<(), ApiError> {
    let name = &manifest.name;
    let container = container_name(name);
    let granted = |permission: &str| permissions.iter().any(|granted| granted == permission);

    if granted(manifest::DOCKER_HOST_ACCESS) {
        mounts.push(storage::bind(DOCKER_SOCKET.as_ref(), DOCKER_SOCKET));
    }

    let body = ContainerCreateBody {
        image: Some(image_ref(name)),
        env: Some(vec![
            // The system's public port is 8080 in both dev and release.
            format!("BRXSYS_URL=http://{}:8080", docker::SYSTEM_ALIAS),
            format!("BRXSYS_TOKEN={}", package_tokens::issue(db, name).await?),
            format!("BRXSYS_PKG_NAME={name}"),
            format!("BRXSYS_PUBLIC_PATH=/pkg/{name}/"),
        ]),
        // The labels, not the name, are what identify the container as this package's.
        labels: Some(HashMap::from([
            (SYSTEM_LABEL.into(), docker.system_id().into()),
            (PACKAGE_LABEL.into(), name.clone()),
        ])),
        host_config: Some(HostConfig {
            mounts: Some(mounts),
            network_mode: Some(docker.network().into()),
            restart_policy: Some(no_restart()),
            privileged: Some(granted(manifest::PRIVILEGED)),
            ..Default::default()
        }),
        ..Default::default()
    };

    remove_container(docker, name).await?;
    let client = docker.client();
    let created = client
        .create_container(
            Some(CreateContainerOptions {
                name: Some(container.clone()),
                ..Default::default()
            }),
            body,
        )
        .await
        .map_err(|err| match status_code(&err) {
            // Only our own (labelled) containers are removed above, so this is someone else's.
            Some(409) => ApiError::Conflict(format!(
                "a container named {container} already exists and doesn't belong to this system"
            )),
            _ => err.into(),
        })?;
    client.start_container(&created.id, None).await?;
    Ok(())
}

/// Docker never restarts a package by itself: the system restarts crashed packages (see
/// `supervisor.rs`) and starts them all when it starts.
fn no_restart() -> RestartPolicy {
    RestartPolicy {
        name: Some(RestartPolicyNameEnum::NO),
        maximum_retry_count: None,
    }
}

/// Label filter matching this system's package containers, or one package's.
fn label_filter(docker: &Docker, package: Option<&str>) -> HashMap<String, Vec<String>> {
    let package = match package {
        Some(package) => format!("{PACKAGE_LABEL}={package}"),
        None => PACKAGE_LABEL.into(),
    };
    let system = format!("{SYSTEM_LABEL}={}", docker.system_id());
    HashMap::from([("label".into(), vec![system, package])])
}

/// This system's containers for `package` (normally one), or for every package.
async fn package_containers(
    docker: &Docker,
    package: Option<&str>,
) -> Result<Vec<ContainerSummary>, ApiError> {
    Ok(docker
        .client()
        .list_containers(Some(ListContainersOptions {
            all: true,
            filters: Some(label_filter(docker, package)),
            ..Default::default()
        }))
        .await?)
}

/// Stops a container gracefully. Already stopped or gone is fine.
async fn stop(docker: &Docker, id: &str) -> Result<(), ApiError> {
    let options = StopContainerOptions {
        t: Some(10),
        ..Default::default()
    };
    match docker.client().stop_container(id, Some(options)).await {
        // 304: already stopped.
        Ok(()) => Ok(()),
        Err(err) if matches!(status_code(&err), Some(304 | 404)) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// Stops the package's containers gracefully, and tells whether one was running.
pub async fn stop_container(docker: &Docker, package: &str) -> Result<bool, ApiError> {
    let mut running = false;
    for container in package_containers(docker, Some(package)).await? {
        let Some(id) = container.id else { continue };
        running |= container.state == Some(ContainerSummaryStateEnum::RUNNING);
        stop(docker, &id).await?;
    }
    Ok(running)
}

/// Stops every package's containers at once, e.g. when the system shuts down. Failures are logged.
pub async fn stop_all(docker: &Docker) {
    let containers = match package_containers(docker, None).await {
        Ok(containers) => containers,
        Err(err) => return tracing::error!(?err, "failed to list package containers"),
    };
    let stops = containers
        .into_iter()
        .filter(|container| container.state == Some(ContainerSummaryStateEnum::RUNNING))
        .filter_map(|container| container.id)
        .map(|id| async move {
            if let Err(err) = stop(docker, &id).await {
                tracing::error!(?err, id, "failed to stop package container");
            }
        });
    futures_util::future::join_all(stops).await;
}

/// Whether the container is running, or `None` if it's gone.
pub async fn is_running(docker: &Docker, id: &str) -> Result<Option<bool>, ApiError> {
    match docker.client().inspect_container(id, None).await {
        Ok(container) => Ok(Some(
            container
                .state
                .and_then(|state| state.running)
                .unwrap_or(false),
        )),
        Err(err) if status_code(&err) == Some(404) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// The last `lines` lines the package's container wrote, stdout and stderr together.
pub async fn logs(docker: &Docker, package: &str, lines: usize) -> Result<String, ApiError> {
    let containers = package_containers(docker, Some(package)).await?;
    let Some(id) = containers.into_iter().find_map(|container| container.id) else {
        return Ok(String::new());
    };
    let options = LogsOptions {
        stdout: true,
        stderr: true,
        tail: lines.to_string(),
        ..Default::default()
    };
    let mut output = docker.client().logs(&id, Some(options));
    let mut text = String::new();
    while let Some(chunk) = output.try_next().await? {
        text.push_str(&String::from_utf8_lossy(&chunk.into_bytes()));
    }
    Ok(text)
}

/// Lifecycle events of this system's package containers, from `since` (`<seconds>.<nanos>`) on.
pub fn events(
    docker: &Docker,
    since: &str,
) -> impl Stream<Item = Result<EventMessage, bollard::errors::Error>> + use<> {
    let mut filters = label_filter(docker, None);
    filters.insert("type".into(), vec!["container".into()]);
    filters.insert(
        "event".into(),
        ["start", "stop", "die", "destroy"].map(String::from).into(),
    );
    docker.client().events(Some(EventsOptions {
        since: Some(since.into()),
        until: None,
        filters: Some(filters),
    }))
}

/// Stops the package's containers gracefully and removes them. None existing is fine.
pub async fn remove_container(docker: &Docker, package: &str) -> Result<(), ApiError> {
    let client = docker.client();
    for container in package_containers(docker, Some(package)).await? {
        let Some(id) = container.id else { continue };
        stop(docker, &id).await?;
        match client
            .remove_container(
                &id,
                Some(RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await
        {
            Ok(()) => {}
            Err(err) if status_code(&err) == Some(404) => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

/// Container state per package name (`running`, `exited`, ...).
pub async fn container_states(docker: &Docker) -> Result<HashMap<String, String>, ApiError> {
    Ok(package_containers(docker, None)
        .await?
        .into_iter()
        .filter_map(|container| {
            let package = container.labels?.remove(PACKAGE_LABEL)?;
            Some((package, container.state?.to_string()))
        })
        .collect())
}

/// Picks up the package's container by its labels and makes sure it has the package's storage, is
/// on the package network and is running. Other networks it was connected to are left alone, they
/// may be on purpose.
///
/// - No container, or one without the package's storage mounted (e.g. created before the shared
///   dir existed, or with a data dir stored differently): create one.
/// - A missing or no longer valid `BRXSYS_TOKEN` (e.g. created before package tokens, or with the
///   db restored from a backup): create one, which issues a new token.
/// - Not attached to the package network (by id): connect it.
/// - Not running: start it.
/// - If connecting or starting fails, recreate it. That is also what repairs a stopped container
///   still attached to a network that was removed: Docker refuses to start it.
pub async fn ensure_running(
    db: &SqlitePool,
    docker: &Docker,
    manifest: &Manifest,
    permissions: &[String],
) -> Result<(), ApiError> {
    let name = manifest.name.as_str();
    let mounts = storage::mounts(docker, manifest).await?;
    let containers = package_containers(docker, Some(name)).await?;
    let container = match containers.as_slice() {
        [] => {
            tracing::info!(package = name, "package container is missing, creating it");
            return create(db, docker, manifest, permissions, mounts).await;
        }
        [container] if mounts.iter().all(|mount| has_mount(container, mount)) => container,
        [_] => {
            tracing::info!(
                package = name,
                "package container's storage changed, recreating it"
            );
            return create(db, docker, manifest, permissions, mounts).await;
        }
        _ => {
            tracing::warn!(
                package = name,
                "package has several containers, recreating it"
            );
            return create(db, docker, manifest, permissions, mounts).await;
        }
    };
    let id = container.id.clone().unwrap_or_default();
    let client = docker.client();

    let inspected = client.inspect_container(&id, None).await?;
    // Created when Docker restarted packages by itself (`unless-stopped`).
    let restart_policy = inspected
        .host_config
        .as_ref()
        .and_then(|config| config.restart_policy.as_ref())
        .and_then(|policy| policy.name);
    if !matches!(
        restart_policy,
        None | Some(RestartPolicyNameEnum::NO | RestartPolicyNameEnum::EMPTY)
    ) {
        tracing::info!(
            package = name,
            "turning off Docker's restarts of the package container"
        );
        let update = ContainerUpdateBody {
            restart_policy: Some(no_restart()),
            ..Default::default()
        };
        client.update_container(&id, update).await?;
    }
    let env = inspected.config.and_then(|config| config.env);
    let token = env
        .iter()
        .flatten()
        .find_map(|var| var.strip_prefix("BRXSYS_TOKEN="));
    let token_valid = match token {
        Some(token) => package_tokens::authenticate(db, token).await?.as_deref() == Some(name),
        None => false,
    };
    if !token_valid {
        tracing::info!(
            package = name,
            "package container has no valid token, recreating it"
        );
        return create(db, docker, manifest, permissions, mounts).await;
    }

    let attached = container
        .network_settings
        .as_ref()
        .and_then(|settings| settings.networks.as_ref())
        .is_some_and(|networks| {
            networks
                .values()
                .any(|endpoint| endpoint.network_id.as_deref() == Some(docker.network_id()))
        });
    if !attached {
        tracing::warn!(
            package = name,
            network = docker.network(),
            "package container is not on the package network, connecting it"
        );
        let request = NetworkConnectRequest {
            container: id.clone(),
            endpoint_config: None,
        };
        if let Err(err) = client.connect_network(docker.network_id(), request).await {
            tracing::warn!(%err, package = name, "failed to connect package container, recreating it");
            return create(db, docker, manifest, permissions, mounts).await;
        }
    }

    if container.state != Some(ContainerSummaryStateEnum::RUNNING)
        && let Err(err) = client.start_container(&id, None).await
    {
        tracing::warn!(%err, package = name, "failed to start package container, recreating it");
        return create(db, docker, manifest, permissions, mounts).await;
    }
    Ok(())
}

/// Whether the container has `mount`: the same volume, or the same host path, at the same place.
fn has_mount(container: &ContainerSummary, mount: &Mount) -> bool {
    container.mounts.iter().flatten().any(|point| {
        point.destination == mount.target
            && match mount.typ {
                Some(MountType::VOLUME) => point.name == mount.source,
                _ => point.source == mount.source,
            }
    })
}

/// Where helper containers mount the package's data dir.
const HELPER_DATA_DIR: &str = "/brxsys-data";
const HELPER_TYPE: &str = "helper";

/// A short-lived container with the package's data dir mounted, to read and write it through
/// Docker. Packages often write as root, and Docker can read and replace every file, which the
/// system's own user can't. It runs the system's own image, which has a shell, and only runs at all
/// for `script`; reading and writing files works on a container that never started.
struct Helper {
    id: String,
}

impl Helper {
    async fn create(docker: &Docker, package: &str, script: &str) -> Result<Self, ApiError> {
        let image = docker.helper_image().ok_or_else(|| {
            ApiError::internal("package data can only be archived when the system runs in Docker")
        })?;
        let mount = storage::data_mount(docker, package, HELPER_DATA_DIR).await?;
        let body = ContainerCreateBody {
            image: Some(image.into()),
            entrypoint: Some(vec!["sh".into(), "-c".into()]),
            cmd: Some(vec![script.into()]),
            user: Some("0:0".into()),
            // No package label: it isn't the package's container.
            labels: Some(HashMap::from([
                (SYSTEM_LABEL.into(), docker.system_id().into()),
                (TYPE_LABEL.into(), HELPER_TYPE.into()),
            ])),
            host_config: Some(HostConfig {
                mounts: Some(vec![mount]),
                network_mode: Some("none".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let created = docker
            .client()
            .create_container(None::<CreateContainerOptions>, body)
            .await?;
        Ok(Self { id: created.id })
    }

    /// Runs the script to the end; fails unless it exits with 0.
    async fn run(&self, docker: &Docker) -> Result<(), ApiError> {
        let client = docker.client();
        client.start_container(&self.id, None).await?;
        let exit = client.wait_container(&self.id, None).next().await;
        match exit {
            Some(Ok(response)) if response.status_code == 0 => Ok(()),
            Some(Ok(response)) => Err(ApiError::internal(format!(
                "helper container exited with {}",
                response.status_code
            ))),
            Some(Err(bollard::errors::Error::DockerContainerWaitError { error, code })) => Err(
                ApiError::internal(format!("helper container exited with {code}: {error}")),
            ),
            Some(Err(err)) => Err(err.into()),
            None => Err(ApiError::internal("helper container vanished")),
        }
    }

    async fn remove(self, docker: &Docker) {
        let options = RemoveContainerOptions {
            force: true,
            ..Default::default()
        };
        if let Err(err) = docker
            .client()
            .remove_container(&self.id, Some(options))
            .await
        {
            tracing::warn!(%err, id = self.id, "failed to remove helper container");
        }
    }
}

/// Removes helper containers left over from a restart in the middle of their work.
pub async fn remove_helpers(docker: &Docker) {
    let filters = HashMap::from([(
        "label".into(),
        vec![
            format!("{SYSTEM_LABEL}={}", docker.system_id()),
            format!("{TYPE_LABEL}={HELPER_TYPE}"),
        ],
    )]);
    let options = ListContainersOptions {
        all: true,
        filters: Some(filters),
        ..Default::default()
    };
    let containers = match docker.client().list_containers(Some(options)).await {
        Ok(containers) => containers,
        Err(err) => return tracing::warn!(%err, "failed to list helper containers"),
    };
    for container in containers {
        if let Some(id) = container.id {
            Helper { id }.remove(docker).await;
        }
    }
}

/// Writes a tar of the package's data dir to `out` and returns its size. Entries are relative to the
/// data dir (`./...`) and keep their owners. The package should be stopped, so nothing changes
/// while it's read.
pub async fn archive_data(
    docker: &Docker,
    package: &str,
    out: &mut tokio::fs::File,
) -> Result<u64, ApiError> {
    let helper = Helper::create(docker, package, "true").await?;
    let result = async {
        let options = DownloadFromContainerOptions {
            // The trailing `/.` gives the dir's contents rather than the dir itself.
            path: format!("{HELPER_DATA_DIR}/."),
        };
        let mut tar = docker
            .client()
            .download_from_container(&helper.id, Some(options));
        let mut size = 0;
        while let Some(chunk) = tar.try_next().await? {
            out.write_all(&chunk).await?;
            size += chunk.len() as u64;
        }
        out.flush().await?;
        Ok(size)
    }
    .await;
    helper.remove(docker).await;
    result
}

/// Replaces everything in the package's data dir with the contents of a tar from [`archive_data`].
/// The package must be stopped.
pub async fn restore_data(docker: &Docker, package: &str, tar: &Path) -> Result<(), ApiError> {
    // The globs cover hidden files too; one that matches nothing stays literal, which `rm -f` skips.
    let clear = format!("rm -rf {0}/* {0}/.[!.]* {0}/..?*", HELPER_DATA_DIR);
    let helper = Helper::create(docker, package, &clear).await?;
    let result = async {
        helper.run(docker).await?;
        let file = tokio::fs::File::open(tar).await?;
        let options = UploadToContainerOptions {
            path: HELPER_DATA_DIR.into(),
            ..Default::default()
        };
        docker
            .client()
            .upload_to_container(
                &helper.id,
                Some(options),
                bollard::body_try_stream(read_chunks(file)),
            )
            .await?;
        Ok(())
    }
    .await;
    helper.remove(docker).await;
    result
}

fn read_chunks(file: tokio::fs::File) -> impl Stream<Item = io::Result<Bytes>> + Send + 'static {
    futures_util::stream::try_unfold(file, |mut file| async move {
        let mut buffer = vec![0; 256 * 1024];
        let read = file.read(&mut buffer).await?;
        buffer.truncate(read);
        Ok((read > 0).then(|| (Bytes::from(buffer), file)))
    })
}
