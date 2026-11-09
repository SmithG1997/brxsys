//! Docker access: the package network and the system's own container.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use bollard::{
    errors::Error as BollardError,
    models::{
        ContainerInspectResponse, EndpointSettings, NetworkConnectRequest, NetworkCreateRequest,
    },
    query_parameters::ListNetworksOptions,
};

/// Label holding the id of the system that created a Docker object.
pub const SYSTEM_LABEL: &str = "brxsys.system";
/// Packages reach the system on the package network by this name.
pub const SYSTEM_ALIAS: &str = "brxsys-system";

#[derive(Clone)]
pub struct Docker {
    client: bollard::Docker,
    system_id: String,
    network: String,
    network_id: String,
    host_data_dir: Option<PathBuf>,
}

impl Docker {
    /// Connects to the Docker daemon, makes sure the package network exists and joins it.
    /// `data_dir` is the system's data dir; its host path is looked up for mounting package data.
    pub async fn init(data_dir: &Path, system_id: String) -> Result<Self, BollardError> {
        let client = bollard::Docker::connect_with_local_defaults()?;
        client.ping().await?;

        let (network, network_id) = ensure_network(&client, &system_id).await?;

        let container = match own_container_id().await {
            Some(id) => Some(client.inspect_container(&id, None).await?),
            None => {
                tracing::warn!(
                    %network,
                    "not running in a Docker container; packages won't be able to reach the system"
                );
                None
            }
        };
        if let Some(container) = &container {
            join_network(&client, &network_id, container).await?;
        }

        let host_data_dir = std::env::var_os("HOST_DATA_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                container
                    .as_ref()
                    .and_then(|container| mount_source(container, data_dir))
            });
        match &host_data_dir {
            Some(dir) => tracing::info!(%network, host_data_dir = %dir.display(), "docker ready"),
            None => tracing::warn!(
                %network,
                data_dir = %data_dir.display(),
                "data dir is not a bind mount and HOST_DATA_DIR is not set; packages can't be installed"
            ),
        }

        Ok(Self {
            client,
            system_id,
            network,
            network_id,
            host_data_dir,
        })
    }

    pub fn client(&self) -> &bollard::Docker {
        &self.client
    }

    /// Value of the `brxsys.system` label on the Docker objects this system owns.
    pub fn system_id(&self) -> &str {
        &self.system_id
    }

    /// The network package containers are attached to.
    pub fn network(&self) -> &str {
        &self.network
    }

    /// The network's id. Attachments are checked by id: a network removed and recreated under the
    /// same name gets a new one.
    pub fn network_id(&self) -> &str {
        &self.network_id
    }

    /// The host path of the system's data dir, for bind-mounting package data dirs into their containers.
    pub fn host_data_dir(&self) -> Option<&Path> {
        self.host_data_dir.as_deref()
    }
}

/// The host path mounted at `destination` in the container.
fn mount_source(container: &ContainerInspectResponse, destination: &Path) -> Option<PathBuf> {
    container
        .mounts
        .as_ref()?
        .iter()
        .find(|mount| mount.destination.as_deref().map(Path::new) == Some(destination))?
        .source
        .as_ref()
        .map(PathBuf::from)
}

/// The HTTP status of a Docker API error, if the daemon answered with one.
pub fn status_code(err: &BollardError) -> Option<u16> {
    match err {
        BollardError::DockerResponseServerError { status_code, .. } => Some(*status_code),
        _ => None,
    }
}

/// Finds the system's network by its `brxsys.system` label, or creates it, and returns its name and
/// id. Nothing about it is stored: the label is what identifies it, the name only matters when
/// creating it. It may have been removed by hand, so this runs on every start.
async fn ensure_network(
    client: &bollard::Docker,
    system_id: &str,
) -> Result<(String, String), BollardError> {
    let mut networks = client
        .list_networks(Some(ListNetworksOptions {
            filters: Some(HashMap::from([(
                "label".into(),
                vec![format!("{SYSTEM_LABEL}={system_id}")],
            )])),
        }))
        .await?;
    if networks.len() > 1 {
        tracing::warn!(
            count = networks.len(),
            "several networks carry this system's label, using the oldest"
        );
    }
    networks.sort_by_key(|network| network.created.clone().map(|created| created.to_string()));
    if let Some(network) = networks.into_iter().next() {
        return Ok((
            network.name.unwrap_or_default(),
            network.id.unwrap_or_default(),
        ));
    }

    let name = format!("brxsys-{}", &system_id[..8.min(system_id.len())]);
    let request = NetworkCreateRequest {
        name: name.clone(),
        driver: Some("bridge".into()),
        labels: Some(HashMap::from([(SYSTEM_LABEL.into(), system_id.into())])),
        ..Default::default()
    };
    let response = client.create_network(request).await?;
    tracing::info!(network = name, "created docker network");
    Ok((name, response.id))
}

/// Connects the system's container to the network unless it is already attached to it (by id).
async fn join_network(
    client: &bollard::Docker,
    network_id: &str,
    container: &ContainerInspectResponse,
) -> Result<(), BollardError> {
    let joined = container
        .network_settings
        .as_ref()
        .and_then(|settings| settings.networks.as_ref())
        .is_some_and(|networks| {
            networks
                .values()
                .any(|endpoint| endpoint.network_id.as_deref() == Some(network_id))
        });
    if joined {
        return Ok(());
    }

    let request = NetworkConnectRequest {
        container: container.id.clone().unwrap_or_default(),
        endpoint_config: Some(EndpointSettings {
            aliases: Some(vec![SYSTEM_ALIAS.into()]),
            ..Default::default()
        }),
    };
    client.connect_network(network_id, request).await?;
    tracing::info!(network_id, "joined docker network");
    Ok(())
}

/// Finds the id of the container this process runs in.
///
/// Docker bind-mounts the container's `hostname`, `hosts` and `resolv.conf` from
/// `/var/lib/docker/containers/<id>/`, so the id shows up in mountinfo. Unlike the hostname, this
/// still works when the container has a custom hostname.
async fn own_container_id() -> Option<String> {
    let mountinfo = tokio::fs::read_to_string("/proc/self/mountinfo")
        .await
        .ok()?;
    mountinfo.split_whitespace().find_map(|field| {
        let rest = &field[field.find("/containers/")? + "/containers/".len()..];
        let id = rest.split('/').next()?;
        (id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| id.to_owned())
    })
}
