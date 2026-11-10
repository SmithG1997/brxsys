//! Package storage: each package gets its own data dir, and every package shares one more.
//!
//! Where they live follows the system's own data dir (see [`Storage`]):
//! - bind mount: `<data dir>/pkg/<name>` and `<data dir>/shared` on the host;
//! - volume: a volume per package and a shared volume, found by their labels.
//!
//! Nothing here is deleted with the package, so reinstalling it picks its data up again.

use std::{collections::HashMap, path::Path};

use bollard::{
    models::{Mount, MountType, VolumeCreateRequest},
    query_parameters::ListVolumesOptions,
};

use super::manifest::Manifest;
use crate::{
    docker::{Docker, PACKAGE_LABEL, SYSTEM_LABEL, Storage, TYPE_LABEL},
    error::ApiError,
};

/// Where the shared dir is mounted in every package container.
pub const SHARED_DIR: &str = "/shared";

/// The package's data dir and the shared dir, as container mounts. Creates them if missing.
pub async fn mounts(docker: &Docker, manifest: &Manifest) -> Result<Vec<Mount>, ApiError> {
    Ok(vec![
        data_mount(docker, &manifest.name, &manifest.data_dir).await?,
        mount(docker, Path::new("shared"), "shared", None, SHARED_DIR).await?,
    ])
}

/// The package's data dir mounted at `target`. Creates it if missing.
pub async fn data_mount(docker: &Docker, package: &str, target: &str) -> Result<Mount, ApiError> {
    let dir = Path::new("pkg").join(package);
    mount(docker, &dir, "data", Some(package), target).await
}

/// One storage location: `dir` in the data dir when it's a bind mount, else the volume of `kind`.
async fn mount(
    docker: &Docker,
    dir: &Path,
    kind: &str,
    package: Option<&str>,
    target: &str,
) -> Result<Mount, ApiError> {
    match docker.storage() {
        None => Err(ApiError::internal(
            "packages have no storage: the system's data dir must be a bind mount or a local volume",
        )),
        Some(Storage::Bind { host, local }) => {
            // Created here rather than by Docker, which would create it owned by root.
            tokio::fs::create_dir_all(local.join(dir)).await?;
            Ok(bind(&host.join(dir), target))
        }
        Some(Storage::Volume) => Ok(volume(ensure_volume(docker, kind, package).await?, target)),
    }
}

pub fn bind(source: &Path, target: &str) -> Mount {
    Mount {
        source: Some(source.display().to_string()),
        target: Some(target.into()),
        typ: Some(MountType::BIND),
        ..Default::default()
    }
}

fn volume(name: String, target: &str) -> Mount {
    Mount {
        source: Some(name),
        target: Some(target.into()),
        typ: Some(MountType::VOLUME),
        ..Default::default()
    }
}

/// Finds this system's volume of `kind` (`data` of `package`, or `shared`) by its labels, or
/// creates it, and returns its name. Like the network, the labels identify it, the name only
/// matters when creating it.
async fn ensure_volume(
    docker: &Docker,
    kind: &str,
    package: Option<&str>,
) -> Result<String, ApiError> {
    let mut labels = HashMap::from([
        (SYSTEM_LABEL.to_owned(), docker.system_id().to_owned()),
        (TYPE_LABEL.to_owned(), kind.to_owned()),
    ]);
    if let Some(package) = package {
        labels.insert(PACKAGE_LABEL.into(), package.into());
    }

    let client = docker.client();
    let filters = labels.iter().map(|(key, value)| format!("{key}={value}"));
    let mut volumes = client
        .list_volumes(Some(ListVolumesOptions {
            filters: Some(HashMap::from([("label".into(), filters.collect())])),
        }))
        .await?
        .volumes
        .unwrap_or_default();
    if volumes.len() > 1 {
        tracing::warn!(
            kind,
            package,
            count = volumes.len(),
            "several volumes carry the same labels, using the oldest"
        );
    }
    volumes.sort_by_key(|volume| volume.created_at.clone().map(|created| created.to_string()));
    if let Some(volume) = volumes.into_iter().next() {
        return Ok(volume.name);
    }

    let system_id = docker.system_id();
    let prefix = format!("brxsys-{}", &system_id[..8.min(system_id.len())]);
    let name = match package {
        Some(package) => format!("{prefix}-pkg-{package}"),
        None => format!("{prefix}-{kind}"),
    };
    let volume = client
        .create_volume(VolumeCreateRequest {
            name: Some(name.clone()),
            driver: Some("local".into()),
            labels: Some(labels.clone()),
            ..Default::default()
        })
        .await?;
    // Docker hands back the existing volume when the name is taken, instead of failing.
    let ours = labels
        .iter()
        .all(|(key, value)| volume.labels.get(key) == Some(value));
    if !ours {
        return Err(ApiError::Conflict(format!(
            "a volume named {name} already exists and doesn't belong to this system"
        )));
    }
    tracing::info!(volume = name, "created volume");
    Ok(name)
}
