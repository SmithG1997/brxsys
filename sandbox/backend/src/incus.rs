//! The Incus daemon in this container, over its REST API on the unix socket
//! (`$INCUS_DIR/unix.socket`). Answers come wrapped: `{"type": "sync", "metadata": ...}`,
//! `{"type": "async", "operation": "/1.0/operations/<id>", "metadata": <the operation>}` for work
//! that goes on in the background, or `{"type": "error", "error_code": 404, "error": "..."}`.

use std::{fmt, path::PathBuf};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    Method, Request,
    header::{CONTENT_TYPE, HOST},
};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::UnixStream;
use tokio_tungstenite::WebSocketStream;

#[derive(Clone)]
pub struct Incus {
    socket: PathBuf,
}

/// What went wrong, with the HTTP status Incus gave it (502 when Incus couldn't be reached).
#[derive(Debug)]
pub struct Error {
    pub status: u16,
    pub message: String,
}

impl Error {
    fn unreachable(message: String) -> Self {
        Self {
            status: 502,
            message,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

pub enum Answer {
    Sync(Value),
    /// Work going on in the background: its path, and the operation as it started.
    Async {
        operation: String,
        metadata: Value,
    },
}

impl Incus {
    pub fn new(socket: PathBuf) -> Self {
        Self { socket }
    }

    async fn connect(&self) -> Result<UnixStream, Error> {
        UnixStream::connect(&self.socket).await.map_err(|err| {
            Error::unreachable(format!(
                "Incus isn't running ({}: {err})",
                self.socket.display()
            ))
        })
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Answer, Error> {
        let stream = self.connect().await?;
        let talk = |err: hyper::Error| Error::unreachable(format!("couldn't talk to Incus: {err}"));
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(talk)?;
        tokio::spawn(connection);

        let body = body.map(|body| body.to_string()).unwrap_or_default();
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(HOST, "incus")
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(body)))
            .expect("a valid request");
        let response = sender.send_request(request).await.map_err(talk)?;
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|err| Error::unreachable(format!("couldn't read Incus' answer: {err}")))?
            .to_bytes();
        let answer: Value = serde_json::from_slice(&body)
            .map_err(|err| Error::unreachable(format!("Incus answered something else: {err}")))?;
        match answer["type"].as_str() {
            Some("error") => Err(Error {
                status: answer["error_code"]
                    .as_u64()
                    .map_or(500, |code| code as u16),
                message: answer["error"]
                    .as_str()
                    .unwrap_or("unknown error")
                    .to_owned(),
            }),
            Some("async") => Ok(Answer::Async {
                operation: answer["operation"].as_str().unwrap_or_default().to_owned(),
                metadata: answer["metadata"].clone(),
            }),
            _ => Ok(Answer::Sync(answer["metadata"].clone())),
        }
    }

    /// `GET` an API path, e.g. `/1.0`; returns its `metadata`.
    pub async fn get(&self, path: &str) -> Result<Value, Error> {
        match self.request(Method::GET, path, None).await? {
            Answer::Sync(metadata) | Answer::Async { metadata, .. } => Ok(metadata),
        }
    }

    /// Sends a request and, if it starts an operation, waits for it to end. Returns the answer's or
    /// the operation's metadata.
    pub async fn run(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        match self.request(method, path, body).await? {
            Answer::Sync(metadata) => Ok(metadata),
            Answer::Async { operation, .. } => self.wait(&operation).await,
        }
    }

    /// Waits for an operation to end; returns its metadata, or its error.
    pub async fn wait(&self, operation: &str) -> Result<Value, Error> {
        let operation = self.get(&format!("{operation}/wait?timeout=-1")).await?;
        match operation["status"].as_str() {
            Some("Success") => Ok(operation["metadata"].clone()),
            _ => Err(Error {
                status: 500,
                message: operation["err"]
                    .as_str()
                    .filter(|err| !err.is_empty())
                    .unwrap_or("it failed")
                    .to_owned(),
            }),
        }
    }

    /// One of an operation's websockets, e.g. an exec's input and output.
    pub async fn websocket(
        &self,
        operation: &str,
        secret: &str,
    ) -> Result<WebSocketStream<UnixStream>, Error> {
        let stream = self.connect().await?;
        let url = format!("ws://incus{operation}/websocket?secret={secret}");
        let (socket, _) = tokio_tungstenite::client_async(url, stream)
            .await
            .map_err(|err| Error::unreachable(format!("couldn't connect to Incus: {err}")))?;
        Ok(socket)
    }
}
