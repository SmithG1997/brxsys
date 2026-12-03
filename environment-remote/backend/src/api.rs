//! The pages' API (under `/api`, for signed-in users): adding a machine (looking at its host key,
//! then checking everything and saving it), its page (status, host key warnings, removing it),
//! and its terminal. Credentials go in, never out: no answer has them.

use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::Response,
    routing::{get, post, put},
};
use brxsys_environment_provider_api::valid_name;
use bytes::Bytes;
use russh::ChannelMsg;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AppState,
    error::ApiError,
    machines::{self, Health, Machine},
    ssh::{self, FORWARD_PORT, Target},
    store::{self, Credentials},
    user::User,
    vault::Listed,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/scan", post(scan))
        .route("/vault", get(vault))
        .route("/machines", post(create))
        .route("/machines/{name}", get(show).delete(remove))
        .route("/machines/{name}/host-key", put(accept_host_key))
        .route("/machines/{name}/terminal", get(terminal))
}

/// A host key as the pages show it.
#[derive(Serialize)]
struct HostKey {
    /// e.g. `ssh-ed25519`.
    algorithm: String,
    /// `SHA256:...`
    fingerprint: String,
    /// OpenSSH's format, to accept it by.
    key: String,
}

impl HostKey {
    fn of(key: &russh::keys::PublicKey) -> Self {
        Self {
            algorithm: key.algorithm().to_string(),
            fingerprint: ssh::fingerprint(key),
            key: ssh::openssh(key),
        }
    }

    fn parse(key: &str) -> Option<Self> {
        ssh::parse_key(key).ok().map(|key| Self::of(&key))
    }
}

#[derive(Deserialize)]
struct ScanRequest {
    host: String,
    #[serde(default = "default_port")]
    port: u16,
}

fn default_port() -> u16 {
    22
}

fn checked_host(host: &str) -> Result<String, ApiError> {
    let host = host.trim();
    if host.is_empty()
        || host.len() > 253
        || host.starts_with('-')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:_[]".contains(c))
    {
        return Err(ApiError::BadRequest(
            "the host must be a name or an IP address".into(),
        ));
    }
    Ok(host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned())
}

fn checked_port(port: u16) -> Result<u16, ApiError> {
    if port == 0 {
        return Err(ApiError::BadRequest("the port must be 1 to 65535".into()));
    }
    Ok(port)
}

/// The host key the machine shows, for the user to accept before anything else.
async fn scan(_user: User, Json(req): Json<ScanRequest>) -> Result<Json<HostKey>, ApiError> {
    let target = Target {
        host: checked_host(&req.host)?,
        port: checked_port(req.port)?,
        username: String::new(),
    };
    let key = ssh::scan(&target).await.map_err(ApiError::Conflict)?;
    Ok(Json(HostKey::of(&key)))
}

#[derive(Serialize)]
struct VaultView {
    /// The vault package, when it's installed.
    package: Option<String>,
    /// Its shared entries, which this package can read.
    entries: Vec<Listed>,
    /// Why they couldn't be listed, when the vault is there but that failed.
    error: Option<String>,
}

/// Whether the vault is installed, and the entries the credentials can be taken from.
async fn vault(_user: User, State(state): State<AppState>) -> Json<VaultView> {
    Json(match state.vault.entries().await {
        Ok(Some((package, entries))) => VaultView {
            package: Some(package),
            entries,
            error: None,
        },
        Ok(None) => VaultView {
            package: None,
            entries: Vec::new(),
            error: None,
        },
        Err(err) => VaultView {
            package: state.vault.package().await,
            entries: Vec::new(),
            error: Some(err),
        },
    })
}

#[derive(Deserialize)]
struct CreateRequest {
    name: String,
    host: String,
    #[serde(default = "default_port")]
    port: u16,
    username: String,
    /// The key the user accepted, as `scan` answered it.
    host_key: String,
    credentials: Credentials,
}

/// Adds a machine: checks the name, connects with the accepted host key and runs every check a
/// connection must pass (see `machines`); only then is it saved. It's connected from then on.
async fn create(
    _user: User,
    State(state): State<AppState>,
    Json(req): Json<CreateRequest>,
) -> Result<(StatusCode, Json<MachineView>), ApiError> {
    let name = req.name.trim().to_owned();
    if !valid_name(&name) {
        return Err(ApiError::BadRequest(
            "the name must be at most 63 lowercase letters, digits and dashes, starting with a \
             letter and not ending with a dash"
                .into(),
        ));
    }
    let username = req.username.trim().to_owned();
    if username.is_empty()
        || username.len() > 64
        || username
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(ApiError::BadRequest("give the user to sign in as".into()));
    }
    let target = Target {
        host: checked_host(&req.host)?,
        port: checked_port(req.port)?,
        username,
    };
    let host_key = ssh::parse_key(&req.host_key).map_err(ApiError::BadRequest)?;
    match &req.credentials {
        Credentials::Password { password } if password.is_empty() => {
            return Err(ApiError::BadRequest("give the password".into()));
        }
        Credentials::Key { private_key, .. } if private_key.trim().is_empty() => {
            return Err(ApiError::BadRequest("give the private key".into()));
        }
        Credentials::Vault { entry } if entry.trim().is_empty() => {
            return Err(ApiError::BadRequest("pick the vault entry".into()));
        }
        _ => {}
    }
    // Held until it's added or refused: a second add of the same name or machine meanwhile is
    // refused for that, rather than failing on the first one's forward.
    let _adding = state
        .machines
        .reserve(&name, &target)
        .map_err(ApiError::Conflict)?;
    if state.machines.get(&name).is_some()
        || state
            .store
            .find(&name)
            .await
            .map_err(ApiError::Unavailable)?
            .is_some()
    {
        return Err(ApiError::Conflict(format!(
            "there's a machine called {name} already"
        )));
    }
    // BRX_URL's port is the same on every machine: the same machine added twice would have two
    // connections wanting it.
    let twice = state.machines.list().into_iter().find_map(|machine| {
        let record = machine.record.lock().unwrap();
        (record.host.eq_ignore_ascii_case(&target.host) && record.port == target.port)
            .then(|| record.name.clone())
    });
    if let Some(other) = twice {
        return Err(ApiError::Conflict(format!(
            "{target} is added already, as {other}: a machine can be added once"
        )));
    }
    if let Some(taken) = state.core.name_taken(&name).await {
        return Err(ApiError::Conflict(taken));
    }

    let secret = state
        .machines
        .secret(req.credentials.clone())
        .await
        .map_err(ApiError::Conflict)?;
    let id = uuid::Uuid::new_v4().to_string();
    let established = state
        .machines
        .establish(&id, &target, &host_key, secret)
        .await
        .map_err(|err| ApiError::Conflict(format!("{name} can't be added: {err}")))?;
    let record = store::Machine {
        id,
        name: name.clone(),
        host: target.host.clone(),
        port: target.port,
        username: target.username.clone(),
        host_key: ssh::openssh(&host_key),
        auth: req.credentials.method().to_owned(),
        vault_entry: match &req.credentials {
            Credentials::Vault { entry } => Some(entry.clone()),
            _ => None,
        },
        created_at: String::new(),
    };
    let saved = state.store.insert(&record, &req.credentials).await;
    let record = match saved {
        Ok(Some(())) => state
            .store
            .find(&name)
            .await
            .ok()
            .flatten()
            .unwrap_or(record),
        Ok(None) | Err(_) => {
            established.disconnect().await;
            return Err(match saved {
                Err(err) => ApiError::Unavailable(err),
                _ => ApiError::Conflict(format!("there's a machine called {name} already")),
            });
        }
    };
    tracing::info!(name, host = target.host, "added a machine");
    state.machines.add(record, Some(established));
    let machine = state.machines.get(&name).ok_or(ApiError::NotFound)?;
    Ok((StatusCode::CREATED, Json(view(&machine))))
}

/// A machine as its page shows it.
#[derive(Serialize)]
struct MachineView {
    name: String,
    host: String,
    port: u16,
    username: String,
    /// `password`, `key` or `vault`.
    auth: String,
    vault_entry: Option<String>,
    /// `connecting`, `ready`, `unavailable` or `host_key_changed`.
    status: &'static str,
    reason: Option<String>,
    host_key: Option<HostKey>,
    /// The key it shows now, when that isn't the accepted one.
    presented_key: Option<HostKey>,
    os: Option<String>,
    root: Option<bool>,
    env_file: Option<String>,
    brx_url: String,
    connections: usize,
    channels: usize,
    created_at: String,
}

fn view(machine: &Machine) -> MachineView {
    let record = machine.record.lock().unwrap().clone();
    let info = machine.info();
    let (connections, channels) = machine.usage();
    let (status, reason, presented) = match machine.health() {
        Health::Connecting => ("connecting", None, None),
        Health::Ready => ("ready", None, None),
        Health::Unavailable(why) => ("unavailable", Some(why), None),
        Health::HostKeyChanged { presented } => {
            ("host_key_changed", None, Some(HostKey::of(&presented)))
        }
    };
    MachineView {
        name: record.name,
        host: record.host,
        port: record.port,
        username: record.username,
        auth: record.auth,
        vault_entry: record.vault_entry,
        status,
        reason,
        host_key: HostKey::parse(&record.host_key),
        presented_key: presented,
        os: info.as_ref().and_then(|info| info.os.clone()),
        root: info.as_ref().map(|info| info.root),
        env_file: info.as_ref().map(machines::Info::env_file),
        brx_url: format!("http://127.0.0.1:{FORWARD_PORT}"),
        connections,
        channels,
        created_at: record.created_at,
    }
}

fn find(state: &AppState, name: &str) -> Result<std::sync::Arc<Machine>, ApiError> {
    valid_name(name)
        .then(|| state.machines.get(name))
        .flatten()
        .ok_or(ApiError::NotFound)
}

async fn show(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<MachineView>, ApiError> {
    Ok(Json(view(&*find(&state, &name)?)))
}

/// Forgets the machine: its shells and connections close, and its env file (with this package's
/// key) is deleted from it, connecting once for that if it isn't connected (see
/// `Machines::remove`). The machine itself stays as it is.
async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    let machine = find(&state, &name)?;
    let id = machine.record.lock().unwrap().id.clone();
    let credentials = state.store.credentials(&id).await.ok();
    state
        .store
        .delete(&id)
        .await
        .map_err(ApiError::Unavailable)?;
    state.shells.forget(&name).await;
    let cleaned = state.machines.remove(&name, credentials).await;
    tracing::info!(name, cleaned, "removed a machine");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct AcceptRequest {
    /// The fingerprint of the key the page showed: the key is taken only if it's still the one
    /// the machine shows.
    fingerprint: String,
}

/// Accepts the key the machine shows now as its host key, and reconnects with it.
async fn accept_host_key(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<AcceptRequest>,
) -> Result<Json<MachineView>, ApiError> {
    let machine = find(&state, &name)?;
    let Health::HostKeyChanged { presented } = machine.health() else {
        return Err(ApiError::Conflict(
            "its host key didn't change: there's nothing to accept".into(),
        ));
    };
    if ssh::fingerprint(&presented) != req.fingerprint.trim() {
        return Err(ApiError::Conflict(
            "the machine shows yet another key now: look at it again before accepting it".into(),
        ));
    }
    let key = ssh::openssh(&presented);
    let id = machine.record.lock().unwrap().id.clone();
    state
        .store
        .set_host_key(&id, &key)
        .await
        .map_err(ApiError::Unavailable)?;
    machine.accept_host_key(&key);
    tracing::info!(
        name,
        fingerprint = req.fingerprint,
        "accepted a new host key"
    );
    Ok(Json(view(&machine)))
}

#[derive(Deserialize)]
struct TerminalSize {
    cols: u16,
    rows: u16,
}

/// What the page sends besides keystrokes (binary messages), as text messages.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum TerminalControl {
    Resize { cols: u16, rows: u16 },
}

/// A root login shell on the machine, as a websocket: binary messages are the terminal's input
/// and output, text messages control it (`{"type": "resize", "cols", "rows"}`). When the shell
/// can't start, e.g. while the machine is unavailable, it gets `{"type": "error", "message"}`
/// before closing.
async fn terminal(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(size): Query<TerminalSize>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let machine = find(&state, &name)?;
    Ok(upgrade.on_upgrade(move |mut socket| async move {
        if let Err(error) = run_terminal(&machine, size, &mut socket).await {
            tracing::info!(name, error, "terminal ended");
            let message = json!({ "type": "error", "message": error }).to_string();
            let _ = socket.send(Message::Text(message.into())).await;
        }
        let _ = socket.send(Message::Close(None)).await;
    }))
}

async fn run_terminal(
    machine: &Machine,
    size: TerminalSize,
    socket: &mut WebSocket,
) -> Result<(), String> {
    let command = machine.shell_command(true)?;
    let (mut channel, _lease) = machine.channel().await?;
    channel
        .request_pty(
            true,
            "xterm-256color",
            u32::from(size.cols),
            u32::from(size.rows),
            0,
            0,
            &[],
        )
        .await
        .map_err(|err| err.to_string())?;
    ssh::confirmed(&mut channel, "a terminal").await?;
    channel
        .exec(true, command)
        .await
        .map_err(|err| err.to_string())?;
    ssh::confirmed(&mut channel, "a shell").await?;
    let (mut output, input) = channel.split();
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Binary(bytes))) => {
                    if input.data_bytes(bytes).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Text(text))) => {
                    if let Ok(TerminalControl::Resize { cols, rows }) = serde_json::from_str(&text) {
                        let _ = input.window_change(u32::from(cols), u32::from(rows), 0, 0).await;
                    }
                }
                // The page went away: closing the channel hangs the shell up.
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            message = output.wait() => match message {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    if socket.send(Message::Binary(Bytes::copy_from_slice(&data))).await.is_err() {
                        break;
                    }
                }
                Some(ChannelMsg::Close) | None => break,
                Some(_) => {}
            },
        }
    }
    let _ = input.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_names_or_addresses() {
        assert_eq!(checked_host(" box.lan ").unwrap(), "box.lan");
        assert_eq!(checked_host("[fd00::5]").unwrap(), "fd00::5");
        assert!(checked_host("").is_err());
        assert!(checked_host("-oProxyCommand=x").is_err());
        assert!(checked_host("a b").is_err());
        assert!(checked_port(0).is_err());
    }
}
