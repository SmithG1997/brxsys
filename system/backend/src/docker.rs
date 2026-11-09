//! Docker access: the package network and the system's own container.

use std::{collections::HashMap, fmt};

use bollard::{
    errors::Error as BollardError,
    models::{EndpointSettings, NetworkConnectRequest, NetworkCreateRequest},
};
use sqlx::SqlitePool;

use crate::settings;

/// Settings key holding the package network's name.
const NETWORK_SETTING: &str = "docker_network";
/// Label marking Docker objects created by the system.
const MANAGED_LABEL: &str = "brxsys.managed";
/// Packages reach the system on the package network by this name.
pub const SYSTEM_ALIAS: &str = "brxsys-system";

#[derive(Debug)]
pub enum Error {
    Docker(BollardError),
    Db(sqlx::Error),
    InvalidSetting(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Docker(err) => write!(f, "docker: {err}"),
            Self::Db(err) => write!(f, "database: {err}"),
            Self::InvalidSetting(key) => write!(f, "setting {key} is not valid UTF-8"),
        }
    }
}

impl std::error::Error for Error {}

impl From<BollardError> for Error {
    fn from(err: BollardError) -> Self {
        Self::Docker(err)
    }
}

impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        Self::Db(err)
    }
}

#[derive(Clone)]
pub struct Docker {
    client: bollard::Docker,
    network: String,
    container_id: Option<String>,
}

impl Docker {
    /// Connects to the Docker daemon, makes sure the package network exists and joins it.
    pub async fn init(db: &SqlitePool) -> Result<Self, Error> {
        let client = bollard::Docker::connect_with_local_defaults()?;
        client.ping().await?;

        let network = network_name(db).await?;
        ensure_network(&client, &network).await?;

        let container_id = own_container_id().await;
        match &container_id {
            Some(id) => join_network(&client, &network, id).await?,
            None => tracing::warn!(
                %network,
                "not running in a Docker container; packages won't be able to reach the system"
            ),
        }
        tracing::info!(%network, container = ?container_id, "docker ready");

        Ok(Self {
            client,
            network,
            container_id,
        })
    }
}

#[expect(dead_code, reason = "used by the package manager, not written yet")]
impl Docker {
    pub fn client(&self) -> &bollard::Docker {
        &self.client
    }

    /// The network package containers are attached to.
    pub fn network(&self) -> &str {
        &self.network
    }

    /// The system's own container, when it runs in one.
    pub fn container_id(&self) -> Option<&str> {
        self.container_id.as_deref()
    }
}

/// The stored network name. The first start picks a random one, so several systems can share a host.
async fn network_name(db: &SqlitePool) -> Result<String, Error> {
    let name = settings::get_or_init(db, NETWORK_SETTING, || {
        let mut suffix = [0u8; 4];
        getrandom::fill(&mut suffix).expect("failed to read OS randomness");
        let hex: String = suffix.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("brxsys-{hex}").into_bytes()
    })
    .await?;
    String::from_utf8(name).map_err(|_| Error::InvalidSetting(NETWORK_SETTING))
}

fn status_code(err: &BollardError) -> Option<u16> {
    match err {
        BollardError::DockerResponseServerError { status_code, .. } => Some(*status_code),
        _ => None,
    }
}

/// Creates the network unless it exists. It may have been removed by hand, so this runs on every start.
async fn ensure_network(client: &bollard::Docker, name: &str) -> Result<(), Error> {
    match client.inspect_network(name, None).await {
        Ok(_) => return Ok(()),
        Err(err) if status_code(&err) == Some(404) => {}
        Err(err) => return Err(err.into()),
    }

    let request = NetworkCreateRequest {
        name: name.to_owned(),
        driver: Some("bridge".into()),
        labels: Some(HashMap::from([(MANAGED_LABEL.into(), "true".into())])),
        ..Default::default()
    };
    match client.create_network(request).await {
        Ok(_) => {
            tracing::info!(network = name, "created docker network");
            Ok(())
        }
        // Someone else created it between the inspect and the create.
        Err(err) if status_code(&err) == Some(409) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

async fn join_network(
    client: &bollard::Docker,
    network: &str,
    container_id: &str,
) -> Result<(), Error> {
    let container = client.inspect_container(container_id, None).await?;
    let joined = container
        .network_settings
        .and_then(|settings| settings.networks)
        .is_some_and(|networks| networks.contains_key(network));
    if joined {
        return Ok(());
    }

    let request = NetworkConnectRequest {
        container: container_id.to_owned(),
        endpoint_config: Some(EndpointSettings {
            aliases: Some(vec![SYSTEM_ALIAS.into()]),
            ..Default::default()
        }),
    };
    client.connect_network(network, request).await?;
    tracing::info!(network, "joined docker network");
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
