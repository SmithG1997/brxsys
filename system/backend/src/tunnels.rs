//! Dev tunnels: a dev client (see `dev-client/` in the repo) connects a WebSocket, sends the app's
//! manifest, and the app is served at `/pkg/<name>/` for as long as the socket stays open. There is
//! nothing to create or delete: the connection is the tunnel.
//!
//! Protocol, over one WebSocket (keep in sync with `dev-client/src/protocol.rs`):
//! - Text frames are JSON control messages ([`Control`]). The client starts with `hello`, the
//!   server answers `ready` or `rejected`.
//! - Many HTTP exchanges share the socket, each with a request id. The server sends `request`,
//!   the client answers `response` (or `error` if the app can't be reached).
//! - Bodies travel as binary frames: a 4-byte big-endian request id, then the bytes. `end` closes
//!   a body. After a `101` response, binary frames carry the upgraded connection's raw bytes both
//!   ways (e.g. a browser WebSocket), and `end` from either side closes it.
//! - `cancel` from the server means the browser went away.
//! - `replaced` tells a client that a newer connection took its name over; it shouldn't reconnect.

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

use crate::{AppState, auth::Caller, error::ApiError, packages::Manifest};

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
        manifest: serde_json::Value,
    },
    Ready {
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

    fn list(&self) -> Vec<Arc<Tunnel>> {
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
    data: mpsc::Sender<io::Result<Bytes>>,
}

/// A tunnel as the API lists it.
#[derive(Clone, Serialize)]
struct TunnelInfo {
    name: String,
    version: String,
    /// Who connected it: the user owning the API token, or a package.
    connected_by: String,
    connected_at: String,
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

pub struct Tunnel {
    info: TunnelInfo,
    outgoing: mpsc::Sender<Message>,
    pending: Mutex<HashMap<u32, Pending>>,
    next_id: AtomicU32,
    stop: Notify,
    stop_reason: Mutex<Option<Stop>>,
}

impl Tunnel {
    fn new(info: TunnelInfo, outgoing: mpsc::Sender<Message>) -> Self {
        Self {
            info,
            outgoing,
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            stop: Notify::new(),
            stop_reason: Mutex::new(None),
        }
    }

    /// Ends the session, even if it's stuck delivering to a slow browser.
    fn stop(&self, reason: Stop) {
        self.stop_reason.lock().unwrap().get_or_insert(reason);
        self.stop.notify_one();
    }

    fn view(&self) -> TunnelView {
        TunnelView {
            info: self.info.clone(),
            open_requests: self.pending.lock().unwrap().len(),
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
        let (data_tx, data_rx) = mpsc::channel(32);
        self.pending.lock().unwrap().insert(
            id,
            Pending {
                head: Some(head_tx),
                data: data_tx,
            },
        );

        let (parts, body) = req.into_parts();
        let has_body = !upgrade && !axum::body::HttpBody::is_end_stream(&body);
        let request = Control::Request {
            id,
            method: parts.method.to_string(),
            uri,
            headers: header_pairs(&parts.headers),
            body: has_body,
        };
        if self.outgoing.send(request.message()).await.is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("the tunnel disconnected".into());
        }
        if has_body {
            tokio::spawn(Arc::clone(self).send_body(id, body));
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
            tokio::spawn(Arc::clone(self).pipe(id, tunnel_side, data_rx));
            let response = response
                .body(Body::empty())
                .map_err(|err| err.to_string())?;
            return Ok((response, Some(proxy_side)));
        }

        let stream = futures_util::stream::unfold(data_rx, |mut data_rx| async move {
            data_rx.recv().await.map(|chunk| (chunk, data_rx))
        });
        let response = response
            .body(Body::from_stream(stream))
            .map_err(|err| err.to_string())?;
        Ok((response, None))
    }

    async fn send_body(self: Arc<Self>, id: u32, body: Body) {
        let mut stream = body.into_data_stream();
        while let Some(chunk) = stream.next().await {
            let message = match chunk {
                Ok(chunk) => data_frame(id, &chunk),
                // The browser stopped sending; the app shouldn't wait for the rest.
                Err(_) => Control::Cancel { id }.message(),
            };
            let cancelled = matches!(message, Message::Text(_));
            if self.outgoing.send(message).await.is_err() || cancelled {
                return;
            }
        }
        let _ = self.outgoing.send(Control::End { id }.message()).await;
    }

    /// Carries an upgraded connection: bytes written by the proxy go out as data frames, data
    /// frames from the client are written back.
    async fn pipe(
        self: Arc<Self>,
        id: u32,
        stream: DuplexStream,
        mut data_rx: mpsc::Receiver<io::Result<Bytes>>,
    ) {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let outgoing = self.outgoing.clone();
        let upstream = async move {
            let mut buf = vec![0; 16 * 1024];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if outgoing.send(data_frame(id, &buf[..read])).await.is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = outgoing.send(Control::End { id }.message()).await;
        };
        let downstream = async move {
            while let Some(Ok(chunk)) = data_rx.recv().await {
                if writer.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = writer.shutdown().await;
        };
        tokio::join!(upstream, downstream);
        self.pending.lock().unwrap().remove(&id);
    }

    /// Handles a message from the client. Returns false when the connection should close.
    async fn receive(&self, message: Message) -> bool {
        match message {
            Message::Binary(frame) if frame.len() >= 4 => {
                let id = u32::from_be_bytes(frame[..4].try_into().unwrap());
                let data = self
                    .pending
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map(|pending| pending.data.clone());
                // Gone or not listening anymore: the browser left, so tell the client to stop.
                let delivered = match data {
                    Some(data) => data.send(Ok(frame.slice(4..))).await.is_ok(),
                    None => false,
                };
                if !delivered {
                    self.cancel(id).await;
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
                        self.cancel(id).await;
                    }
                }
                Ok(Control::End { id }) => {
                    // Dropping the sender ends the response body, or closes an upgraded connection.
                    if let Some(pending) = self.pending.lock().unwrap().remove(&id)
                        && let Some(head) = pending.head
                    {
                        let _ = head.send(Err("the app sent no response".into()));
                    }
                }
                Ok(Control::Error { id, message }) => {
                    if let Some(pending) = self.pending.lock().unwrap().remove(&id) {
                        match pending.head {
                            Some(head) => {
                                let _ = head.send(Err(message));
                            }
                            // Already streaming: abort the body, so the browser sees it's cut off.
                            None => {
                                let _ = pending.data.try_send(Err(io::Error::other(message)));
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

    async fn cancel(&self, id: u32) {
        self.pending.lock().unwrap().remove(&id);
        let _ = self.outgoing.send(Control::Cancel { id }.message()).await;
    }

    /// Fails every exchange still in flight; their browsers get a 502 or a cut-off body.
    fn fail_all(&self) {
        for (_, pending) in self.pending.lock().unwrap().drain() {
            match pending.head {
                Some(head) => {
                    let _ = head.send(Err("the tunnel disconnected".into()));
                }
                None => {
                    let _ = pending
                        .data
                        .try_send(Err(io::Error::other("the tunnel disconnected")));
                }
            }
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

async fn list(_caller: Caller, State(state): State<AppState>) -> Json<Vec<TunnelView>> {
    Json(
        state
            .tunnels
            .list()
            .iter()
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
    let manifest = match hello(&mut socket).await {
        Ok(manifest) => manifest,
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

    let (outgoing, mut outgoing_rx) = mpsc::channel(64);
    let info = TunnelInfo {
        name: name.clone(),
        version: manifest.version.clone(),
        connected_by: caller.name().to_owned(),
        connected_at: rfc3339(SystemTime::now()),
    };
    let tunnel = Arc::new(Tunnel::new(info, outgoing));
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
    let _ = tunnel
        .outgoing
        .send(
            Control::Ready {
                name: name.clone(),
                path,
            }
            .message(),
        )
        .await;
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_INTERVAL);
        loop {
            let message = tokio::select! {
                message = outgoing_rx.recv() => match message {
                    Some(message) => message,
                    None => break,
                },
                _ = ping.tick() => Message::Ping(Bytes::new()),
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
                    if !tunnel.receive(message).await {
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
    // Raced against the whole read loop rather than checked between messages, so a stop also
    // works while delivering a message is stuck on a slow browser.
    tokio::select! {
        _ = tunnel.stop.notified() => {}
        _ = read => {}
    }
    let stop = *tunnel.stop_reason.lock().unwrap();

    state.tunnels.remove(&name, &tunnel);
    tunnel.fail_all();
    // Close gracefully, but without waiting on a client that may be stuck or gone: try_send never
    // blocks, and the writer gets two seconds.
    if matches!(stop, Some(Stop::Replaced)) {
        let _ = tunnel.outgoing.try_send(Control::Replaced.message());
    }
    let _ = tunnel.outgoing.try_send(Message::Close(None));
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

/// Waits for the client's `hello` and validates the manifest in it.
async fn hello(socket: &mut WebSocket) -> Result<Manifest, String> {
    let message = tokio::time::timeout(HELLO_TIMEOUT, socket.recv())
        .await
        .map_err(|_| "expected a hello message".to_owned())?;
    let Some(Ok(Message::Text(text))) = message else {
        return Err("expected a hello message".into());
    };
    match serde_json::from_str(&text) {
        Ok(Control::Hello { manifest }) => Manifest::parse(&manifest.to_string()),
        _ => Err("expected a hello message".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
