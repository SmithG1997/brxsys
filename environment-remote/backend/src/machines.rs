//! The machines and their connections. Each machine has one SSH connection that's kept open while
//! it's here (keepalives, and reconnecting with backoff when it drops): it carries the reverse
//! forward of `BRX_URL`. Every shell, command, terminal and file operation is a channel of its own.
//! sshd allows only so many channels per connection (`MaxSessions`, 10 by default): when the
//! machine refuses one, another connection to it is opened, and the channels are spread over this
//! small pool, so the limit never shows to the caller.
//!
//! Before a connection counts as up, it's checked like a new machine is: signed in with the
//! accepted host key, root or passwordless sudo, the forward taken, `BRX_URL` reaching the system
//! from the machine, and only then the env file written. A machine that fails any of these is
//! unavailable, with why, rather than half-working, and one that's refused when it's added is left
//! without this package's key.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use russh::{Channel, client::Msg, keys::PublicKey};
use russh_sftp::client::SftpSession;
use tokio::sync::{Notify, watch};

use crate::{
    ssh::{self, ConnectError, Connection, FORWARD_PORT, OpenError, Secret, Target},
    store::{self, Credentials, Store},
    vault::Vault,
};

/// The most connections to one machine.
const MAX_CONNECTIONS: usize = 16;
/// How long a channel is waited for when the machine refuses more on all of them: the short-lived
/// ones (a command handed to a shell, a file) are done in moments.
const FULL_WAIT: Duration = Duration::from_secs(30);
/// An extra connection without channels is closed after this long.
const SPARE_IDLE: Duration = Duration::from_secs(60);
/// Reconnecting waits this long at first, doubling up to the most.
const FIRST_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// How long the checks run on the machine may take.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(30);
/// Marks the line sourcing the env file in the user's profiles.
const PROFILE_MARK: &str = "# brxsys environment-remote: BRX_URL and BRX_API_KEY";
/// The env file, under the SSH user's home.
const ENV_FILE: &str = ".config/brxsys/env";
/// Which connection holds the forward, under the SSH user's home: the machine's id and the pid of
/// the sshd process that listens.
const FORWARD_FILE: &str = ".config/brxsys/forward";

/// What the machines need from this package: where `BRX_URL` leads and the key it's called with.
pub struct Access {
    /// The system's `host:port`, which forwarded connections are relayed to.
    pub system: Arc<str>,
    pub key: String,
}

/// How a machine is doing.
#[derive(Clone, Debug)]
pub enum Health {
    Connecting,
    Ready,
    /// Not reachable or not working, with why.
    Unavailable(String),
    /// It showed another host key than the accepted one: not connected to until one is accepted.
    HostKeyChanged {
        presented: Box<PublicKey>,
    },
}

/// What the checks found on the machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    /// The SSH user's home.
    pub home: String,
    pub root: bool,
    /// `PRETTY_NAME` from `/etc/os-release`.
    pub os: Option<String>,
    /// The SFTP server to run with sudo, for a user that isn't root.
    pub sftp_server: Option<String>,
}

impl Info {
    pub fn env_file(&self) -> String {
        format!("{}/{ENV_FILE}", self.home.trim_end_matches('/'))
    }

    fn forward_file(&self) -> String {
        format!("{}/{FORWARD_FILE}", self.home.trim_end_matches('/'))
    }

    /// What runs a command as root: nothing for root, sudo for anyone else.
    fn sudo(&self) -> &'static str {
        if self.root { "" } else { "sudo -n -H " }
    }
}

pub struct Machines {
    store: Arc<Store>,
    vault: Arc<Vault>,
    access: Option<Arc<Access>>,
    all: Mutex<HashMap<String, Arc<Machine>>>,
    /// The names and addresses of machines being added now.
    adding: Mutex<HashSet<String>>,
}

/// Holds a name and an address while a machine is being added, so a second add of either waits
/// for nothing and is refused clearly.
pub struct Reservation {
    machines: Arc<Machines>,
    keys: [String; 2],
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut adding = self.machines.adding.lock().unwrap();
        for key in &self.keys {
            adding.remove(key);
        }
    }
}

pub struct Machine {
    pub record: Mutex<store::Machine>,
    state: Mutex<State>,
    pool: Mutex<Vec<Arc<Pooled>>>,
    /// One new connection at a time.
    growing: tokio::sync::Mutex<()>,
    /// Reconnect now (a new host key was accepted).
    wake: Notify,
    stop: watch::Sender<bool>,
}

struct State {
    health: Health,
    info: Option<Info>,
    /// What it signed in with, for more connections while it's up.
    secret: Option<Arc<Secret>>,
}

struct Pooled {
    connection: Connection,
    channels: AtomicUsize,
    /// When it last had no channels.
    idle_since: Mutex<Instant>,
}

/// Every connection to a machine refuses more channels, with why.
struct Full(String);

/// Keeps a channel counted on its connection while it's open.
pub struct Lease(Arc<Pooled>);

impl Drop for Lease {
    fn drop(&mut self) {
        if self.0.channels.fetch_sub(1, Ordering::SeqCst) == 1 {
            *self.0.idle_since.lock().unwrap() = Instant::now();
        }
    }
}

/// An SFTP session (as root) on a channel of its own.
pub struct Sftp {
    pub session: SftpSession,
    _lease: Lease,
}

/// Why setting a connection up failed.
#[derive(Debug)]
pub enum SetupError {
    HostKeyChanged { presented: Box<PublicKey> },
    Failed(String),
}

impl From<ConnectError> for SetupError {
    fn from(err: ConnectError) -> Self {
        match err {
            ConnectError::HostKeyChanged { presented } => Self::HostKeyChanged { presented },
            ConnectError::Failed(message) => Self::Failed(message),
        }
    }
}

impl std::fmt::Display for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HostKeyChanged { presented } => write!(
                f,
                "the machine showed another host key ({}) than the one accepted",
                ssh::fingerprint(presented)
            ),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

/// A connection that passed the checks.
pub struct Established {
    connection: Connection,
    info: Info,
    secret: Secret,
}

impl Established {
    /// Lets go of a connection that won't be used after all.
    pub async fn disconnect(self) {
        self.connection.disconnect().await;
    }
}

impl Machines {
    pub fn new(store: Arc<Store>, vault: Arc<Vault>, access: Option<Access>) -> Arc<Self> {
        Arc::new(Self {
            store,
            vault,
            access: access.map(Arc::new),
            all: Mutex::default(),
            adding: Mutex::default(),
        })
    }

    /// Reserves a name and an address for a machine being added; says which is taken by another
    /// add going on.
    pub fn reserve(self: &Arc<Self>, name: &str, target: &Target) -> Result<Reservation, String> {
        let keys = [
            format!("name {name}"),
            format!(
                "address {}:{}",
                target.host.to_ascii_lowercase(),
                target.port
            ),
        ];
        let mut adding = self.adding.lock().unwrap();
        if adding.contains(&keys[0]) {
            return Err(format!("a machine called {name} is being added already"));
        }
        if adding.contains(&keys[1]) {
            return Err(format!(
                "{target} is being added already: a machine can be added once"
            ));
        }
        adding.extend(keys.iter().cloned());
        Ok(Reservation {
            machines: Arc::clone(self),
            keys,
        })
    }

    /// Starts keeping the stored machines connected.
    pub async fn start(self: &Arc<Self>) -> Result<(), String> {
        for record in self.store.list().await? {
            self.add(record, None);
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<Arc<Machine>> {
        self.all.lock().unwrap().get(name).cloned()
    }

    pub fn list(&self) -> Vec<Arc<Machine>> {
        let mut machines: Vec<_> = self.all.lock().unwrap().values().cloned().collect();
        machines.sort_by_key(|machine| machine.name());
        machines
    }

    /// Keeps the machine connected, starting with `established` if it's connected already.
    pub fn add(self: &Arc<Self>, record: store::Machine, established: Option<Established>) {
        let (stop, _) = watch::channel(false);
        let machine = Arc::new(Machine {
            record: Mutex::new(record.clone()),
            state: Mutex::new(State {
                health: Health::Connecting,
                info: None,
                secret: None,
            }),
            pool: Mutex::default(),
            growing: tokio::sync::Mutex::new(()),
            wake: Notify::new(),
            stop,
        });
        // One that's connected already is ready as soon as it's listed.
        let primary = established.map(|established| machine.install(established));
        self.all
            .lock()
            .unwrap()
            .insert(record.name.clone(), Arc::clone(&machine));
        tokio::spawn(Arc::clone(self).supervise(machine, primary));
    }

    /// Stops keeping it connected, and forgets it. The env file (with this package's key) is
    /// deleted from the machine: on its connection, or, when it isn't connected, on one made for
    /// that with `credentials` (not when its host key changed: that may not be the machine).
    /// Says whether the env file is gone.
    pub async fn remove(&self, name: &str, credentials: Option<Credentials>) -> bool {
        let Some(machine) = self.all.lock().unwrap().remove(name) else {
            return true;
        };
        let cleaned = match machine.health() {
            Health::Ready => match machine.channel().await {
                Ok((channel, _lease)) => forget(channel).await,
                Err(_) => false,
            },
            Health::HostKeyChanged { .. } => false,
            Health::Connecting | Health::Unavailable(_) => match credentials {
                Some(credentials) => self.forget_once(&machine, credentials).await,
                None => false,
            },
        };
        machine.stop.send_replace(true);
        if !cleaned {
            tracing::warn!(
                machine = name,
                "couldn't delete the env file from the machine as it was removed"
            );
        }
        cleaned
    }

    /// Connects once to a machine that isn't connected, to delete the env file from it.
    async fn forget_once(&self, machine: &Machine, credentials: Credentials) -> bool {
        let record = machine.record.lock().unwrap().clone();
        let Ok(host_key) = ssh::parse_key(&record.host_key) else {
            return false;
        };
        let Ok(secret) = self.secret(credentials).await else {
            return false;
        };
        let Ok(connection) = ssh::connect(&target(&record), &host_key, &secret, None).await else {
            return false;
        };
        let cleaned = match connection.open().await {
            Ok(channel) => forget(channel).await,
            Err(_) => false,
        };
        connection.disconnect().await;
        cleaned
    }

    /// The credentials a machine signs in with: stored here, or read from the vault.
    pub async fn secret(&self, credentials: Credentials) -> Result<Secret, String> {
        match credentials {
            Credentials::Password { password } => Ok(Secret::Password(password)),
            Credentials::Key {
                private_key,
                passphrase,
            } => Ok(Secret::Key {
                private_key,
                passphrase,
            }),
            Credentials::Vault { entry } => self.vault.secret(&entry).await,
        }
    }

    /// Connects to a machine and checks everything it needs to work fully: signing in with the
    /// accepted host key, root or passwordless sudo, the env file, the reverse forward, and
    /// `BRX_URL` reaching the system. `id` is the machine's, which marks the forward as its.
    pub async fn establish(
        &self,
        id: &str,
        target: &Target,
        host_key: &PublicKey,
        secret: Secret,
    ) -> Result<Established, SetupError> {
        let Some(access) = self.access.clone() else {
            return Err(SetupError::Failed(
                "this package doesn't know the system's address or its key (BRXSYS_URL, \
                 BRXSYS_TOKEN), so BRX_URL can't work on the machine"
                    .into(),
            ));
        };
        let connection =
            ssh::connect(target, host_key, &secret, Some(Arc::clone(&access.system))).await?;
        match check(&connection, id, target, &access).await {
            Ok(info) => Ok(Established {
                connection,
                info,
                secret,
            }),
            Err(err) => {
                connection.disconnect().await;
                Err(SetupError::Failed(err))
            }
        }
    }

    async fn supervise(self: Arc<Self>, machine: Arc<Machine>, mut first: Option<Arc<Pooled>>) {
        let mut stop = machine.stop.subscribe();
        let mut backoff = FIRST_BACKOFF;
        loop {
            if *stop.borrow() {
                break;
            }
            let primary = match first.take() {
                Some(primary) => Ok(primary),
                None => self
                    .reconnect(&machine)
                    .await
                    .map(|established| machine.install(established)),
            };
            match primary {
                Ok(primary) => {
                    backoff = FIRST_BACKOFF;
                    let ended = machine.run(&primary, &mut stop).await;
                    if *stop.borrow() {
                        break;
                    }
                    tracing::info!(machine = machine.name(), ended, "connection ended");
                    machine.set_health(Health::Unavailable(format!("{ended}; reconnecting")));
                }
                Err(SetupError::HostKeyChanged { presented }) => {
                    tracing::warn!(
                        machine = machine.name(),
                        presented = ssh::fingerprint(&presented),
                        "the host key changed"
                    );
                    machine.set_health(Health::HostKeyChanged { presented });
                }
                Err(SetupError::Failed(err)) => {
                    tracing::info!(machine = machine.name(), err, "couldn't connect");
                    machine.set_health(Health::Unavailable(err));
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(backoff) => {}
                _ = machine.wake.notified() => {}
                _ = stop.changed() => {}
            }
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
        machine.close_all().await;
        tracing::info!(machine = machine.name(), "stopped");
    }

    async fn reconnect(&self, machine: &Machine) -> Result<Established, SetupError> {
        let record = machine.record.lock().unwrap().clone();
        let host_key = ssh::parse_key(&record.host_key).map_err(SetupError::Failed)?;
        let credentials = self
            .store
            .credentials(&record.id)
            .await
            .map_err(SetupError::Failed)?;
        let secret = self.secret(credentials).await.map_err(SetupError::Failed)?;
        self.establish(&record.id, &target(&record), &host_key, secret)
            .await
    }
}

pub fn target(record: &store::Machine) -> Target {
    Target {
        host: record.host.clone(),
        port: record.port,
        username: record.username.clone(),
    }
}

impl Machine {
    pub fn name(&self) -> String {
        self.record.lock().unwrap().name.clone()
    }

    pub fn health(&self) -> Health {
        self.state.lock().unwrap().health.clone()
    }

    pub fn info(&self) -> Option<Info> {
        self.state.lock().unwrap().info.clone()
    }

    /// How many connections it has, and channels on them.
    pub fn usage(&self) -> (usize, usize) {
        let pool = self.pool.lock().unwrap();
        let channels = pool
            .iter()
            .map(|pooled| pooled.channels.load(Ordering::SeqCst))
            .sum();
        (pool.len(), channels)
    }

    fn set_health(&self, health: Health) {
        self.state.lock().unwrap().health = health;
    }

    /// Accepts `key` as its host key, and reconnects with it.
    pub fn accept_host_key(&self, key: &str) {
        self.record.lock().unwrap().host_key = key.to_owned();
        self.set_health(Health::Connecting);
        self.wake.notify_one();
    }

    /// Makes a connection that passed the checks the machine's first: it's ready.
    fn install(&self, established: Established) -> Arc<Pooled> {
        let Established {
            connection,
            info,
            secret,
        } = established;
        let primary = Arc::new(Pooled {
            connection,
            channels: AtomicUsize::new(0),
            idle_since: Mutex::new(Instant::now()),
        });
        *self.pool.lock().unwrap() = vec![Arc::clone(&primary)];
        let mut state = self.state.lock().unwrap();
        state.health = Health::Ready;
        state.info = Some(info);
        state.secret = Some(Arc::new(secret));
        primary
    }

    /// While the connection is up, extra connections that aren't used are closed now and then.
    /// Says why it ended.
    async fn run(&self, primary: &Pooled, stop: &mut watch::Receiver<bool>) -> String {
        tracing::info!(machine = self.name(), "connected");
        let mut tidy = tokio::time::interval(Duration::from_secs(15));
        let ended = loop {
            tokio::select! {
                () = primary.connection.closed() => break "the connection to the machine dropped",
                _ = stop.changed() => break "it was removed",
                () = self.wake.notified() => break "a new host key was accepted",
                _ = tidy.tick() => self.tidy().await,
            }
        };
        self.state.lock().unwrap().secret = None;
        self.close_all().await;
        ended.to_owned()
    }

    /// Closes extra connections that are gone, or had no channels for a while.
    async fn tidy(&self) {
        let closing: Vec<Arc<Pooled>> = {
            let mut pool = self.pool.lock().unwrap();
            let (keep, close): (Vec<_>, Vec<_>) =
                pool.drain(..).enumerate().partition(|(index, pooled)| {
                    *index == 0
                        || (!pooled.connection.is_closed()
                            && (pooled.channels.load(Ordering::SeqCst) > 0
                                || pooled.idle_since.lock().unwrap().elapsed() < SPARE_IDLE))
                });
            *pool = keep.into_iter().map(|(_, pooled)| pooled).collect();
            close.into_iter().map(|(_, pooled)| pooled).collect()
        };
        for pooled in closing {
            pooled.connection.disconnect().await;
        }
    }

    async fn close_all(&self) {
        let pool: Vec<_> = self.pool.lock().unwrap().drain(..).collect();
        for pooled in pool {
            pooled.connection.disconnect().await;
        }
    }

    /// Why it can't be used now, if it can't.
    pub fn unready(&self) -> Option<String> {
        let name = self.name();
        match self.health() {
            Health::Ready => None,
            Health::Connecting => Some(format!(
                "{name} isn't connected yet: try again in a few seconds"
            )),
            Health::Unavailable(why) => Some(format!("{name} is unavailable: {why}")),
            Health::HostKeyChanged { .. } => Some(format!(
                "{name} is unavailable: its host key changed, and the new one has to be accepted \
                 on its page first"
            )),
        }
    }

    /// A new channel, on the connection with the fewest, or on a new connection when the machine
    /// refuses more on all of them. With all the connections there may be and all full, it waits
    /// a little for one to free up.
    pub async fn channel(&self) -> Result<(Channel<Msg>, Lease), String> {
        let deadline = Instant::now() + FULL_WAIT;
        loop {
            match self.try_channel().await {
                Err(Full(why)) if Instant::now() < deadline => {
                    tracing::debug!(
                        machine = self.name(),
                        why,
                        "all connections are full; waiting"
                    );
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                Err(Full(why)) => return Err(why),
                Ok(opened) => return opened,
            }
        }
    }

    async fn try_channel(&self) -> Result<Result<(Channel<Msg>, Lease), String>, Full> {
        if let Some(why) = self.unready() {
            return Ok(Err(why));
        }
        let live = || -> Vec<Arc<Pooled>> {
            let mut pool: Vec<Arc<Pooled>> = self
                .pool
                .lock()
                .unwrap()
                .iter()
                .filter(|pooled| !pooled.connection.is_closed())
                .cloned()
                .collect();
            pool.sort_by_key(|pooled| pooled.channels.load(Ordering::SeqCst));
            pool
        };
        let mut refused = String::new();
        let tried = live();
        if let Some(opened) = open_on(&tried, &mut refused).await {
            return Ok(Ok(opened));
        }
        // Every connection said no. One call at a time adds connections: it tries those another
        // call added meanwhile first, then adds one, unless there are enough already.
        let _growing = self.growing.lock().await;
        let added: Vec<Arc<Pooled>> = live()
            .into_iter()
            .filter(|pooled| !tried.iter().any(|old| Arc::ptr_eq(old, pooled)))
            .collect();
        if let Some(opened) = open_on(&added, &mut refused).await {
            return Ok(Ok(opened));
        }
        let count = self.pool.lock().unwrap().len();
        if count >= MAX_CONNECTIONS {
            return Err(Full(format!(
                "the machine refuses more channels on all {count} connections to it \
                 ({refused}): close some shells"
            )));
        }
        let pooled = match self.connect_more().await {
            Ok(pooled) => Arc::new(pooled),
            Err(err) => return Ok(Err(err)),
        };
        self.pool.lock().unwrap().push(Arc::clone(&pooled));
        tracing::info!(
            machine = self.name(),
            connections = count + 1,
            "opened another connection for more channels"
        );
        Ok(open_on(&[pooled], &mut refused).await.ok_or_else(|| {
            format!("the machine refused a channel on a new connection too: {refused}")
        }))
    }

    /// Another signed-in connection, for channels only (the forward is on the first).
    async fn connect_more(&self) -> Result<Pooled, String> {
        let record = self.record.lock().unwrap().clone();
        let secret = self
            .state
            .lock()
            .unwrap()
            .secret
            .clone()
            .ok_or_else(|| format!("{} isn't connected", record.name))?;
        let host_key = ssh::parse_key(&record.host_key)?;
        let connection = ssh::connect(&target(&record), &host_key, &secret, None)
            .await
            .map_err(|err| format!("couldn't open another connection to the machine: {err}"))?;
        Ok(Pooled {
            connection,
            channels: AtomicUsize::new(0),
            idle_since: Mutex::new(Instant::now()),
        })
    }

    /// SFTP as root, on a channel of its own.
    pub async fn sftp(&self) -> Result<Sftp, String> {
        let info = self
            .info()
            .ok_or_else(|| format!("{} isn't connected", self.name()))?;
        let (channel, lease) = self.channel().await?;
        let command = match (&info.sftp_server, info.root) {
            (_, true) => None,
            (Some(server), false) => Some(format!("sudo -n {}", quote(server))),
            (None, false) => {
                return Err(
                    "the machine has no sftp-server to run as root, so files can't be used".into(),
                );
            }
        };
        let session = ssh::sftp(channel, command.as_deref()).await?;
        Ok(Sftp {
            session,
            _lease: lease,
        })
    }

    /// What runs a command as root on it: nothing for root, sudo for anyone else.
    pub fn sudo(&self) -> Result<&'static str, String> {
        self.info()
            .map(|info| info.sudo())
            .ok_or_else(|| format!("{} isn't connected", self.name()))
    }

    /// The command that starts a root shell with the env file sourced first: `login` for the
    /// terminal (the user's own login shell), else bash for the agent's shells.
    pub fn shell_command(&self, login: bool) -> Result<String, String> {
        let info = self
            .info()
            .ok_or_else(|| format!("{} isn't connected", self.name()))?;
        let inner = if login {
            r#". "$1"; cd; exec bash -l"#
        } else {
            r#". "$1"; cd; exec bash --noediting --login -i"#
        };
        Ok(format!(
            "{}bash -c {} brxsys {}",
            info.sudo(),
            quote(inner),
            quote(&info.env_file())
        ))
    }
}

/// A channel on the first of `pool` that gives one; why the last one refused, if none does.
async fn open_on(pool: &[Arc<Pooled>], refused: &mut String) -> Option<(Channel<Msg>, Lease)> {
    for pooled in pool {
        pooled.channels.fetch_add(1, Ordering::SeqCst);
        let lease = Lease(Arc::clone(pooled));
        match pooled.connection.open().await {
            Ok(channel) => return Some((channel, lease)),
            Err(OpenError::Refused(why) | OpenError::Gone(why)) => *refused = why,
        }
    }
    None
}

/// Quotes a word for the shell.
pub fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// The env file's content.
fn env_file(access: &Access) -> String {
    format!(
        "# Written by brxsys' environment-remote each time it connects: where the brxsys system \
         is, and the key to call it and its packages with.\n\
         export BRX_URL={}\n\
         export BRX_API_KEY={}\n",
        quote(&format!("http://127.0.0.1:{FORWARD_PORT}")),
        quote(&access.key),
    )
}

/// Run as the SSH user with bash, first, changing nothing: checks root or sudo, and says what it
/// found as `key=value` lines.
const PROBE_SCRIPT: &str = r#"set -u
uid=$(id -u)
if [ "$uid" != 0 ] && ! sudo -n true 2>/dev/null; then echo "error=sudo"; exit 0; fi
echo "home=$HOME"
echo "uid=$uid"
if [ -r /etc/os-release ]; then (. /etc/os-release; echo "os=${PRETTY_NAME:-}"); fi
if [ "$uid" != 0 ]; then
  for server in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server /usr/lib/ssh/sftp-server /usr/libexec/sftp-server /usr/lib/sftp-server /usr/sbin/sftp-server; do
    if [ -x "$server" ]; then echo "sftp=$server"; break; fi
  done
fi
"#;

/// Run last, once everything else passed: writes the env file (through a file of its own, as
/// another connection may write it at the same time) and adds the line that sources it to the
/// profiles. Prints `written` when the env file is there.
fn install_script(access: &Access) -> String {
    let env = env_file(access);
    format!(
        r#"set -u
dir="$HOME/.config/brxsys"
new="$dir/env.$$"
if ! (umask 077 && mkdir -p "$dir" && cat > "$new" <<'BRXSYS_ENV_END'
{env}BRXSYS_ENV_END
chmod 600 "$new" && mv -f "$new" "$dir/env"); then rm -f "$new"; exit 0; fi
echo written
for profile in "$HOME/.profile" "$HOME/.bash_profile" "$HOME/.zprofile"; do
  if [ "$profile" != "$HOME/.profile" ] && [ ! -e "$profile" ]; then continue; fi
  if ! grep -qF '{PROFILE_MARK}' "$profile" 2>/dev/null; then
    printf '\n%s\n%s\n' '{PROFILE_MARK}' 'if [ -r "$HOME/{ENV_FILE}" ]; then . "$HOME/{ENV_FILE}"; fi' >> "$profile" || echo "warning=$profile"
  fi
done
"#
    )
}

/// Deletes what this package leaves in the SSH user's home: the env file (with its key), the
/// forward's marker, and their directory if that's empty then.
const FORGET_SCRIPT: &str = r#"dir="$HOME/.config/brxsys"; rm -f "$dir/env" "$dir/forward" && { rmdir "$dir" 2>/dev/null; true; }"#;

/// Runs `FORGET_SCRIPT` on the channel: whether it worked.
async fn forget(channel: Channel<Msg>) -> bool {
    ssh::run(channel, FORGET_SCRIPT, b"", SCRIPT_TIMEOUT)
        .await
        .is_ok_and(|output| output.code == Some(0))
}

/// What `PROBE_SCRIPT` found, or why the machine can't work.
fn parse_probe(output: &str, user: &str) -> Result<Info, String> {
    let mut info = Info::default();
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "error" if value == "sudo" => {
                return Err(format!(
                    "{user} isn't root and can't use sudo without a password: the machine has to \
                     work like a VM (installing packages, Docker), so use root or give {user} \
                     passwordless sudo"
                ));
            }
            "home" => info.home = value.to_owned(),
            "uid" => info.root = value == "0",
            "os" if !value.is_empty() => info.os = Some(value.to_owned()),
            "sftp" => info.sftp_server = Some(value.to_owned()),
            _ => {}
        }
    }
    if info.home.is_empty() {
        return Err("the machine's checks didn't run (is bash installed?)".into());
    }
    Ok(info)
}

/// Run when the forward was refused: whether the port is in use and by what. When it's the sshd
/// process that held this machine's forward last time (see `brx_url_script`), that connection is
/// gone without the machine noticing yet: it's ended, so the forward can be taken again. Anything
/// else is left alone: e.g. the same machine added twice, here or by another brxsys, would
/// otherwise take the port from each other in turn.
fn port_script(info: &Info, id: &str) -> String {
    let sudo = info.sudo();
    format!(
        r#"if ! (exec 3<>/dev/tcp/127.0.0.1/{FORWARD_PORT}) 2>/dev/null; then echo free; exit 0; fi
echo used
{{ read -r owner held < {forward}; }} 2>/dev/null
for pid in $({sudo}ss -ltnpH "sport = :{FORWARD_PORT}" 2>/dev/null | grep -o 'pid=[0-9]*' | cut -d= -f2 | sort -u); do
  comm=$(cat /proc/$pid/comm 2>/dev/null)
  case "$comm" in
    sshd*) if [ "$owner" = {id} ] && [ "$pid" = "$held" ] && {sudo}kill "$pid"; then echo "stale=$pid"; continue; fi ;;
  esac
  echo "holder=$comm"
done
"#,
        forward = quote(&info.forward_file()),
        id = quote(id),
    )
}

/// Marks the forward as this machine's (the sshd process the commands of this connection run
/// under holds it), then checks `BRX_URL` from the machine, with curl or bash's `/dev/tcp`:
/// prints the HTTP status. The env file isn't written yet: the health check needs no key.
fn brx_url_script(info: &Info, id: &str) -> String {
    format!(
        r#"sshd=$PPID
while [ "${{sshd:-0}}" -gt 1 ]; do
  case "$(cat /proc/$sshd/comm 2>/dev/null)" in sshd*) break ;; esac
  sshd=$(awk '{{print $4}}' /proc/$sshd/stat 2>/dev/null)
done
(umask 077; mkdir -p {dir} && printf '%s %s\n' {id} "$sshd" > {forward})
if command -v curl >/dev/null 2>&1; then
  curl -sS -m 10 -o /dev/null -w 'status=%{{http_code}}\n' http://127.0.0.1:{FORWARD_PORT}/api/health 2>&1
else
  exec 3<>/dev/tcp/127.0.0.1/{FORWARD_PORT} || exit 0
  printf 'GET /api/health HTTP/1.0\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n' >&3
  read -r -t 10 version code rest <&3 && echo "status=$code"
fi
"#,
        dir = quote(&format!(
            "{}/.config/brxsys",
            info.home.trim_end_matches('/')
        )),
        forward = quote(&info.forward_file()),
        id = quote(id),
    )
}

async fn script(connection: &Connection, script: &str) -> Result<ssh::Output, String> {
    let channel = connection.open().await.map_err(|err| match err {
        OpenError::Refused(why) | OpenError::Gone(why) => {
            format!("the machine refused a session: {why}")
        }
    })?;
    ssh::run(channel, "bash -s", script.as_bytes(), SCRIPT_TIMEOUT).await
}

/// The checks of a connection that's signed in, which it's set up with on the way.
async fn check(
    connection: &Connection,
    id: &str,
    target: &Target,
    access: &Access,
) -> Result<Info, String> {
    // Nothing is written on the machine until the forward is taken: a machine that's refused,
    // e.g. one that's added already elsewhere, keeps what it has.
    let output = script(connection, PROBE_SCRIPT).await?;
    let info = parse_probe(&output.stdout, &target.username).map_err(|err| {
        if output.stderr.trim().is_empty() {
            err
        } else {
            format!("{err}: {}", output.stderr.trim())
        }
    })?;

    if connection.forward().await.is_err() {
        let found = script(connection, &port_script(&info, id)).await?;
        tracing::debug!(machine = %target, found = found.stdout, "the forward was refused");
        let lines: Vec<&str> = found.stdout.lines().collect();
        let free = lines.first() == Some(&"free");
        let holders: Vec<&str> = lines
            .iter()
            .filter_map(|line| line.strip_prefix("holder="))
            .collect();
        // Unless something else holds the port, it's free in a moment: a gone connection's sshd
        // ends when it's killed, or as soon as the check above connects to it (it can't pass the
        // connection on). A free port that's still refused is the server refusing forwards.
        let mut taken = true;
        if holders.is_empty() {
            for _ in 0..if free { 1 } else { 20 } {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if connection.forward().await.is_ok() {
                    taken = false;
                    break;
                }
            }
        }
        if taken {
            return Err(if free {
                "the machine refuses the reverse port forward BRX_URL needs: allow it in its \
                 sshd_config (AllowTcpForwarding yes, or remote), and restart sshd"
                    .to_owned()
            } else if holders.is_empty() {
                format!("port {FORWARD_PORT} is taken on the machine, which BRX_URL needs")
            } else {
                format!(
                    "port {FORWARD_PORT} is taken on the machine (by {}), which BRX_URL needs",
                    holders.join(", ")
                )
            });
        }
    }

    let finished = finish(connection, id, access, &info).await;
    if finished.is_err() {
        // Refused after all: the forward's marker goes, and the directory if it was made for it.
        let command = format!(
            "rm -f {}; rmdir {} 2>/dev/null; true",
            quote(&info.forward_file()),
            quote(&format!(
                "{}/.config/brxsys",
                info.home.trim_end_matches('/')
            ))
        );
        let _ = script(connection, &command).await;
    }
    finished.map(|()| info)
}

/// The last checks of a connection that holds the forward: `BRX_URL` reaches the system, and the
/// env file is written.
async fn finish(
    connection: &Connection,
    id: &str,
    access: &Access,
    info: &Info,
) -> Result<(), String> {
    let reached = script(connection, &brx_url_script(info, id)).await?;
    let status = reached
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("status="))
        .unwrap_or_default()
        .trim();
    if status != "200" {
        let detail = [reached.stdout.trim(), reached.stderr.trim()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        return Err(format!(
            "BRX_URL (http://127.0.0.1:{FORWARD_PORT}) doesn't reach the system from the machine{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        ));
    }
    let installed = script(connection, &install_script(access)).await?;
    if !installed.stdout.lines().any(|line| line == "written") {
        let detail = installed.stderr.trim();
        return Err(format!(
            "couldn't write the env file ~/{ENV_FILE} on the machine{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access() -> Access {
        Access {
            system: Arc::from("brxsys-system:8080"),
            key: "bxp_it's".into(),
        }
    }

    #[test]
    fn the_env_file_quotes_its_values() {
        let env = env_file(&access());
        assert!(env.contains(&format!(
            "export BRX_URL='http://127.0.0.1:{FORWARD_PORT}'\n"
        )));
        assert!(env.contains(r"export BRX_API_KEY='bxp_it'\''s'"));
        // The script carries it in a quoted here-document, so nothing in it is expanded.
        assert!(install_script(&access()).contains("<<'BRXSYS_ENV_END'\n# Written"));
    }

    #[test]
    fn reads_what_the_checks_found() {
        let info = parse_probe(
            "home=/home/dev\nuid=1000\nos=Debian GNU/Linux 13 (trixie)\nsftp=/usr/lib/openssh/sftp-server\n",
            "dev",
        )
        .unwrap();
        assert_eq!(info.env_file(), "/home/dev/.config/brxsys/env");
        assert!(!info.root);
        assert_eq!(info.os.as_deref(), Some("Debian GNU/Linux 13 (trixie)"));
        assert_eq!(info.sudo(), "sudo -n -H ");

        let root = parse_probe("home=/root\nuid=0\nos=\n", "root").unwrap();
        assert!(root.root && root.os.is_none() && root.sudo().is_empty());

        let refused = parse_probe("error=sudo\n", "dev").unwrap_err();
        assert!(refused.contains("passwordless sudo"), "{refused}");
        assert!(parse_probe("", "dev").is_err());
    }

    #[test]
    fn shells_source_the_env_file_first() {
        let machine = Machine {
            record: Mutex::new(store::Machine {
                id: "1".into(),
                name: "box".into(),
                host: "h".into(),
                port: 22,
                username: "dev".into(),
                host_key: String::new(),
                auth: "password".into(),
                vault_entry: None,
                created_at: String::new(),
            }),
            state: Mutex::new(State {
                health: Health::Ready,
                info: Some(Info {
                    home: "/home/dev".into(),
                    root: false,
                    os: None,
                    sftp_server: None,
                }),
                secret: None,
            }),
            pool: Mutex::default(),
            growing: tokio::sync::Mutex::new(()),
            wake: Notify::new(),
            stop: watch::channel(false).0,
        };
        assert_eq!(
            machine.shell_command(true).unwrap(),
            r#"sudo -n -H bash -c '. "$1"; cd; exec bash -l' brxsys '/home/dev/.config/brxsys/env'"#
        );
        assert!(machine.unready().is_none());
        machine.set_health(Health::Unavailable("it's down".into()));
        assert_eq!(machine.unready().unwrap(), "box is unavailable: it's down");
    }

    #[test]
    fn quotes_words() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }
}
