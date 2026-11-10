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
    flow::{Credit, Inbox, MAX_FRAME},
    protocol::{Control, PROTOCOL, data_frame, parse_data_frame},
};

pub type AppClient = Client<HttpConnector, BoxBody<Bytes, Infallible>>;

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// The server pings every 20 s; silence for this long means the connection is dead.
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// Data frames queued for the socket, from all exchanges. Few, so they take turns.
const DATA_QUEUE: usize = 8;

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
    let icon = config
        .read_icon(&manifest)
        .inspect_err(|err| tracing::warn!("{err}; the system shows a default icon"))
        .ok();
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
        .send(
            Control::Hello {
                protocol: PROTOCOL,
                manifest,
                icon,
            }
            .message(),
        )
        .await
        .map_err(|err| format!("connection lost: {err}"))?;
    let reply = tokio::time::timeout(HELLO_TIMEOUT, socket.next())
        .await
        .map_err(|_| "the server didn't answer".to_owned())?;
    let Some(Ok(Message::Text(reply))) = reply else {
        return Err("the server closed the connection".into());
    };
    match serde_json::from_str(&reply) {
        Ok(Control::Ready { protocol, .. }) if protocol < PROTOCOL => {
            return Err("the system is too old for this dev client; upgrade the system".into());
        }
        Ok(Control::Ready { protocol, .. }) if protocol > PROTOCOL => {
            return Err("the system is newer than this dev client; update it".into());
        }
        Ok(Control::Ready { name, path, .. }) => {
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
    let (control, mut control_rx) = mpsc::unbounded_channel::<Message>();
    let (data, mut data_rx) = mpsc::channel::<Message>(DATA_QUEUE);
    let writer = tokio::spawn(async move {
        loop {
            let message = tokio::select! {
                biased;
                Some(message) = control_rx.recv() => message,
                Some(message) = data_rx.recv() => message,
                else => break,
            };
            if sink.send(message).await.is_err() {
                break;
            }
        }
    });

    let session = Arc::new(Session {
        client: client.clone(),
        target: config.target.clone(),
        control,
        data,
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
            Ok(Some(Ok(message))) => session.receive(message),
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
    /// Messages that go out before queued data: heads, `window`, ...
    control: mpsc::UnboundedSender<Message>,
    /// Data frames, and the messages that must stay in order with them (`end`, `error`).
    data: mpsc::Sender<Message>,
    exchanges: Mutex<HashMap<u32, Exchange>>,
}

/// A request being served.
struct Exchange {
    /// Where body frames (or, after a 101, the upgraded connection's bytes) from the server go.
    /// Unbounded, so delivering never waits: the window bounds it. Dropped on `end`.
    data: Option<mpsc::UnboundedSender<Bytes>>,
    inbox: Arc<Inbox>,
    /// For the response body, or the app's side of an upgraded connection.
    credit: Arc<Credit>,
    task: AbortHandle,
}

impl Session {
    /// Handles a message from the server. Never waits, so one exchange can't hold up the others.
    fn receive(self: &Arc<Self>, message: Message) {
        match message {
            Message::Binary(frame) => {
                let Some((id, data)) = parse_data_frame(&frame) else {
                    return;
                };
                let mut exchanges = self.exchanges.lock().unwrap();
                let Some(exchange) = exchanges.get(&id) else {
                    return;
                };
                if !exchange.inbox.receive(data.len()) {
                    tracing::warn!("the server sent past a request's window, dropping the request");
                    if let Some(exchange) = exchanges.remove(&id) {
                        exchange.task.abort();
                    }
                    let message = "sent past the window".to_owned();
                    let _ = self.control.send(Control::Error { id, message }.message());
                    return;
                }
                if let Some(sender) = &exchange.data {
                    let _ = sender.send(data);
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
                    let (data, data_rx) = mpsc::unbounded_channel();
                    let inbox = Arc::new(Inbox::default());
                    let credit = Arc::new(Credit::new());
                    let consumer = Consumer {
                        id,
                        inbox: Arc::clone(&inbox),
                        control: self.control.clone(),
                    };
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
                        consumer,
                        Arc::clone(&credit),
                    ));
                    exchanges.insert(
                        id,
                        Exchange {
                            data: Some(data),
                            inbox,
                            credit,
                            task: task.abort_handle(),
                        },
                    );
                }
                Ok(Control::Window { id, bytes }) => {
                    if let Some(exchange) = self.exchanges.lock().unwrap().get(&id) {
                        exchange.credit.grant(bytes);
                    }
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
        data_rx: mpsc::UnboundedReceiver<Bytes>,
        consumer: Consumer,
        credit: Arc<Credit>,
    ) {
        let method = head.method.clone();
        let uri = head.uri.clone();
        match self
            .forward(id, head, body, data_rx, consumer, &credit)
            .await
        {
            Ok(status) => tracing::debug!(method, uri, status, "served"),
            Err(message) => {
                tracing::warn!(method, uri, message, "request failed");
                let _ = self
                    .data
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
        data_rx: mpsc::UnboundedReceiver<Bytes>,
        consumer: Consumer,
        credit: &Credit,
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
        let (request_body, upgrade) = if body {
            (channel_body(data_rx, consumer), None)
        } else {
            (Empty::new().boxed(), Some((data_rx, consumer)))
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
        self.control
            .send(
                Control::Response {
                    id,
                    status: status.as_u16(),
                    headers,
                }
                .message(),
            )
            .map_err(|_| "the tunnel closed".to_owned())?;

        if status == StatusCode::SWITCHING_PROTOCOLS {
            let (data_rx, consumer) =
                upgrade.ok_or("the app switched protocols on a request with a body")?;
            let upgraded = hyper::upgrade::on(&mut response)
                .await
                .map_err(|err| format!("upgrade failed: {err}"))?;
            self.pipe(id, TokioIo::new(upgraded), data_rx, consumer, credit)
                .await;
            return Ok(status.as_u16());
        }

        let mut body = response.into_body();
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|err| format!("the app's response failed: {err}"))?;
            if let Ok(data) = frame.into_data() {
                self.send_data(id, credit, &data).await?;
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
        mut data_rx: mpsc::UnboundedReceiver<Bytes>,
        consumer: Consumer,
        credit: &Credit,
    ) {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let upstream = async {
            let mut buf = vec![0; MAX_FRAME];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        if self.send_data(id, credit, &buf[..read]).await.is_err() {
                            break;
                        }
                    }
                }
            }
            // Also when the server ended its side first: its other half waits for this.
            let _ = self.send(Control::End { id }.message()).await;
        };
        let downstream = async {
            while let Some(chunk) = data_rx.recv().await {
                if writer.write_all(&chunk).await.is_err() {
                    break;
                }
                consumer.took(chunk.len());
            }
            let _ = writer.shutdown().await;
        };
        tokio::join!(upstream, downstream);
    }

    /// Sends data frames as far as the server's window allows.
    async fn send_data(&self, id: u32, credit: &Credit, mut data: &[u8]) -> Result<(), String> {
        while !data.is_empty() {
            let bytes = credit
                .take(data.len().min(MAX_FRAME))
                .await
                .ok_or("the request was cancelled")?;
            self.send(data_frame(id, &data[..bytes])).await?;
            data = &data[bytes..];
        }
        Ok(())
    }

    /// Queues a message that stays in order with the data frames.
    async fn send(&self, message: Message) -> Result<(), String> {
        self.data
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

/// A request body fed by the server's data frames; it ends when the server sends `end`. Hyper asks
/// for the next chunk once it took the last one, so that's when it's consumed.
fn channel_body(
    data_rx: mpsc::UnboundedReceiver<Bytes>,
    consumer: Consumer,
) -> BoxBody<Bytes, Infallible> {
    let frames =
        futures_util::stream::unfold((data_rx, consumer), |(mut data_rx, consumer)| async move {
            let chunk = data_rx.recv().await?;
            consumer.took(chunk.len());
            Some((Ok(Frame::data(chunk)), (data_rx, consumer)))
        });
    BodyExt::boxed(StreamBody::new(frames))
}

/// Gives an exchange's credit back to the server as the app takes its data.
struct Consumer {
    id: u32,
    inbox: Arc<Inbox>,
    control: mpsc::UnboundedSender<Message>,
}

impl Consumer {
    fn took(&self, bytes: usize) {
        if let Some(bytes) = self.inbox.consume(bytes) {
            let _ = self
                .control
                .send(Control::Window { id: self.id, bytes }.message());
        }
    }
}
