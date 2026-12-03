//! The app against a fake SSH server in the test, as the user's pages and the environment core
//! call it. The fake runs each command with bash on this machine, in a home of its own (with a
//! `sudo` that just runs the command), takes the reverse forward on the real `FORWARD_PORT` of
//! the loopback, and can refuse sessions over a limit, the forward, or sign-ins, change its host
//! key, and drop its connections. A small HTTP server stands in for the system.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
    routing::get,
};
use brxsys_environment_provider_api::{ENVIRONMENTS_PATH, SHELL_RUN_PATH};
use russh::{
    Channel, ChannelId, ChannelOpenFailure,
    keys::PrivateKey,
    server::{self, Auth, Msg, Session},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    process::{ChildStdin, Command},
    sync::oneshot,
};
use tower::ServiceExt;

use crate::{
    AppState,
    machines::{Access, Machines},
    names,
    shells::Shells,
    ssh::{self, FORWARD_PORT},
    store::Store,
    vault::Vault,
};

/// Test keys (made for these tests only): two host keys, a client key, and a client key with the
/// passphrase `sesame`.
const HOST_KEY_A: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACADgweBYjPRuUUrTKOqG+WOrB9rGl1wlgMIILH/g9vEgAAAAIgfoLfOH6C3
zgAAAAtzc2gtZWQyNTUxOQAAACADgweBYjPRuUUrTKOqG+WOrB9rGl1wlgMIILH/g9vEgA
AAAECDBgSGZtYC6R0e/KK62wWe6na3eVMYjvzqHjDI/i7e5wODB4FiM9G5RStMo6ob5Y6s
H2saXXCWAwggsf+D28SAAAAAAAECAwQF
-----END OPENSSH PRIVATE KEY-----
";
const HOST_KEY_B: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACCCWZJfONenT6R4jIMpg2DnVTv4MMWkaylFYnKXyHhtGQAAAIhivv96Yr7/
egAAAAtzc2gtZWQyNTUxOQAAACCCWZJfONenT6R4jIMpg2DnVTv4MMWkaylFYnKXyHhtGQ
AAAEBkRvluER4a/bxltmNrePgrWYhO0SGtEXCUclucDaZKa4JZkl8416dPpHiMgymDYOdV
O/gwxaRrKUVicpfIeG0ZAAAAAAECAwQF
-----END OPENSSH PRIVATE KEY-----
";
const CLIENT_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW
QyNTUxOQAAACBJeQZe4t1dvE+O8rUgKA/wt8si5S6eHRCNhR9X7o9NXgAAAIhohBiVaIQY
lQAAAAtzc2gtZWQyNTUxOQAAACBJeQZe4t1dvE+O8rUgKA/wt8si5S6eHRCNhR9X7o9NXg
AAAEAIbiT23UcENUqHvhE4Ajy4k4EkuBYTBoCYeLkI5EK9kkl5Bl7i3V28T47ytSAoD/C3
yyLlLp4dEI2FH1fuj01eAAAAAAECAwQF
-----END OPENSSH PRIVATE KEY-----
";
const CLIENT_KEY_LOCKED: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABDMw/A7kR
CidSqvJhIufFh2AAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIHuXJxyOIPb3bz7+
e0bpvlOF5cA3KhhiQRdyqXrD0WfxAAAAkF/QTgFUEbn7n/7V0IFIblR+E3IHE45WUjliiU
RzuUXdS/1LEoLmhB88+6TFssjpkUIuQkLiP+Td9yg7GiBrqzfECOhloLR6e9DoUFZTv+iX
XrzLEW8wGLuWPU3M05j9nbVsJVi8yuOMW3BrinnefD9eYgbeMguddKui0Zb5b+VfZGemo1
XGRtv2BebF7PI51A==
-----END OPENSSH PRIVATE KEY-----
";
const PASSWORD: &str = "hunter2";

/// The forward takes the real port, so the tests that connect take turns.
static PORT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn key(pem: &str, passphrase: Option<&str>) -> PrivateKey {
    russh::keys::decode_secret_key(pem, passphrase).unwrap()
}

/// How the fake behaves; changed while it runs.
struct Behaviour {
    host_key: PrivateKey,
    /// Session channels allowed per connection (sshd's `MaxSessions`).
    max_sessions: usize,
    forward: bool,
}

struct Fake {
    port: u16,
    home: PathBuf,
    behaviour: Mutex<Behaviour>,
    /// The connections' handles, to drop them.
    sessions: Mutex<Vec<server::Handle>>,
    connections: AtomicUsize,
    _dir: tempfile::TempDir,
}

impl Fake {
    async fn start(max_sessions: usize, forward: bool) -> Arc<Self> {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        // Runs the command as it is: the tests' user stands in for root.
        let sudo = bin.join("sudo");
        std::fs::write(
            &sudo,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in -n|-H) shift ;; --) shift; break ;; *) break ;; esac; done\nexec \"$@\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&sudo, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = Arc::new(Self {
            port: listener.local_addr().unwrap().port(),
            home,
            behaviour: Mutex::new(Behaviour {
                host_key: key(HOST_KEY_A, None),
                max_sessions,
                forward,
            }),
            sessions: Mutex::default(),
            connections: AtomicUsize::new(0),
            _dir: dir,
        });
        let accepting = Arc::clone(&fake);
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                let config = Arc::new(server::Config {
                    keys: vec![accepting.behaviour.lock().unwrap().host_key.clone()],
                    auth_rejection_time: Duration::from_millis(10),
                    auth_rejection_time_initial: Some(Duration::ZERO),
                    ..Default::default()
                });
                let handler = Connection {
                    fake: Arc::clone(&accepting),
                    bin: bin.clone(),
                    open: Arc::new(AtomicUsize::new(0)),
                    commands: Arc::default(),
                    forwards: Vec::new(),
                };
                accepting.connections.fetch_add(1, Ordering::SeqCst);
                if let Ok(running) = server::run_stream(config, socket, handler).await {
                    accepting.sessions.lock().unwrap().push(running.handle());
                    tokio::spawn(running);
                }
            }
        });
        fake
    }

    /// Ends every connection, as a machine going away does.
    async fn drop_connections(&self) {
        let sessions: Vec<_> = self.sessions.lock().unwrap().drain(..).collect();
        for session in sessions {
            let _ = session
                .disconnect(
                    russh::Disconnect::ByApplication,
                    String::new(),
                    String::new(),
                )
                .await;
        }
    }

    fn file(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.home.join(path)).ok()
    }
}

/// A command a channel runs.
struct Running {
    stdin: Arc<tokio::sync::Mutex<Option<ChildStdin>>>,
    /// Kills it when the channel closes.
    _close: oneshot::Sender<()>,
}

/// One connection to the fake.
struct Connection {
    fake: Arc<Fake>,
    bin: PathBuf,
    /// Its open session channels.
    open: Arc<AtomicUsize>,
    commands: Arc<Mutex<HashMap<ChannelId, Running>>>,
    forwards: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        for forward in &self.forwards {
            forward.abort();
        }
    }
}

impl server::Handler for Connection {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if user == "dev" && password == PASSWORD {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        let allowed = [CLIENT_KEY, CLIENT_KEY_LOCKED].iter().any(|pem| {
            let private = if *pem == CLIENT_KEY {
                self::key(pem, None)
            } else {
                self::key(pem, Some("sesame"))
            };
            private.public_key().key_data() == key.public_key.key_data()
        });
        Ok(if user == "dev" && allowed {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let max = self.fake.behaviour.lock().unwrap().max_sessions;
        if self.open.fetch_add(1, Ordering::SeqCst) >= max {
            self.open.fetch_sub(1, Ordering::SeqCst);
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
        } else {
            reply.accept().await;
        }
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.open.fetch_sub(1, Ordering::SeqCst);
        self.commands.lock().unwrap().remove(&channel);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _cols: u32,
        _rows: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        let path = format!(
            "{}:{}",
            self.bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let child = Command::new("bash")
            .arg("-c")
            .arg(&command)
            .current_dir(&self.fake.home)
            .env("HOME", &self.fake.home)
            .env("PATH", path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let Ok(mut child) = child else {
            session.channel_failure(channel)?;
            return Ok(());
        };
        session.channel_success(channel)?;
        let (close, closed) = oneshot::channel();
        let stdin = Arc::new(tokio::sync::Mutex::new(child.stdin.take()));
        self.commands.lock().unwrap().insert(
            channel,
            Running {
                stdin,
                _close: close,
            },
        );
        let handle = session.handle();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        tokio::spawn(async move {
            let output = async {
                tokio::join!(
                    pipe(stdout, handle.clone(), channel, None),
                    pipe(stderr, handle.clone(), channel, Some(1)),
                );
                child.wait().await
            };
            // Ends with the command, or with the channel (dropping the child kills it).
            tokio::select! {
                status = output => {
                    if let Ok(status) = status {
                        let code = status.code().unwrap_or(255) as u32;
                        let _ = handle.exit_status_request(channel, code).await;
                    }
                    let _ = handle.eof(channel).await;
                    let _ = handle.close(channel).await;
                }
                _ = closed => {}
            }
        });
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let stdin = self
            .commands
            .lock()
            .unwrap()
            .get(&channel)
            .map(|running| Arc::clone(&running.stdin));
        if let Some(stdin) = stdin
            && let Some(stdin) = stdin.lock().await.as_mut()
        {
            let _ = stdin.write_all(data).await;
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let stdin = self
            .commands
            .lock()
            .unwrap()
            .get(&channel)
            .map(|running| Arc::clone(&running.stdin));
        // Closes the command's input; it keeps running.
        if let Some(stdin) = stdin
            && let Some(mut stdin) = stdin.lock().await.take()
        {
            let _ = stdin.shutdown().await;
        }
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        address: &str,
        port: &mut u32,
        session: &mut Session,
    ) -> Result<bool, Self::Error> {
        if !self.fake.behaviour.lock().unwrap().forward {
            return Ok(false);
        }
        let Ok(listener) = TcpListener::bind((address, *port as u16)).await else {
            return Ok(false);
        };
        let handle = session.handle();
        let (address, port) = (address.to_owned(), *port);
        self.forwards.push(tokio::spawn(async move {
            while let Ok((mut socket, peer)) = listener.accept().await {
                let Ok(channel) = handle
                    .channel_open_forwarded_tcpip(
                        address.clone(),
                        port,
                        peer.ip().to_string(),
                        u32::from(peer.port()),
                    )
                    .await
                else {
                    continue;
                };
                tokio::spawn(async move {
                    let mut stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                });
            }
        }));
        Ok(true)
    }

    async fn cancel_tcpip_forward(
        &mut self,
        _address: &str,
        _port: u32,
        _session: &mut Session,
    ) -> Result<bool, Self::Error> {
        for forward in self.forwards.drain(..) {
            forward.abort();
        }
        Ok(true)
    }
}

/// Sends what a command writes to the channel, as data or extended data.
async fn pipe(
    mut from: impl tokio::io::AsyncRead + Unpin,
    handle: server::Handle,
    channel: ChannelId,
    ext: Option<u32>,
) {
    let mut buffer = vec![0; 8192];
    while let Ok(read) = from.read(&mut buffer).await {
        let chunk = buffer[..read].to_vec();
        let sent = match ext {
            _ if read == 0 => break,
            None => handle.data(channel, chunk).await,
            Some(ext) => handle.extended_data(channel, ext, chunk).await,
        };
        if sent.is_err() {
            break;
        }
    }
}

/// The system: answers its health check.
async fn system() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let app = Router::new().route("/api/health", get(|| async { r#"{"status":"ok"}"# }));
    tokio::spawn(async move { axum::serve(listener, app).await });
    address
}

struct App {
    router: Router,
    state: AppState,
    _data: tempfile::TempDir,
}

async fn app() -> App {
    let data = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(data.path()).await.unwrap());
    let vault = Arc::new(Vault::none());
    let access = Access {
        system: Arc::from(system().await),
        key: "bxp_test-key".into(),
    };
    let machines = Machines::new(Arc::clone(&store), Arc::clone(&vault), Some(access));
    let scripts = data.path().join("scripts");
    let state = AppState {
        store,
        machines,
        shells: Arc::new(Shells::new(scripts.to_str().unwrap())),
        vault,
        core: names::Core::none(),
    };
    App {
        router: crate::app(state.clone(), None),
        state,
        _data: data,
    }
}

/// Calls the app as a user (`user`) or as the environment core (`package`).
async fn call(
    app: &App,
    method: Method,
    path: &str,
    body: Option<Value>,
    user: bool,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    request = if user {
        request.header("x-brxsys-user", "1")
    } else {
        request.header("x-brxsys-source-pkg", "environment")
    };
    let request = match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn host_key(fake: &Fake) -> String {
    ssh::openssh(&fake.behaviour.lock().unwrap().host_key.public_key().clone())
}

fn add_body(name: &str, fake: &Fake, credentials: Value) -> Value {
    json!({
        "name": name,
        "host": "127.0.0.1",
        "port": fake.port,
        "username": "dev",
        "host_key": host_key(fake),
        "credentials": credentials,
    })
}

async fn run(app: &App, machine: &str, session: &str, command: &str) -> (StatusCode, Value) {
    let body = json!({
        "environment": machine,
        "session": session,
        "shell": "main",
        "command": command,
        "timeout_secs": 30,
    });
    call(app, Method::POST, SHELL_RUN_PATH, Some(body), false).await
}

/// Waits for the machine's page to say `status`.
async fn wait_for(app: &App, name: &str, status: &str) -> Value {
    for _ in 0..200 {
        let (_, machine) = call(
            app,
            Method::GET,
            &format!("/api/machines/{name}"),
            None,
            true,
        )
        .await;
        if machine["status"] == status {
            return machine;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{name} didn't get {status}");
}

fn mode(path: &Path) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(path).unwrap().permissions()) & 0o777
}

#[tokio::test]
async fn adds_a_machine_that_works_fully() {
    let _port = PORT.lock().await;
    let fake = Fake::start(10, true).await;
    let app = app().await;

    // The host key the user is shown to accept.
    let (status, scanned) = call(
        &app,
        Method::POST,
        "/api/scan",
        Some(json!({ "host": "127.0.0.1", "port": fake.port })),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{scanned}");
    assert_eq!(scanned["key"], host_key(&fake));
    assert!(
        scanned["fingerprint"]
            .as_str()
            .unwrap()
            .starts_with("SHA256:")
    );

    let body = add_body(
        "box",
        &fake,
        json!({ "method": "password", "password": PASSWORD }),
    );
    let (status, machine) = call(&app, Method::POST, "/api/machines", Some(body), true).await;
    assert_eq!(status, StatusCode::CREATED, "{machine}");
    assert_eq!(machine["status"], "ready");
    // The credentials never come back.
    assert!(!machine.to_string().contains(PASSWORD));
    let home = fake.home.display().to_string();
    assert_eq!(machine["env_file"], format!("{home}/.config/brxsys/env"));

    // The env file, for this user only, and the line that sources it in the profile.
    let env = fake.file(".config/brxsys/env").unwrap();
    assert!(env.contains(&format!("export BRX_URL='http://127.0.0.1:{FORWARD_PORT}'")));
    assert!(env.contains("export BRX_API_KEY='bxp_test-key'"));
    assert_eq!(mode(&fake.home.join(".config/brxsys/env")), 0o600);
    let profile = fake.file(".profile").unwrap();
    assert_eq!(profile.matches(". \"$HOME/.config/brxsys/env\"").count(), 1);
    // The forward is marked as this machine's, for taking it back from a connection that's gone.
    let id = app.state.store.list().await.unwrap()[0].id.clone();
    assert!(
        fake.file(".config/brxsys/forward")
            .unwrap()
            .starts_with(&format!("{id} "))
    );

    // The same machine can't be added twice: both would want BRX_URL's port.
    let body = add_body(
        "box2",
        &fake,
        json!({ "method": "password", "password": PASSWORD }),
    );
    let (status, error) = call(&app, Method::POST, "/api/machines", Some(body), true).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("added already, as box"),
        "{error}"
    );

    let (_, list) = call(&app, Method::GET, ENVIRONMENTS_PATH, None, false).await;
    let listed = &list["environments"][0];
    assert_eq!(listed["name"], "box");
    assert_eq!(listed["status"], "running");
    assert_eq!(listed["ready"], true);
    assert_eq!(listed["capabilities"]["terminal"], true);
    assert_eq!(listed["capabilities"]["create_delete"], false);

    // The shell has the variables, and BRX_URL reaches the system through the forward.
    let reach = "echo \"$BRX_URL $BRX_API_KEY\"; exec 3<>/dev/tcp/127.0.0.1/${BRX_URL##*:}; \
                 printf 'GET /api/health HTTP/1.0\\r\\n\\r\\n' >&3; tail -n 1 <&3";
    let (status, report) = run(&app, "box", "s1", reach).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["status"], json!({ "state": "exited", "code": 0 }));
    let output = report["output"].as_str().unwrap();
    assert!(
        output.contains(&format!("http://127.0.0.1:{FORWARD_PORT} bxp_test-key")),
        "{output}"
    );
    assert!(output.contains(r#"{"status":"ok"}"#), "{output}");
    // It keeps its state between commands.
    run(&app, "box", "s1", "cd /tmp; export X=1").await;
    let (_, report) = run(&app, "box", "s1", "echo \"$(pwd) $X\"; false").await;
    assert_eq!(report["output"], "/tmp 1");
    assert_eq!(report["status"], json!({ "state": "exited", "code": 1 }));

    // Connecting again leaves one line in the profile.
    fake.drop_connections().await;
    wait_for(&app, "box", "unavailable").await;
    wait_for(&app, "box", "ready").await;
    assert_eq!(
        fake.file(".profile")
            .unwrap()
            .matches("# brxsys environment-remote")
            .count(),
        1
    );

    // Removed: the key doesn't stay on the machine.
    let (status, _) = call(&app, Method::DELETE, "/api/machines/box", None, true).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(fake.file(".config/brxsys/env").is_none());
    assert!(fake.file(".config/brxsys/forward").is_none());
    let (status, _) = call(&app, Method::GET, "/api/machines/box", None, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(app.state.store.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn signs_in_with_a_key() {
    let _port = PORT.lock().await;
    let fake = Fake::start(10, true).await;
    let app = app().await;
    let body = add_body(
        "keyed",
        &fake,
        json!({ "method": "key", "private_key": CLIENT_KEY_LOCKED, "passphrase": "sesame" }),
    );
    let (status, machine) = call(&app, Method::POST, "/api/machines", Some(body), true).await;
    assert_eq!(status, StatusCode::CREATED, "{machine}");
    assert_eq!(machine["auth"], "key");
    assert!(!machine.to_string().contains("sesame"));

    // The credentials are kept sealed, and work again after a restart of the app.
    let stored = app.state.store.list().await.unwrap();
    let opened = app.state.store.credentials(&stored[0].id).await.unwrap();
    assert!(
        matches!(opened, crate::store::Credentials::Key { passphrase: Some(p), .. } if p == "sesame")
    );
}

#[tokio::test]
async fn spreads_channels_over_more_connections_than_max_sessions_allows() {
    let _port = PORT.lock().await;
    let fake = Fake::start(2, true).await;
    let app = app().await;
    let body = add_body(
        "small",
        &fake,
        json!({ "method": "key", "private_key": CLIENT_KEY }),
    );
    let (status, machine) = call(&app, Method::POST, "/api/machines", Some(body), true).await;
    assert_eq!(status, StatusCode::CREATED, "{machine}");

    // Five shells at once, each with a command that takes a while.
    let runs = (0..5).map(|index| {
        let app = &app;
        async move {
            run(
                app,
                "small",
                &format!("s{index}"),
                &format!("sleep 1; echo done-{index}"),
            )
            .await
        }
    });
    let reports = futures_util::future::join_all(runs).await;
    for (index, (status, report)) in reports.iter().enumerate() {
        assert_eq!(*status, StatusCode::OK, "{report}");
        assert_eq!(report["output"], format!("done-{index}"));
    }
    let (_, machine) = call(&app, Method::GET, "/api/machines/small", None, true).await;
    assert!(machine["connections"].as_u64().unwrap() >= 3, "{machine}");
    assert_eq!(machine["channels"], 5);
}

#[tokio::test]
async fn refuses_machines_that_cannot_work_fully() {
    let _port = PORT.lock().await;
    let fake = Fake::start(10, false).await;
    let app = app().await;
    let add = |name: &str, credentials: Value, key: Option<String>| {
        let mut body = add_body(name, &fake, credentials);
        if let Some(key) = key {
            body["host_key"] = json!(key);
        }
        call(&app, Method::POST, "/api/machines", Some(body), true)
    };
    let password = json!({ "method": "password", "password": PASSWORD });

    let (status, error) = add(
        "box",
        json!({ "method": "password", "password": "wrong" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("refused the password"),
        "{error}"
    );

    let other = ssh::openssh(&key(HOST_KEY_B, None).public_key().clone());
    let (status, error) = add("box", password.clone(), Some(other)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("another host key"),
        "{error}"
    );

    let (status, error) = add("box", password.clone(), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("AllowTcpForwarding"),
        "{error}"
    );

    let (status, _) = add("Not-Valid", password.clone(), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = add("box", json!({ "method": "password", "password": "" }), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Nothing was kept.
    assert!(app.state.store.list().await.unwrap().is_empty());
    let (_, list) = call(&app, Method::GET, ENVIRONMENTS_PATH, None, false).await;
    assert_eq!(list["environments"], json!([]));
}

#[tokio::test]
async fn a_changed_host_key_makes_it_unavailable_until_accepted() {
    let _port = PORT.lock().await;
    let fake = Fake::start(10, true).await;
    let app = app().await;
    let body = add_body(
        "box",
        &fake,
        json!({ "method": "password", "password": PASSWORD }),
    );
    let (status, _) = call(&app, Method::POST, "/api/machines", Some(body), true).await;
    assert_eq!(status, StatusCode::CREATED);
    let accepted = ssh::fingerprint(&key(HOST_KEY_A, None).public_key().clone());
    let new = ssh::fingerprint(&key(HOST_KEY_B, None).public_key().clone());

    fake.behaviour.lock().unwrap().host_key = key(HOST_KEY_B, None);
    fake.drop_connections().await;
    let machine = wait_for(&app, "box", "host_key_changed").await;
    assert_eq!(machine["host_key"]["fingerprint"], accepted);
    assert_eq!(machine["presented_key"]["fingerprint"], new);
    let (_, list) = call(&app, Method::GET, ENVIRONMENTS_PATH, None, false).await;
    assert_eq!(list["environments"][0]["status"], "unavailable");
    assert_eq!(list["environments"][0]["ready"], false);
    let (status, error) = run(&app, "box", "s1", "true").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("host key changed"),
        "{error}"
    );

    // Only the key that was shown is accepted.
    let path = "/api/machines/box/host-key";
    let (status, _) = call(
        &app,
        Method::PUT,
        path,
        Some(json!({ "fingerprint": accepted })),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &app,
        Method::PUT,
        path,
        Some(json!({ "fingerprint": new })),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let machine = wait_for(&app, "box", "ready").await;
    assert_eq!(machine["host_key"]["fingerprint"], new);
    assert_eq!(
        app.state.store.list().await.unwrap()[0].host_key,
        ssh::openssh(&key(HOST_KEY_B, None).public_key().clone())
    );
}

#[tokio::test]
async fn a_dropped_connection_ends_its_shells_and_comes_back() {
    let _port = PORT.lock().await;
    let fake = Fake::start(10, true).await;
    let app = app().await;
    let body = add_body(
        "box",
        &fake,
        json!({ "method": "password", "password": PASSWORD }),
    );
    call(&app, Method::POST, "/api/machines", Some(body), true).await;
    let (_, report) = run(&app, "box", "s1", "echo one").await;
    assert_eq!(report["output"], "one");

    fake.drop_connections().await;
    wait_for(&app, "box", "unavailable").await;
    let machine = wait_for(&app, "box", "ready").await;
    assert_eq!(machine["connections"], 1);
    let (status, report) = run(&app, "box", "s1", "echo two").await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["output"], "two");
    assert_eq!(report["replaced"], "the connection to the machine dropped");
}

#[tokio::test]
async fn the_apis_are_for_their_callers() {
    let app = app().await;
    // The provider API is for packages, the pages' for users.
    let (status, _) = call(&app, Method::GET, ENVIRONMENTS_PATH, None, true).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, Method::GET, "/api/machines/box", None, false).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A machine that isn't here.
    let (status, error) = run(&app, "nope", "s1", "true").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    // Nothing listens there.
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let (status, error) = call(
        &app,
        Method::POST,
        "/api/scan",
        Some(json!({ "host": "127.0.0.1", "port": port })),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error["error"].as_str().unwrap().contains("couldn't reach"),
        "{error}"
    );
}
