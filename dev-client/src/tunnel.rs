//! One tunnel session: connect, say hello, then serve the server's requests from the app until the
//! connection drops.

use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Empty, StreamBody, combinators::BoxBody};
use hyper::{
    Request, StatusCode, Uri, Version,
    body::Frame,
    header::{AUTHORIZATION, HeaderValue},
};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::{TokioExecutor, TokioIo},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
    task::AbortHandle,
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{self, Message, client::IntoClientRequest},
};

use crate::{
    config::Config,
    protocol::{Control, data_frame, parse_data_frame},
};

pub type AppClient = Client<HttpConnector, BoxBody<Bytes, Infallible>>;

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// The server pings every 20 s; silence for this long means the connection is dead.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

pub fn app_client() -> AppClient {
    let mut connector = HttpConnector::new();
    connector.set_connect_timeout(Some(Duration::from_secs(5)));
    Client::builder(TokioExecutor::new()).build(connector)
}

/// How an established tunnel ended.
pub enum Ended {
    Closed,
    /// Another dev client took the name over.
    Replaced,
}

/// Connects and serves the tunnel until it ends. `Err` if it couldn't be established.
pub async fn run(config: &Config, client: &AppClient) -> Result<Ended, String> {
    let manifest = config.read_manifest()?;
    let url = config.tunnel_url();
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|err| format!("invalid BRXSYS_SERVER: {err}"))?;
    let authorization = HeaderValue::from_str(&format!("Bearer {}", config.token))
        .map_err(|_| "BRXSYS_API_TOKEN contains invalid characters".to_owned())?;
    request.headers_mut().insert(AUTHORIZATION, authorization);

    let (mut socket, _) = connect_async(request).await.map_err(|err| match err {
        tungstenite::Error::Http(response) if response.status() == StatusCode::UNAUTHORIZED => {
            "the server rejected BRXSYS_API_TOKEN".to_owned()
        }
        err => format!("can't connect to {url}: {err}"),
    })?;

    socket
        .send(Control::Hello { manifest }.message())
        .await
        .map_err(|err| format!("connection lost: {err}"))?;
    let reply = tokio::time::timeout(HELLO_TIMEOUT, socket.next())
        .await
        .map_err(|_| "the server didn't answer".to_owned())?;
    let Some(Ok(Message::Text(reply))) = reply else {
        return Err("the server closed the connection".into());
    };
    match serde_json::from_str(&reply) {
        Ok(Control::Ready { name, path }) => {
            tracing::info!(
                name,
                url = format!("{}{path}", config.server),
                target = config.target,
                "tunnel ready"
            );
        }
        Ok(Control::Rejected { message }) => return Err(format!("tunnel rejected: {message}")),
        _ => return Err(format!("unexpected reply from the server: {reply}")),
    }

    let (mut sink, mut stream) = socket.split();
    let (outgoing, mut outgoing_rx) = mpsc::channel::<Message>(64);
    let writer = tokio::spawn(async move {
        while let Some(message) = outgoing_rx.recv().await {
            if sink.send(message).await.is_err() {
                break;
            }
        }
    });

    let session = Arc::new(Session {
        client: client.clone(),
        target: config.target.clone(),
        outgoing,
        exchanges: Mutex::new(HashMap::new()),
    });
    let mut ended = Ended::Closed;
    loop {
        match tokio::time::timeout(IDLE_TIMEOUT, stream.next()).await {
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break,
            Ok(Some(Ok(Message::Text(text))))
                if matches!(serde_json::from_str(&text), Ok(Control::Replaced)) =>
            {
                ended = Ended::Replaced;
                break;
            }
            Ok(Some(Ok(message))) => session.receive(message).await,
            Ok(Some(Err(err))) => {
                tracing::warn!(%err, "tunnel connection failed");
                break;
            }
            Err(_) => {
                tracing::warn!("the server stopped responding");
                break;
            }
        }
    }

    for (_, exchange) in session.exchanges.lock().unwrap().drain() {
        exchange.task.abort();
    }
    writer.abort();
    Ok(ended)
}

struct Session {
    client: AppClient,
    target: String,
    outgoing: mpsc::Sender<Message>,
    exchanges: Mutex<HashMap<u32, Exchange>>,
}

/// A request being served.
struct Exchange {
    /// Where body frames (or, after a 101, the upgraded connection's bytes) from the server go.
    /// Dropped on `end`.
    data: Option<mpsc::Sender<Bytes>>,
    task: AbortHandle,
}

impl Session {
    async fn receive(self: &Arc<Self>, message: Message) {
        match message {
            Message::Binary(frame) => {
                let Some((id, data)) = parse_data_frame(&frame) else {
                    return;
                };
                let sender = self
                    .exchanges
                    .lock()
                    .unwrap()
                    .get(&id)
                    .and_then(|exchange| exchange.data.clone());
                if let Some(sender) = sender {
                    let _ = sender.send(data).await;
                }
            }
            Message::Text(text) => match serde_json::from_str(&text) {
                Ok(Control::Request {
                    id,
                    method,
                    uri,
                    headers,
                    body,
                }) => {
                    let (data, data_rx) = mpsc::channel(32);
                    // Locked across the spawn, so the task can't finish and remove its entry
                    // before it's inserted.
                    let mut exchanges = self.exchanges.lock().unwrap();
                    let task = tokio::spawn(Arc::clone(self).serve(
                        id,
                        RequestHead {
                            method,
                            uri,
                            headers,
                        },
                        body,
                        data_rx,
                    ));
                    exchanges.insert(
                        id,
                        Exchange {
                            data: Some(data),
                            task: task.abort_handle(),
                        },
                    );
                }
                Ok(Control::End { id }) => {
                    if let Some(exchange) = self.exchanges.lock().unwrap().get_mut(&id) {
                        exchange.data = None;
                    }
                }
                Ok(Control::Cancel { id }) => {
                    if let Some(exchange) = self.exchanges.lock().unwrap().remove(&id) {
                        exchange.task.abort();
                    }
                }
                Ok(other) => tracing::debug!(?other, "unexpected tunnel message"),
                Err(err) => tracing::debug!(%err, "invalid tunnel message"),
            },
            _ => {}
        }
    }

    async fn serve(
        self: Arc<Self>,
        id: u32,
        head: RequestHead,
        body: bool,
        data_rx: mpsc::Receiver<Bytes>,
    ) {
        let method = head.method.clone();
        let uri = head.uri.clone();
        match self.forward(id, head, body, data_rx).await {
            Ok(status) => tracing::debug!(method, uri, status, "served"),
            Err(message) => {
                tracing::warn!(method, uri, message, "request failed");
                let _ = self
                    .outgoing
                    .send(Control::Error { id, message }.message())
                    .await;
            }
        }
        self.exchanges.lock().unwrap().remove(&id);
    }

    /// Sends the request to the app and streams its response back. Returns the status.
    async fn forward(
        &self,
        id: u32,
        head: RequestHead,
        body: bool,
        data_rx: mpsc::Receiver<Bytes>,
    ) -> Result<u16, String> {
        let uri: Uri = format!("{}{}", self.target, head.uri)
            .parse()
            .map_err(|err| format!("invalid request URI: {err}"))?;
        let mut request = Request::builder()
            .method(head.method.as_str())
            .uri(uri)
            .version(Version::HTTP_11);
        for (name, value) in &head.headers {
            request = request.header(name, value);
        }
        // Without a request body, the channel is kept for an upgraded connection.
        let (request_body, data_rx) = if body {
            (channel_body(data_rx), None)
        } else {
            (Empty::new().boxed(), Some(data_rx))
        };
        let request = request
            .body(request_body)
            .map_err(|err| format!("invalid request: {err}"))?;

        let mut response = self
            .client
            .request(request)
            .await
            .map_err(|err| format!("the app is unreachable at {}: {err}", self.target))?;
        let status = response.status();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
            .collect();
        self.send(
            Control::Response {
                id,
                status: status.as_u16(),
                headers,
            }
            .message(),
        )
        .await?;

        if status == StatusCode::SWITCHING_PROTOCOLS {
            let data_rx = data_rx.ok_or("the app switched protocols on a request with a body")?;
            let upgraded = hyper::upgrade::on(&mut response)
                .await
                .map_err(|err| format!("upgrade failed: {err}"))?;
            self.pipe(id, TokioIo::new(upgraded), data_rx).await;
            return Ok(status.as_u16());
        }

        let mut body = response.into_body();
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|err| format!("the app's response failed: {err}"))?;
            if let Ok(data) = frame.into_data()
                && !data.is_empty()
            {
                self.send(data_frame(id, &data)).await?;
            }
        }
        self.send(Control::End { id }.message()).await?;
        Ok(status.as_u16())
    }

    /// Carries an upgraded connection: the app's bytes go out as data frames, data frames from the
    /// server are written to the app.
    async fn pipe(
        &self,
        id: u32,
        stream: impl AsyncRead + AsyncWrite,
        mut data_rx: mpsc::Receiver<Bytes>,
    ) {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let upstream = async {
            let mut buf = vec![0; 16 * 1024];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if self.send(data_frame(id, &buf[..read])).await.is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = self.send(Control::End { id }.message()).await;
        };
        let downstream = async {
            while let Some(chunk) = data_rx.recv().await {
                if writer.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = writer.shutdown().await;
        };
        tokio::join!(upstream, downstream);
    }

    async fn send(&self, message: Message) -> Result<(), String> {
        self.outgoing
            .send(message)
            .await
            .map_err(|_| "the tunnel closed".to_owned())
    }
}

struct RequestHead {
    method: String,
    uri: String,
    headers: Vec<(String, String)>,
}

/// A request body fed by the server's data frames; it ends when the server sends `end`.
fn channel_body(data_rx: mpsc::Receiver<Bytes>) -> BoxBody<Bytes, Infallible> {
    let frames = futures_util::stream::unfold(data_rx, |mut data_rx| async move {
        let chunk = data_rx.recv().await?;
        Some((Ok(Frame::data(chunk)), data_rx))
    });
    BodyExt::boxed(StreamBody::new(frames))
}
