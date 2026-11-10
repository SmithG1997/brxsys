//! Dev tunnels: a dev client (see `dev-client/` in the repo) connects a WebSocket, sends the app's
//! manifest, and the app is served at `/pkg/<name>/` for as long as the socket stays open. There is
//! nothing to create or delete: the connection is the tunnel.
//!
//! Tunnels are listed and shown with the packages (`/api/packages`), as `kind: "tunnel"`.
//!
//! Protocol, over one WebSocket (keep in sync with `dev-client/src/protocol.rs`):
//! - Text frames are JSON control messages ([`Control`]). The client starts with `hello`, the
//!   server answers `ready` or `rejected`. Both carry [`PROTOCOL`], and a mismatch is rejected.
//!   `hello` has the manifest and, optionally, the icon (base64).
//! - Many HTTP exchanges share the socket, each with a request id. The server sends `request`,
//!   the client answers `response` (or `error` if the app can't be reached).
//! - Bodies travel as binary frames: a 4-byte big-endian request id, then the bytes. `end` closes
//!   a body. After a `101` response, binary frames carry the upgraded connection's raw bytes both
//!   ways (e.g. a browser WebSocket), and `end` from either side closes it.
//! - Each exchange has its own flow control ([`flow`]): data is sent only as far as the other
//!   side's window allows, and `window` gives credit back. So long-lived streams (SSE,
//!   WebSockets) and exchanges nobody reads don't hold up the rest.
//! - Messages that don't have to stay in order with an exchange's data (heads, `window`, `cancel`)
//!   go out before queued data, so a new request doesn't wait behind someone's download.
//! - `cancel` from the server means the browser went away.
//! - `replaced` tells a client that a newer connection took its name over; it shouldn't reconnect.

mod flow;

use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{
        Path, Request, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderName, HeaderValue, StatusCode},
    response::Response,
    routing::{delete, get},
};
use bytes::{BufMut, Bytes, BytesMut};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    sync::{Notify, mpsc, oneshot},
};

use self::flow::{Credit, Inbox, MAX_FRAME};
use base64::{Engine, prelude::BASE64_STANDARD};

use crate::{
    AppState,
    auth::Caller,
    error::ApiError,
    labels::{LabelQuery, Labels},
    packages::{self, Manifest},
};

/// The protocol's version. Version 2 added flow control.
const PROTOCOL: u32 = 2;
/// Data frames queued for the socket, from all exchanges. Few, so they take turns.
const DATA_QUEUE: usize = 8;
/// The client must say hello within this time after connecting.
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Pings keep idle tunnels alive through NATs and proxies, and show that the client is still there.
const PING_INTERVAL: Duration = Duration::from_secs(20);
/// A client that sends nothing (not even a pong) for this long is gone.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// Size of the in-memory pipe between the browser's upgraded connection and the tunnel.
const PIPE_SIZE: usize = 64 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Control {
    Hello {
        /// Missing from dev clients older than version 2.
        #[serde(default)]
        protocol: u32,
        manifest: serde_json::Value,
        /// The file at the manifest's `icon`, base64. Optional: without it the system shows a
        /// default icon. Older systems ignore it.
        #[serde(default)]
        icon: Option<String>,
    },
    Ready {
        protocol: u32,
        name: String,
        path: String,
    },
    Rejected {
        message: String,
    },
    /// Another dev client connected with the same name and took the tunnel over.
    Replaced,
    Request {
        id: u32,
        method: String,
        /// Path and query, with the `/pkg/<name>` prefix already stripped.
        uri: String,
        headers: Vec<(String, String)>,
        /// Whether body frames follow. False for bodiless requests and upgrades.
        body: bool,
    },
    Response {
        id: u32,
        status: u16,
        headers: Vec<(String, String)>,
    },
    End {
        id: u32,
    },
    Error {
        id: u32,
        message: String,
    },
    Cancel {
        id: u32,
    },
    /// The sender's consumer took `bytes` of the exchange's data: that much more may be sent.
    Window {
        id: u32,
        bytes: u32,
    },
}

impl Control {
    fn message(&self) -> Message {
        Message::Text(
            serde_json::to_string(self)
                .expect("control messages serialize")
                .into(),
        )
    }
}

fn data_frame(id: u32, data: &[u8]) -> Message {
    let mut frame = BytesMut::with_capacity(4 + data.len());
    frame.put_u32(id);
    frame.put_slice(data);
    Message::Binary(frame.freeze())
}

/// The connected tunnels by name.
#[derive(Default)]
pub struct Registry {
    tunnels: Mutex<HashMap<String, Arc<Tunnel>>>,
}

impl Registry {
    pub fn get(&self, name: &str) -> Option<Arc<Tunnel>> {
        self.tunnels.lock().unwrap().get(name).cloned()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.tunnels.lock().unwrap().contains_key(name)
    }

    /// Sorted by name.
    pub fn list(&self) -> Vec<Arc<Tunnel>> {
        let mut tunnels: Vec<_> = self.tunnels.lock().unwrap().values().cloned().collect();
        tunnels.sort_by(|a, b| a.info.name.cmp(&b.info.name));
        tunnels
    }

    /// Returns the tunnel it replaced.
    fn insert(&self, name: &str, tunnel: Arc<Tunnel>) -> Option<Arc<Tunnel>> {
        self.tunnels.lock().unwrap().insert(name.to_owned(), tunnel)
    }

    /// Removes the tunnel, unless a newer connection took the name over in the meantime.
    fn remove(&self, name: &str, tunnel: &Arc<Tunnel>) {
        let mut tunnels = self.tunnels.lock().unwrap();
        if tunnels
            .get(name)
            .is_some_and(|current| Arc::ptr_eq(current, tunnel))
        {
            tunnels.remove(name);
        }
    }
}

/// The response head the client sent for a request.
struct Head {
    status: u16,
    headers: Vec<(String, String)>,
}

/// An exchange waiting for its response, or streaming its response body.
struct Pending {
    head: Option<oneshot::Sender<Result<Head, String>>>,
    /// Unbounded, so delivering never waits: the window bounds it.
    data: mpsc::UnboundedSender<io::Result<Bytes>>,
    inbox: Arc<Inbox>,
    /// For the request body, or the browser's side of an upgraded connection.
    credit: Arc<Credit>,
}

/// A tunnel as the API lists it.
#[derive(Clone, Serialize)]
struct TunnelInfo {
    name: String,
    version: String,
    /// Who connected it: the user owning the API token, or a package.
    connected_by: String,
    connected_at: String,
    /// From the manifest.
    labels: Labels,
}

#[derive(Serialize)]
struct TunnelView {
    #[serde(flatten)]
    info: TunnelInfo,
    /// Requests waiting for or streaming a response, including open WebSockets.
    open_requests: usize,
}

/// Why the server ends a session.
#[derive(Clone, Copy, Debug)]
enum Stop {
    /// A newer connection took the name over.
    Replaced,
    /// Disconnected from the settings page.
    Disconnected,
}

/// A tunnel's icon, from `hello`.
pub struct Icon {
    pub data: Vec<u8>,
    pub content_type: &'static str,
}

/// Served for a tunnel whose client sent no icon.
pub const DEFAULT_ICON: &str = include_str!("default-icon.svg");

pub struct Tunnel {
    info: TunnelInfo,
    manifest: Manifest,
    icon: Option<Icon>,
    /// Messages that go out before queued data: heads, `window`, `cancel`, ...
    control: mpsc::UnboundedSender<Message>,
    /// Data frames, and the messages that must stay in order with them (`end`).
    data: mpsc::Sender<Message>,
    pending: Mutex<HashMap<u32, Pending>>,
    next_id: AtomicU32,
    stop: Notify,
    stop_reason: Mutex<Option<Stop>>,
}

impl Tunnel {
    fn new(
        info: TunnelInfo,
        manifest: Manifest,
        icon: Option<Icon>,
        control: mpsc::UnboundedSender<Message>,
        data: mpsc::Sender<Message>,
    ) -> Self {
        Self {
            info,
            manifest,
            icon,
            control,
            data,
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            stop: Notify::new(),
            stop_reason: Mutex::new(None),
        }
    }

    /// Ends the session, even while it's waiting for the client's next message.
    fn stop(&self, reason: Stop) {
        self.stop_reason.lock().unwrap().get_or_insert(reason);
        self.stop.notify_one();
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn icon(&self) -> Option<&Icon> {
        self.icon.as_ref()
    }

    pub fn connected_by(&self) -> &str {
        &self.info.connected_by
    }

    pub fn connected_at(&self) -> &str {
        &self.info.connected_at
    }

    /// Requests waiting for or streaming a response, including open WebSockets.
    pub fn open_requests(&self) -> usize {
        self.pending.lock().unwrap().len()
    }

    fn view(&self) -> TunnelView {
        TunnelView {
            info: self.info.clone(),
            open_requests: self.open_requests(),
        }
    }

    /// Sends the request through the tunnel. `uri` is the path and query the app sees.
    /// On a `101`, also returns the stream that carries the upgraded connection.
    pub async fn forward(
        self: &Arc<Self>,
        req: Request,
        uri: String,
        upgrade: bool,
    ) -> Result<(Response, Option<DuplexStream>), String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (head_tx, head_rx) = oneshot::channel();
        let (data_tx, data_rx) = mpsc::unbounded_channel();
        let inbox = Arc::new(Inbox::default());
        let credit = Arc::new(Credit::new());
        self.pending.lock().unwrap().insert(
            id,
            Pending {
                head: Some(head_tx),
                data: data_tx,
                inbox: Arc::clone(&inbox),
                credit: Arc::clone(&credit),
            },
        );
        // Cancels the exchange if this request is dropped meanwhile, e.g. the browser leaves.
        let consumer = Consumer {
            tunnel: Arc::clone(self),
            id,
            inbox,
        };

        let (parts, body) = req.into_parts();
        let has_body = !upgrade && !axum::body::HttpBody::is_end_stream(&body);
        let request = Control::Request {
            id,
            method: parts.method.to_string(),
            uri,
            headers: header_pairs(&parts.headers),
            body: has_body,
        };
        if self.control.send(request.message()).is_err() {
            return Err("the tunnel disconnected".into());
        }
        if has_body {
            tokio::spawn(Arc::clone(self).send_body(id, body, Arc::clone(&credit)));
        }

        let head = head_rx
            .await
            .map_err(|_| "the tunnel disconnected".to_owned())??;
        let mut response = Response::builder().status(head.status);
        for (name, value) in &head.headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::try_from(name.as_str()),
                HeaderValue::try_from(value.as_str()),
            ) {
                response = response.header(name, value);
            }
        }

        if head.status == StatusCode::SWITCHING_PROTOCOLS.as_u16() {
            let (proxy_side, tunnel_side) = tokio::io::duplex(PIPE_SIZE);
            tokio::spawn(Arc::clone(self).pipe(id, tunnel_side, data_rx, consumer, credit));
            let response = response
                .body(Body::empty())
                .map_err(|err| err.to_string())?;
            return Ok((response, Some(proxy_side)));
        }

        // Hyper asks for the next chunk once it took the last one, so that's when it's consumed.
        let stream = futures_util::stream::unfold(
            (data_rx, consumer),
            |(mut data_rx, consumer)| async move {
                let chunk = data_rx.recv().await?;
                if let Ok(chunk) = &chunk {
                    consumer.took(chunk.len());
                }
                Some((chunk, (data_rx, consumer)))
            },
        );
        let response = response
            .body(Body::from_stream(stream))
            .map_err(|err| err.to_string())?;
        Ok((response, None))
    }

    async fn send_body(self: Arc<Self>, id: u32, body: Body, credit: Arc<Credit>) {
        let mut stream = body.into_data_stream();
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(chunk) => {
                    if !self.send_data(id, &credit, &chunk).await {
                        return;
                    }
                }
                // The browser stopped sending; the app shouldn't wait for the rest.
                Err(_) => {
                    self.cancel(id);
                    return;
                }
            }
        }
        let _ = self.data.send(Control::End { id }.message()).await;
    }

    /// Sends data frames as far as the client's window allows. False once the exchange or the
    /// tunnel is over.
    async fn send_data(&self, id: u32, credit: &Credit, mut data: &[u8]) -> bool {
        while !data.is_empty() {
            let Some(bytes) = credit.take(data.len().min(MAX_FRAME)).await else {
                return false;
            };
            if self
                .data
                .send(data_frame(id, &data[..bytes]))
                .await
                .is_err()
            {
                return false;
            }
            data = &data[bytes..];
        }
        true
    }

    /// Carries an upgraded connection: bytes written by the proxy go out as data frames, data
    /// frames from the client are written back.
    async fn pipe(
        self: Arc<Self>,
        id: u32,
        stream: DuplexStream,
        mut data_rx: mpsc::UnboundedReceiver<io::Result<Bytes>>,
        consumer: Consumer,
        credit: Arc<Credit>,
    ) {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let upstream = async {
            let mut buf = vec![0; MAX_FRAME];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if !self.send_data(id, &credit, &buf[..read]).await {
                            break;
                        }
                    }
                }
            }
            // Also when the client ended its side first: its other half waits for this.
            let _ = self.data.send(Control::End { id }.message()).await;
        };
        let downstream = async {
            while let Some(Ok(chunk)) = data_rx.recv().await {
                if writer.write_all(&chunk).await.is_err() {
                    break;
                }
                consumer.took(chunk.len());
            }
            let _ = writer.shutdown().await;
        };
        tokio::join!(upstream, downstream);
        self.remove(id);
    }

    /// Handles a message from the client. Returns false when the connection should close.
    /// Never waits, so one exchange can't hold up the others.
    fn receive(&self, message: Message) -> bool {
        match message {
            Message::Binary(frame) if frame.len() >= 4 => {
                let id = u32::from_be_bytes(frame[..4].try_into().unwrap());
                let data = frame.slice(4..);
                // Gone, not listening anymore, or sent past its window: tell the client to stop.
                let delivered = self
                    .pending
                    .lock()
                    .unwrap()
                    .get(&id)
                    .is_some_and(|pending| {
                        pending.inbox.receive(data.len()) && pending.data.send(Ok(data)).is_ok()
                    });
                if !delivered {
                    self.cancel(id);
                }
            }
            Message::Text(text) => match serde_json::from_str(&text) {
                Ok(Control::Response {
                    id,
                    status,
                    headers,
                }) => {
                    let head = self
                        .pending
                        .lock()
                        .unwrap()
                        .get_mut(&id)
                        .and_then(|pending| pending.head.take());
                    let delivered =
                        head.is_some_and(|head| head.send(Ok(Head { status, headers })).is_ok());
                    if !delivered {
                        self.cancel(id);
                    }
                }
                Ok(Control::Window { id, bytes }) => {
                    if let Some(pending) = self.pending.lock().unwrap().get(&id) {
                        pending.credit.grant(bytes);
                    }
                }
                Ok(Control::End { id }) => {
                    // Dropping the sender ends the response body, or closes an upgraded connection.
                    if let Some(pending) = self.remove(id)
                        && let Some(head) = pending.head
                    {
                        let _ = head.send(Err("the app sent no response".into()));
                    }
                }
                Ok(Control::Error { id, message }) => {
                    if let Some(pending) = self.remove(id) {
                        match pending.head {
                            Some(head) => {
                                let _ = head.send(Err(message));
                            }
                            // Already streaming: abort the body, so the browser sees it's cut off.
                            None => {
                                let _ = pending.data.send(Err(io::Error::other(message)));
                            }
                        }
                    }
                }
                Ok(other) => tracing::debug!(?other, "unexpected tunnel message"),
                Err(err) => tracing::debug!(%err, "invalid tunnel message"),
            },
            Message::Close(_) => return false,
            _ => {}
        }
        true
    }

    /// Forgets the exchange, and stops sending its data.
    fn remove(&self, id: u32) -> Option<Pending> {
        let pending = self.pending.lock().unwrap().remove(&id)?;
        pending.credit.close();
        Some(pending)
    }

    fn cancel(&self, id: u32) {
        self.remove(id);
        let _ = self.control.send(Control::Cancel { id }.message());
    }

    /// Fails every exchange still in flight; their browsers get a 502 or a cut-off body.
    fn fail_all(&self) {
        for (_, pending) in self.pending.lock().unwrap().drain() {
            pending.credit.close();
            match pending.head {
                Some(head) => {
                    let _ = head.send(Err("the tunnel disconnected".into()));
                }
                None => {
                    let _ = pending
                        .data
                        .send(Err(io::Error::other("the tunnel disconnected")));
                }
            }
        }
    }
}

/// Whoever takes an exchange's data on the browser's side. Gives the client credit back as the data
/// is taken, and cancels the exchange when dropped before it's over (the browser left): the client
/// waits for credit then, so no more frames would come to notice it by.
struct Consumer {
    tunnel: Arc<Tunnel>,
    id: u32,
    inbox: Arc<Inbox>,
}

impl Consumer {
    fn took(&self, bytes: usize) {
        if let Some(bytes) = self.inbox.consume(bytes) {
            let window = Control::Window { id: self.id, bytes };
            let _ = self.tunnel.control.send(window.message());
        }
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        let pending = self.tunnel.pending.lock().unwrap().contains_key(&self.id);
        if pending {
            self.tunnel.cancel(self.id);
        }
    }
}

fn header_pairs(headers: &axum::http::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
        .collect()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/connect", get(connect))
        .route("/{name}", delete(disconnect))
}

/// Every connected tunnel, or those with the labels asked for, like the packages list.
async fn list(
    _caller: Caller,
    State(state): State<AppState>,
    labels: LabelQuery,
) -> Json<Vec<TunnelView>> {
    Json(
        state
            .tunnels
            .list()
            .iter()
            .filter(|tunnel| labels.matches(&tunnel.info.labels))
            .map(|tunnel| tunnel.view())
            .collect(),
    )
}

/// Drops the connection, e.g. when it's stuck. The dev client reconnects on its own if it's alive.
async fn disconnect(
    caller: Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    let tunnel = state.tunnels.get(&name).ok_or(ApiError::NotFound)?;
    // Removed right away, so it's gone from the list even if the session takes a moment to end.
    state.tunnels.remove(&name, &tunnel);
    tunnel.stop(Stop::Disconnected);
    tracing::info!(
        tunnel = name,
        by = %caller,
        "disconnecting dev tunnel"
    );
    Ok(StatusCode::NO_CONTENT)
}

/// Authenticated like any API call, typically with a personal API token.
async fn connect(caller: Caller, State(state): State<AppState>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| run(state, caller, socket))
}

async fn run(state: AppState, caller: Caller, mut socket: WebSocket) {
    let (manifest, icon) = match hello(&mut socket).await {
        Ok(hello) => hello,
        Err(message) => {
            tracing::info!(by = %caller, message, "rejected dev tunnel");
            let _ = socket.send(Control::Rejected { message }.message()).await;
            return;
        }
    };
    let name = manifest.name.clone();
    if state.packages.upstream(&name).is_some() {
        let message = format!(
            "a package named {name} is installed; tunnel the app under another name (NAME_PREFIX)"
        );
        tracing::info!(by = %caller, message, "rejected dev tunnel");
        let _ = socket.send(Control::Rejected { message }.message()).await;
        return;
    }

    let (control, mut control_rx) = mpsc::unbounded_channel();
    let (data, mut data_rx) = mpsc::channel(DATA_QUEUE);
    let info = TunnelInfo {
        name: name.clone(),
        version: manifest.version.clone(),
        connected_by: caller.name().to_owned(),
        connected_at: rfc3339(SystemTime::now()),
        labels: manifest.labels.clone(),
    };
    let tunnel = Arc::new(Tunnel::new(info, manifest.clone(), icon, control, data));
    // A restarted dev client may connect before the server noticed the old connection is gone.
    if let Some(previous) = state.tunnels.insert(&name, Arc::clone(&tunnel)) {
        previous.stop(Stop::Replaced);
    }
    let path = format!("/pkg/{name}/");
    tracing::info!(
        tunnel = name,
        by = %caller,
        version = manifest.version,
        "dev tunnel connected"
    );

    let (mut sink, mut stream) = socket.split();
    let _ = tunnel.control.send(
        Control::Ready {
            protocol: PROTOCOL,
            name: name.clone(),
            path,
        }
        .message(),
    );
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_INTERVAL);
        loop {
            let message = tokio::select! {
                biased;
                message = control_rx.recv() => match message {
                    Some(message) => message,
                    None => break,
                },
                _ = ping.tick() => Message::Ping(Bytes::new()),
                Some(message) = data_rx.recv() => message,
            };
            let closing = matches!(message, Message::Close(_));
            if sink.send(message).await.is_err() || closing {
                break;
            }
        }
    });

    let read = async {
        loop {
            match tokio::time::timeout(IDLE_TIMEOUT, stream.next()).await {
                Ok(Some(Ok(message))) => {
                    if !tunnel.receive(message) {
                        break;
                    }
                }
                Ok(_) => break,
                Err(_) => {
                    tracing::info!(tunnel = name, "dev tunnel timed out");
                    break;
                }
            }
        }
    };
    // Raced against the read loop rather than checked between messages, so a stop also works
    // while it waits for the client's next message.
    tokio::select! {
        _ = tunnel.stop.notified() => {}
        _ = read => {}
    }
    let stop = *tunnel.stop_reason.lock().unwrap();

    state.tunnels.remove(&name, &tunnel);
    tunnel.fail_all();
    // Close gracefully, but without waiting on a client that may be stuck or gone: the writer gets
    // two seconds.
    if matches!(stop, Some(Stop::Replaced)) {
        let _ = tunnel.control.send(Control::Replaced.message());
    }
    let _ = tunnel.control.send(Message::Close(None));
    let abort = writer.abort_handle();
    if tokio::time::timeout(Duration::from_secs(2), writer)
        .await
        .is_err()
    {
        abort.abort();
    }
    tracing::info!(tunnel = name, reason = ?stop, "dev tunnel disconnected");
}

/// `2026-11-10T08:30:00Z`: the format the rest of the API uses for timestamps.
fn rfc3339(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since the epoch (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem / 60 % 60,
        rem % 60
    )
}

/// Waits for the client's `hello` and validates the manifest and icon in it.
async fn hello(socket: &mut WebSocket) -> Result<(Manifest, Option<Icon>), String> {
    let message = tokio::time::timeout(HELLO_TIMEOUT, socket.recv())
        .await
        .map_err(|_| "expected a hello message".to_owned())?;
    let Some(Ok(Message::Text(text))) = message else {
        return Err("expected a hello message".into());
    };
    match serde_json::from_str(&text) {
        Ok(Control::Hello {
            protocol,
            manifest,
            icon,
        }) => {
            if protocol < PROTOCOL {
                return Err("this dev client is too old for the system; update it".into());
            }
            if protocol > PROTOCOL {
                return Err("this dev client is newer than the system; upgrade the system".into());
            }
            let manifest = Manifest::parse(&manifest.to_string())?;
            let icon = icon.map(|icon| parse_icon(&manifest, &icon)).transpose()?;
            Ok((manifest, icon))
        }
        _ => Err("expected a hello message".into()),
    }
}

/// Checked like a package's icon at install.
fn parse_icon(manifest: &Manifest, icon: &str) -> Result<Icon, String> {
    let content_type = packages::icon_type(&manifest.icon).ok_or_else(|| {
        format!(
            "unsupported icon type {:?}: use .svg, .png, .webp or .jpg",
            manifest.icon
        )
    })?;
    let data = BASE64_STANDARD
        .decode(icon)
        .map_err(|err| format!("invalid icon: {err}"))?;
    if data.len() as u64 > packages::MAX_ICON_SIZE {
        return Err(format!(
            "the icon is too large (max {} bytes)",
            packages::MAX_ICON_SIZE
        ));
    }
    Ok(Icon { data, content_type })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_are_checked_like_at_install() {
        let manifest = |icon: &str| {
            Manifest::parse(&format!(
                r#"{{"name":"app","version":"1","port":80,"icon":"{icon}"}}"#
            ))
            .unwrap()
        };
        let icon = parse_icon(&manifest("./icon.svg"), &BASE64_STANDARD.encode("<svg/>")).unwrap();
        assert_eq!(
            (icon.data.as_slice(), icon.content_type),
            (&b"<svg/>"[..], "image/svg+xml")
        );

        assert!(parse_icon(&manifest("icon.gif"), &BASE64_STANDARD.encode("GIF")).is_err());
        assert!(parse_icon(&manifest("icon.png"), "not base64!").is_err());
        let large = vec![0; packages::MAX_ICON_SIZE as usize + 1];
        assert!(parse_icon(&manifest("icon.png"), &BASE64_STANDARD.encode(large)).is_err());
    }

    #[test]
    fn control_messages_are_tagged_json() {
        let json = serde_json::to_value(Control::Request {
            id: 7,
            method: "GET".into(),
            uri: "/a?b".into(),
            headers: vec![("host".into(), "localhost".into())],
            body: false,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "request", "id": 7, "method": "GET", "uri": "/a?b",
                "headers": [["host", "localhost"]], "body": false
            })
        );
    }

    #[test]
    fn formats_rfc3339() {
        let at = |secs| rfc3339(UNIX_EPOCH + Duration::from_secs(secs));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_794_302_999), "2026-11-10T09:29:59Z");
    }

    #[test]
    fn data_frames_start_with_the_request_id() {
        let Message::Binary(frame) = data_frame(258, b"hi") else {
            panic!("not binary");
        };
        assert_eq!(&frame[..], &[0, 0, 1, 2, b'h', b'i']);
    }
}
