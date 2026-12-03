//! SSH to a machine, with russh: connecting with its accepted host key, signing in, running a
//! command on a channel, SFTP on a channel, and relaying the connections the machine forwards to
//! this package (`BRX_URL`) to the system.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use russh::{
    Channel, ChannelMsg, ChannelOpenFailure,
    client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse, Msg},
    keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate},
};
use russh_sftp::client::SftpSession;
use tokio::{net::TcpStream, sync::watch};

/// The port `BRX_URL` listens on, on the loopback of every machine: the machine forwards it over
/// its SSH connection to this package, which relays it to the system. One port everywhere,
/// unusual enough not to collide with anything.
pub const FORWARD_PORT: u16 = 47_811;
/// How long reaching a machine and signing in may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a channel may take to open.
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
/// A connection that doesn't answer keepalives for this long (3 of them) is dropped.
const KEEPALIVE: Duration = Duration::from_secs(10);

/// Where to connect, and as whom.
#[derive(Clone, Debug)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub username: String,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

/// What the package signs in with.
pub enum Secret {
    Password(String),
    Key {
        private_key: String,
        passphrase: Option<String>,
    },
}

#[derive(Debug)]
pub enum ConnectError {
    /// The machine showed another key than the accepted one: it isn't connected to.
    HostKeyChanged {
        presented: Box<PublicKey>,
    },
    Failed(String),
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HostKeyChanged { presented } => write!(
                f,
                "its host key changed (now {}): accept the new key if that's expected",
                fingerprint(presented)
            ),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

/// `SHA256:...`, as `ssh-keygen -l` shows keys.
pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// A key as OpenSSH writes it, e.g. `ssh-ed25519 AAAA...`, without a comment.
pub fn openssh(key: &PublicKey) -> String {
    let mut key = key.clone();
    key.set_comment("");
    key.to_openssh().unwrap_or_default()
}

pub fn parse_key(key: &str) -> Result<PublicKey, String> {
    PublicKey::from_openssh(key.trim()).map_err(|_| "that isn't an SSH public key".to_owned())
}

/// The client's side of a connection: checks the host key, and relays forwarded connections.
struct Client {
    /// The accepted key; none when only looking at what the machine shows (`scan`).
    expected: Option<PublicKey>,
    /// The key the machine showed.
    seen: Arc<Mutex<Option<PublicKey>>>,
    /// The system's `host:port`, for connections the machine forwards; none to refuse them.
    relay: Option<Arc<str>>,
    /// Dropped with the client when the connection ends, which tells `Connection::closed`.
    _alive: watch::Sender<()>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // Certificates aren't trusted: only the key that was accepted.
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        *self.seen.lock().unwrap() = Some(key.clone());
        Ok(self
            .expected
            .as_ref()
            .is_some_and(|expected| expected.key_data() == key.key_data()))
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        let Some(system) = self
            .relay
            .clone()
            .filter(|_| connected_port == u32::from(FORWARD_PORT))
        else {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            match TcpStream::connect(&*system).await {
                Ok(mut upstream) => {
                    let mut stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await;
                }
                Err(err) => {
                    tracing::warn!(system = &*system, %err, "couldn't relay a machine to the system");
                }
            }
        });
        Ok(())
    }
}

/// A signed-in connection to a machine.
pub struct Connection {
    handle: Handle<Client>,
    alive: watch::Receiver<()>,
}

/// Why a channel didn't open.
#[derive(Debug)]
pub enum OpenError {
    /// The machine said no, e.g. `MaxSessions` channels are open on this connection already.
    Refused(String),
    /// The connection is gone, or doesn't answer.
    Gone(String),
}

fn client_config() -> Arc<client::Config> {
    Arc::new(client::Config {
        keepalive_interval: Some(KEEPALIVE),
        keepalive_max: 3,
        inactivity_timeout: None,
        nodelay: true,
        ..Default::default()
    })
}

async fn handshake(
    target: &Target,
    expected: Option<PublicKey>,
    relay: Option<Arc<str>>,
) -> Result<(Handle<Client>, watch::Receiver<()>), ConnectError> {
    let seen = Arc::new(Mutex::new(None));
    let (alive, alive_rx) = watch::channel(());
    let client = Client {
        expected,
        seen: Arc::clone(&seen),
        relay,
        _alive: alive,
    };
    let address = (target.host.as_str(), target.port);
    match client::connect(client_config(), address, client).await {
        Ok(handle) => Ok((handle, alive_rx)),
        Err(russh::Error::UnknownKey) => {
            let presented = seen.lock().unwrap().take();
            match presented {
                Some(presented) => Err(ConnectError::HostKeyChanged {
                    presented: Box::new(presented),
                }),
                None => Err(ConnectError::Failed(
                    "the machine showed a host certificate rather than a key, which isn't \
                     supported"
                        .into(),
                )),
            }
        }
        Err(russh::Error::IO(err)) => Err(ConnectError::Failed(format!(
            "couldn't reach {target}: {err}"
        ))),
        Err(err) => Err(ConnectError::Failed(format!(
            "SSH to {target} failed: {err}"
        ))),
    }
}

/// The host key the machine shows, without signing in.
pub async fn scan(target: &Target) -> Result<PublicKey, String> {
    match tokio::time::timeout(CONNECT_TIMEOUT, handshake(target, None, None)).await {
        Err(_) => Err(format!("{target} didn't answer in time")),
        Ok(Err(ConnectError::HostKeyChanged { presented })) => Ok(*presented),
        Ok(Err(ConnectError::Failed(err))) => Err(err),
        Ok(Ok(_)) => Err("the machine was accepted without a key".into()),
    }
}

/// Connects, checking the host key, and signs in. Connections the machine forwards go to `relay`.
pub async fn connect(
    target: &Target,
    host_key: &PublicKey,
    secret: &Secret,
    relay: Option<Arc<str>>,
) -> Result<Connection, ConnectError> {
    let connecting = async {
        let (mut handle, alive) = handshake(target, Some(host_key.clone()), relay).await?;
        sign_in(&mut handle, &target.username, secret)
            .await
            .map_err(ConnectError::Failed)?;
        Ok(Connection { handle, alive })
    };
    tokio::time::timeout(CONNECT_TIMEOUT, connecting)
        .await
        .unwrap_or_else(|_| {
            Err(ConnectError::Failed(format!(
                "{target} didn't answer in time"
            )))
        })
}

async fn sign_in(handle: &mut Handle<Client>, user: &str, secret: &Secret) -> Result<(), String> {
    let failed = |err: russh::Error| format!("signing in failed: {err}");
    match secret {
        Secret::Password(password) => {
            let result = handle
                .authenticate_password(user, password)
                .await
                .map_err(failed)?;
            if result.success() {
                return Ok(());
            }
            // Servers that ask for the password through PAM take it as keyboard-interactive.
            let AuthResult::Failure {
                remaining_methods, ..
            } = result
            else {
                return Ok(());
            };
            if remaining_methods.contains(&russh::MethodKind::KeyboardInteractive) {
                let mut response = handle
                    .authenticate_keyboard_interactive_start(user, None)
                    .await
                    .map_err(failed)?;
                for _ in 0..4 {
                    match response {
                        KeyboardInteractiveAuthResponse::Success => return Ok(()),
                        KeyboardInteractiveAuthResponse::Failure { .. } => break,
                        KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                            let answers = prompts.iter().map(|_| password.clone()).collect();
                            response = handle
                                .authenticate_keyboard_interactive_respond(answers)
                                .await
                                .map_err(failed)?;
                        }
                    }
                }
            }
            Err(format!("the machine refused the password for {user}"))
        }
        Secret::Key {
            private_key,
            passphrase,
        } => {
            let key = russh::keys::decode_secret_key(private_key, passphrase.as_deref()).map_err(
                |_| match passphrase {
                    Some(_) => "the private key can't be read: is the passphrase right?".to_owned(),
                    None => {
                        "the private key can't be read: it's not an OpenSSH or PEM private key, \
                         or it needs a passphrase"
                            .to_owned()
                    }
                },
            )?;
            let hash = handle
                .best_supported_rsa_hash()
                .await
                .ok()
                .flatten()
                .flatten();
            let result = handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
                .map_err(failed)?;
            if result.success() {
                Ok(())
            } else {
                Err(format!("the machine refused the key for {user}"))
            }
        }
    }
}

impl Connection {
    /// Whether the connection ended.
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed() || self.alive.has_changed().is_err()
    }

    /// Waits until the connection ends.
    pub async fn closed(&self) {
        let mut alive = self.alive.clone();
        while alive.changed().await.is_ok() {}
    }

    pub async fn open(&self) -> Result<Channel<Msg>, OpenError> {
        match tokio::time::timeout(OPEN_TIMEOUT, self.handle.channel_open_session()).await {
            Ok(Ok(channel)) => Ok(channel),
            Ok(Err(russh::Error::ChannelOpenFailure(reason))) => {
                Err(OpenError::Refused(format!("{reason:?}")))
            }
            Ok(Err(err)) => Err(OpenError::Gone(err.to_string())),
            Err(_) => Err(OpenError::Gone("opening a channel took too long".into())),
        }
    }

    /// Asks the machine to forward `127.0.0.1:<FORWARD_PORT>` here.
    pub async fn forward(&self) -> Result<(), String> {
        self.handle
            .tcpip_forward("127.0.0.1", u32::from(FORWARD_PORT))
            .await
            .map(|_| ())
            .map_err(|err| err.to_string())
    }

    pub async fn disconnect(&self) {
        if self.is_closed() {
            return;
        }
        let _ = self
            .handle
            .cancel_tcpip_forward("127.0.0.1", u32::from(FORWARD_PORT))
            .await;
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "", "en")
            .await;
    }
}

/// What a command printed, and how it ended.
#[derive(Debug, Default)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    /// None when it ended without saying (e.g. killed by a signal).
    pub code: Option<u32>,
}

/// Runs a command on the channel, with `stdin` as its input, and waits for it up to `timeout`.
pub async fn run(
    mut channel: Channel<Msg>,
    command: &str,
    stdin: &[u8],
    timeout: Duration,
) -> Result<Output, String> {
    let running = async {
        channel
            .exec(true, command)
            .await
            .map_err(|err| format!("couldn't run a command: {err}"))?;
        if !stdin.is_empty() {
            channel
                .data_bytes(bytes::Bytes::copy_from_slice(stdin))
                .await
                .map_err(|err| format!("couldn't give the command its input: {err}"))?;
        }
        channel
            .eof()
            .await
            .map_err(|err| format!("couldn't give the command its input: {err}"))?;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut code = None;
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, .. } => stderr.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                ChannelMsg::Failure => return Err("the machine refused to run a command".into()),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok(Output {
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
            code,
        })
    };
    tokio::time::timeout(timeout, running)
        .await
        .unwrap_or_else(|_| Err("a command on the machine took too long".into()))
}

/// Waits for the machine's answer to a request made with `want_reply`.
pub async fn confirmed(channel: &mut Channel<Msg>, what: &str) -> Result<(), String> {
    let answer = tokio::time::timeout(OPEN_TIMEOUT, async {
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => return Ok(()),
                Some(ChannelMsg::Failure) => return Err(format!("the machine refused {what}")),
                Some(ChannelMsg::Close) | None => {
                    return Err(format!("the channel closed while starting {what}"));
                }
                Some(_) => {}
            }
        }
    });
    answer
        .await
        .unwrap_or_else(|_| Err(format!("the machine didn't start {what} in time")))
}

/// Starts SFTP on the channel: the server's own (`command` none), or a program speaking it on
/// stdin and stdout (e.g. `sudo -n /usr/lib/openssh/sftp-server`, to work as root).
pub async fn sftp(mut channel: Channel<Msg>, command: Option<&str>) -> Result<SftpSession, String> {
    let started = match command {
        None => channel.request_subsystem(true, "sftp").await,
        Some(command) => channel.exec(true, command).await,
    };
    started.map_err(|err| format!("couldn't start SFTP: {err}"))?;
    confirmed(&mut channel, "SFTP").await?;
    let session = tokio::time::timeout(OPEN_TIMEOUT, SftpSession::new(channel.into_stream()))
        .await
        .map_err(|_| "SFTP didn't start in time".to_owned())?
        .map_err(|err| format!("couldn't start SFTP: {err}"))?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_show_as_addresses() {
        let target = |host: &str| Target {
            host: host.into(),
            port: 2222,
            username: "root".into(),
        };
        assert_eq!(target("10.0.0.5").to_string(), "10.0.0.5:2222");
        assert_eq!(target("fd00::5").to_string(), "[fd00::5]:2222");
    }

    #[test]
    fn keys_read_and_write_as_openssh() {
        let key =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        let parsed = parse_key(&format!("{key} me@there\n")).unwrap();
        assert_eq!(openssh(&parsed), key);
        assert!(fingerprint(&parsed).starts_with("SHA256:"));
        assert!(parse_key("nonsense").is_err());
    }
}
