//! Runs scripts with the host's Docker (the `docker_host_access` permission).
//!
//! A run's container gets what the package's own container has: the shared folder's mount (bind
//! or volume, so it works with either kind of storage, see the system's
//! `packages/storage.rs`) and its networks, so `BRX_URL` resolves. Both are found by inspecting
//! the package's own container at startup.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use bollard::{
    errors::Error as BollardError,
    models::{ContainerCreateBody, HostConfig, Mount, MountType, NetworkConnectRequest},
    query_parameters::{
        AttachContainerOptions, BuildImageOptions, ContainerArchiveInfoOptions, CreateImageOptions,
        KillContainerOptions, ListContainersOptions, ListImagesOptions, RemoveContainerOptions,
        RemoveImageOptions,
    },
};
use futures_util::{StreamExt, future::BoxFuture};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::{Engine, Launch, Output};
use crate::scripts::{Image, Script};

/// Where the shared folder is mounted, in the package's container and in a run's.
pub const SHARED_DIR: &str = "/shared";
/// Marks a container as a run of this package: the value names the package and its system.
const OWNER_LABEL: &str = "brxsys.scripts.owner";
const RUN_LABEL: &str = "brxsys.scripts.run";
const SCRIPT_LABEL: &str = "brxsys.scripts.script";
/// The system's label on its package containers (see the system's `docker.rs`).
const SYSTEM_LABEL: &str = "brxsys.system";
/// Built images are tagged `<repo>/<script>:<content hash>`.
const BUILD_REPO: &str = "brxsys-scripts";
/// A build context larger than this is refused: it's sent in one piece.
const MAX_CONTEXT: u64 = 256 * 1024 * 1024;

/// The limits of a run's container.
const MEMORY: i64 = 1024 * 1024 * 1024;
const NANO_CPUS: i64 = 2_000_000_000;
const PIDS: i64 = 512;
/// Runs don't run as root, so the files they write in the shared folder belong to the same user
/// as everyone else's there (the system's default uid).
const RUN_USER: &str = "1000:1000";
/// Runs the command with its stderr going into its stdout, so the two come in order: Docker reads
/// them from two pipes, and the order between those is lost.
const MERGE_SHELL: &str = "/bin/sh";
const MERGE_SCRIPT: &str = "exec \"$@\" 2>&1";

pub struct Docker {
    client: bollard::Docker,
    shared: Mount,
    networks: Vec<String>,
    owner: String,
    /// One lock per image being pulled or script being built, so runs that start together wait
    /// for the first one's image instead of making it at the same time.
    preparing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Docker {
    /// Connects to the host's Docker and finds the package's own container (by its hostname,
    /// which Docker sets to the container's id), its shared folder mount and networks.
    pub async fn connect(package: &str) -> Result<Self, String> {
        let client = bollard::Docker::connect_with_socket_defaults()
            .map_err(|err| format!("can't reach Docker: {err}"))?;
        let hostname = std::fs::read_to_string("/etc/hostname")
            .map_err(|err| format!("can't read /etc/hostname: {err}"))?;
        let me = client
            .inspect_container(hostname.trim(), None)
            .await
            .map_err(|err| format!("can't find the package's own container: {err}"))?;

        let shared = me
            .mounts
            .unwrap_or_default()
            .into_iter()
            .find(|mount| mount.destination.as_deref() == Some(SHARED_DIR))
            .ok_or("the package has no shared folder mounted at /shared")?;
        let shared = match shared.typ.as_deref() {
            Some("volume") => Mount {
                source: shared.name,
                target: Some(SHARED_DIR.into()),
                typ: Some(MountType::VOLUME),
                ..Default::default()
            },
            Some("bind") => Mount {
                source: shared.source,
                target: Some(SHARED_DIR.into()),
                typ: Some(MountType::BIND),
                ..Default::default()
            },
            other => {
                return Err(format!(
                    "the shared folder is a {other:?} mount, not a bind or volume"
                ));
            }
        };

        let mut networks: Vec<String> = me
            .network_settings
            .and_then(|settings| settings.networks)
            .unwrap_or_default()
            .into_keys()
            .collect();
        networks.sort();

        let system = me
            .config
            .and_then(|config| config.labels)
            .and_then(|mut labels| labels.remove(SYSTEM_LABEL))
            .or_else(|| crate::system::non_empty("BRXSYS_URL"))
            .unwrap_or_default();
        Ok(Self {
            client,
            shared,
            networks,
            owner: format!("{system}/{package}"),
            preparing: Mutex::default(),
        })
    }

    /// The lock for making one image: held while it's pulled or built.
    fn preparing(&self, key: String) -> Arc<tokio::sync::Mutex<()>> {
        self.preparing
            .lock()
            .unwrap()
            .entry(key)
            .or_default()
            .clone()
    }

    async fn pull(&self, image: &str, output: &Output) -> Result<String, String> {
        let reference = with_tag(image);
        if self.client.inspect_image(&reference).await.is_ok() {
            return Ok(reference);
        }
        output.line(&format!("Pulling {reference}"));
        let mut progress = self.client.create_image(
            Some(CreateImageOptions {
                from_image: Some(reference.clone()),
                ..Default::default()
            }),
            None,
            None,
        );
        while let Some(info) = progress.next().await {
            let info = info.map_err(|err| {
                let message = docker_message(&err);
                output.line(&message);
                format!("couldn't pull {reference}: {message}")
            })?;
            if let Some(detail) = info.error_detail {
                let message = detail.message.unwrap_or_default();
                output.line(&message);
                return Err(format!("couldn't pull {reference}: {message}"));
            }
            // The per-layer progress bars would drown the rest.
            let in_progress = info
                .progress_detail
                .is_some_and(|detail| detail.current.is_some());
            if let (Some(status), false) = (info.status, in_progress) {
                match info.id {
                    Some(id) => output.line(&format!("{id}: {status}")),
                    None => output.line(&status),
                }
            }
        }
        Ok(reference)
    }

    async fn build(
        &self,
        script: &Script,
        dockerfile: &str,
        output: &Output,
    ) -> Result<String, String> {
        let dir = script.dir.clone();
        let context = tokio::task::spawn_blocking(move || context_tar(&dir))
            .await
            .map_err(|err| err.to_string())?
            .map_err(|err| format!("couldn't read the script's folder: {err}"))?;
        let hash = Sha256::new()
            .chain_update(dockerfile.as_bytes())
            .chain_update([0])
            .chain_update(&context)
            .finalize();
        let hex: String = hash
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let repo = format!("{BUILD_REPO}/{}", script.name);
        let tag = format!("{repo}:{hex}");
        if self.client.inspect_image(&tag).await.is_ok() {
            return Ok(tag);
        }

        output.line(&format!("Building {tag}"));
        let mut progress = self.client.build_image(
            BuildImageOptions {
                dockerfile: dockerfile.into(),
                t: Some(tag.clone()),
                rm: true,
                forcerm: true,
                ..Default::default()
            },
            None,
            Some(bollard::body_full(context.into())),
        );
        while let Some(info) = progress.next().await {
            let info = info.map_err(|err| {
                let message = docker_message(&err);
                output.line(&message);
                format!("the build failed: {message}")
            })?;
            if let Some(stream) = &info.stream {
                output.write(stream.as_bytes());
            }
            if let Some(detail) = info.error_detail {
                let message = detail.message.unwrap_or_default();
                output.line(&message);
                return Err(format!("the build failed: {message}"));
            }
        }
        // The daemon may end the stream without an error when the build didn't tag anything.
        if self.client.inspect_image(&tag).await.is_err() {
            return Err("the build failed: no image was made".into());
        }
        self.remove_old_builds(&repo, &tag).await;
        Ok(tag)
    }

    /// Removes the script's other built images: only the current one is kept.
    async fn remove_old_builds(&self, repo: &str, keep: &str) {
        let images = self
            .client
            .list_images(Some(ListImagesOptions {
                filters: Some(HashMap::from([("reference".into(), vec![repo.into()])])),
                ..Default::default()
            }))
            .await;
        let images = match images {
            Ok(images) => images,
            Err(err) => return tracing::warn!(%err, repo, "couldn't list old builds"),
        };
        let prefix = format!("{repo}:");
        for tag in images.into_iter().flat_map(|image| image.repo_tags) {
            if tag.starts_with(&prefix) && tag != keep {
                // A 409 means a running container still uses it; it goes next time.
                if let Err(err) = self
                    .client
                    .remove_image(&tag, None::<RemoveImageOptions>, None)
                    .await
                {
                    tracing::debug!(%err, tag, "couldn't remove an old build");
                }
            }
        }
    }

    /// Creates the run's container. With `merge`, its command runs under [`MERGE_SHELL`] with
    /// stderr into stdout.
    async fn create(&self, launch: &Launch, merge: bool) -> Result<String, BollardError> {
        // The command is the whole command line, whatever the image's entrypoint is.
        let (entrypoint, cmd) = if merge {
            let mut cmd = vec!["-c".to_owned(), MERGE_SCRIPT.into(), "sh".into()];
            cmd.extend(launch.command.iter().cloned());
            (MERGE_SHELL.to_owned(), cmd)
        } else {
            let (program, args) = launch.command.split_first().expect("a command isn't empty");
            (program.clone(), args.to_vec())
        };
        let body = ContainerCreateBody {
            image: Some(launch.image.clone()),
            entrypoint: Some(vec![entrypoint]),
            cmd: Some(cmd),
            env: Some(launch.env.clone()),
            working_dir: Some(launch.workdir.clone()),
            user: Some(RUN_USER.into()),
            attach_stdin: Some(true),
            attach_stdout: Some(true),
            attach_stderr: Some(true),
            open_stdin: Some(true),
            stdin_once: Some(true),
            tty: Some(false),
            labels: Some(HashMap::from([
                (OWNER_LABEL.into(), self.owner.clone()),
                (RUN_LABEL.into(), launch.run_id.to_string()),
                (SCRIPT_LABEL.into(), launch.script.clone()),
            ])),
            host_config: Some(HostConfig {
                mounts: Some(vec![self.shared.clone()]),
                network_mode: self.networks.first().cloned(),
                memory: Some(MEMORY),
                memory_swap: Some(MEMORY),
                nano_cpus: Some(NANO_CPUS),
                pids_limit: Some(PIDS),
                init: Some(true),
                security_opt: Some(vec!["no-new-privileges".into()]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let id = self.client.create_container(None, body).await?.id;
        for network in self.networks.iter().skip(1) {
            let request = NetworkConnectRequest {
                container: id.clone(),
                endpoint_config: None,
            };
            if let Err(err) = self.client.connect_network(network, request).await {
                self.remove(&id).await;
                return Err(err);
            }
        }
        Ok(id)
    }

    /// Creates the run's container with stderr merged into stdout when the image has a shell
    /// for it, without otherwise (e.g. a distroless image), saying so in the output.
    async fn create_merged(
        &self,
        launch: &Launch,
        output: &Output,
    ) -> Result<String, BollardError> {
        let id = self.create(launch, true).await?;
        let shell = self
            .client
            .get_container_archive_info(
                &id,
                Some(ContainerArchiveInfoOptions {
                    path: MERGE_SHELL.into(),
                }),
            )
            .await;
        if shell.is_ok() {
            return Ok(id);
        }
        self.remove(&id).await;
        output.line(&format!(
            "The image has no {MERGE_SHELL}: stdout and stderr may come out of order."
        ));
        self.create(launch, false).await
    }

    /// Attaches to the created container, starts it, feeds it stdin and copies its output until
    /// it exits; answers its exit code.
    async fn attach_and_wait(
        &self,
        id: &str,
        stdin: Vec<u8>,
        output: &Output,
    ) -> Result<i64, String> {
        let attached = self
            .client
            .attach_container(
                id,
                Some(AttachContainerOptions {
                    stream: true,
                    stdin: true,
                    stdout: true,
                    stderr: true,
                    logs: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|err| format!("couldn't attach to the container: {}", docker_message(&err)))?;
        self.client
            .start_container(id, None)
            .await
            .map_err(|err| format!("couldn't start the container: {}", docker_message(&err)))?;

        let mut input = attached.input;
        // A script that doesn't read stdin may exit before it's written: that's fine.
        let feed = async move {
            let _ = input.write_all(&stdin).await;
            let _ = input.shutdown().await;
        };
        let mut stream = attached.output;
        let copy = async {
            while let Some(chunk) = stream.next().await {
                match chunk {
                    Ok(chunk) => output.write(&chunk.into_bytes()),
                    Err(err) => {
                        tracing::warn!(%err, id, "a run's output stream broke");
                        break;
                    }
                }
            }
        };
        tokio::join!(feed, copy);

        let mut wait = self.client.wait_container(id, None);
        match wait.next().await {
            Some(Ok(response)) => Ok(response.status_code),
            Some(Err(BollardError::DockerContainerWaitError { code, .. })) => Ok(code),
            Some(Err(err)) => Err(format!(
                "couldn't wait for the container: {}",
                docker_message(&err)
            )),
            None => Err("couldn't wait for the container".into()),
        }
    }

    async fn kill(&self, id: &str) {
        let options = KillContainerOptions {
            signal: "SIGKILL".into(),
        };
        if let Err(err) = self.client.kill_container(id, Some(options)).await {
            tracing::debug!(%err, id, "couldn't kill a run's container");
        }
    }

    async fn remove(&self, id: &str) {
        let options = RemoveContainerOptions {
            force: true,
            v: true,
            ..Default::default()
        };
        if let Err(err) = self.client.remove_container(id, Some(options)).await {
            tracing::warn!(%err, id, "couldn't remove a run's container");
        }
    }
}

impl Engine for Docker {
    fn prepare<'a>(
        &'a self,
        script: &'a Script,
        output: &'a Output,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            match &script.image {
                Image::Pull(image) => {
                    let lock = self.preparing(format!("pull {}", with_tag(image)));
                    let _making = lock.lock().await;
                    self.pull(image, output).await
                }
                Image::Build(dockerfile) => {
                    let lock = self.preparing(format!("build {}", script.name));
                    let _making = lock.lock().await;
                    self.build(script, dockerfile, output).await
                }
            }
        })
    }

    fn run<'a>(
        &'a self,
        launch: Launch,
        output: &'a Output,
        stop: BoxFuture<'a, ()>,
    ) -> BoxFuture<'a, Result<i64, String>> {
        Box::pin(async move {
            let id = self.create_merged(&launch, output).await.map_err(|err| {
                format!("couldn't create the container: {}", docker_message(&err))
            })?;
            let finished = self.attach_and_wait(&id, launch.stdin, output);
            tokio::pin!(finished);
            let result = tokio::select! {
                result = &mut finished => result,
                () = stop => {
                    self.kill(&id).await;
                    // Killed, it ends at once; the rest of its output is still read.
                    tokio::time::timeout(Duration::from_secs(10), &mut finished)
                        .await
                        .unwrap_or(Ok(137))
                }
            };
            self.remove(&id).await;
            result
        })
    }

    fn clean_up(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let filters = HashMap::from([(
                "label".into(),
                vec![format!("{OWNER_LABEL}={}", self.owner)],
            )]);
            let containers = self
                .client
                .list_containers(Some(ListContainersOptions {
                    all: true,
                    filters: Some(filters),
                    ..Default::default()
                }))
                .await;
            match containers {
                Ok(containers) => {
                    for id in containers.into_iter().filter_map(|container| container.id) {
                        tracing::info!(id, "removing a run's container left from before");
                        self.remove(&id).await;
                    }
                }
                Err(err) => tracing::warn!(%err, "couldn't list leftover run containers"),
            }
        })
    }
}

/// Docker's message for an error, without bollard's wrapping.
fn docker_message(err: &BollardError) -> String {
    match err {
        BollardError::DockerResponseServerError { message, .. } => message.clone(),
        err => err.to_string(),
    }
}

/// `image` with `:latest` when it names no tag or digest: pulling without a tag would pull every
/// tag.
fn with_tag(image: &str) -> String {
    let last = image.rsplit('/').next().unwrap_or(image);
    if last.contains(':') || image.contains('@') {
        image.into()
    } else {
        format!("{image}:latest")
    }
}

/// The folder as a tar, the same bytes for the same files: entries in name order, without times
/// or owners. Symlinks stay links, so nothing outside the folder gets in.
fn context_tar(dir: &Path) -> io::Result<Vec<u8>> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut size = 0;
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let mut entries: Vec<_> =
            std::fs::read_dir(dir.join(&relative))?.collect::<io::Result<_>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        // Subfolders are visited after this folder's files, in name order.
        let mut subdirs = Vec::new();
        for entry in entries {
            let path = relative.join(entry.file_name());
            let meta = entry.path().symlink_metadata()?;
            let mut header = tar::Header::new_gnu();
            header.set_mtime(0);
            header.set_uid(0);
            header.set_gid(0);
            if meta.is_symlink() {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_mode(0o777);
                header.set_size(0);
                builder.append_link(&mut header, &path, std::fs::read_link(entry.path())?)?;
            } else if meta.is_dir() {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_mode(0o755);
                header.set_size(0);
                builder.append_data(&mut header, &path, io::empty())?;
                subdirs.push(path);
            } else if meta.is_file() {
                size += meta.len();
                if size > MAX_CONTEXT {
                    return Err(io::Error::other(format!(
                        "the folder is over {} MB",
                        MAX_CONTEXT / 1024 / 1024
                    )));
                }
                use std::os::unix::fs::PermissionsExt;
                let executable = meta.permissions().mode() & 0o111 != 0;
                header.set_entry_type(tar::EntryType::Regular);
                header.set_mode(if executable { 0o755 } else { 0o644 });
                header.set_size(meta.len());
                builder.append_data(&mut header, &path, std::fs::File::open(entry.path())?)?;
            }
        }
        pending.extend(subdirs.into_iter().rev());
    }
    builder.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_get_a_tag() {
        assert_eq!(with_tag("alpine"), "alpine:latest");
        assert_eq!(with_tag("python:3.12-slim"), "python:3.12-slim");
        assert_eq!(
            with_tag("registry:5000/team/app"),
            "registry:5000/team/app:latest"
        );
        assert_eq!(with_tag("registry:5000/app:1"), "registry:5000/app:1");
        assert_eq!(with_tag("alpine@sha256:abc"), "alpine@sha256:abc");
    }

    #[test]
    fn the_context_depends_on_the_files_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Dockerfile"), "FROM alpine\n").unwrap();
        std::fs::create_dir(dir.path().join("lib")).unwrap();
        std::fs::write(dir.path().join("lib/a.py"), "print(1)\n").unwrap();
        let first = context_tar(dir.path()).unwrap();

        // Touching a file changes nothing; changing one does.
        std::fs::write(dir.path().join("lib/a.py"), "print(1)\n").unwrap();
        assert_eq!(context_tar(dir.path()).unwrap(), first);
        std::fs::write(dir.path().join("Dockerfile"), "FROM alpine:3\n").unwrap();
        assert_ne!(context_tar(dir.path()).unwrap(), first);

        let mut archive = tar::Archive::new(first.as_slice());
        let names: Vec<_> = archive
            .entries()
            .unwrap()
            .map(|entry| entry.unwrap().path().unwrap().display().to_string())
            .collect();
        assert_eq!(names, ["Dockerfile", "lib", "lib/a.py"]);
    }
}
