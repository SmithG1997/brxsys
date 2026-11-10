//! The Incus daemon in this container, over its REST API on the unix socket
//! (`$INCUS_DIR/unix.socket`). Answers come wrapped: `{"type": "sync", "metadata": ...}`, or
//! `{"type": "error", "error": "..."}`.

use std::path::PathBuf;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::{Request, header::HOST};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::UnixStream;

#[derive(Clone)]
pub struct Incus {
    socket: PathBuf,
}

impl Incus {
    pub fn new(socket: PathBuf) -> Self {
        Self { socket }
    }

    /// `GET` an API path, e.g. `/1.0`; returns its `metadata`.
    pub async fn get(&self, path: &str) -> Result<Value, String> {
        let stream = UnixStream::connect(&self.socket)
            .await
            .map_err(|err| format!("Incus isn't running ({}: {err})", self.socket.display()))?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|err| format!("couldn't talk to Incus: {err}"))?;
        tokio::spawn(connection);

        let request = Request::get(path)
            .header(HOST, "incus")
            .body(Empty::<Bytes>::new())
            .expect("a valid request");
        let response = sender
            .send_request(request)
            .await
            .map_err(|err| format!("couldn't talk to Incus: {err}"))?;
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|err| format!("couldn't read Incus' answer: {err}"))?
            .to_bytes();
        let answer: Value = serde_json::from_slice(&body)
            .map_err(|err| format!("Incus answered something else: {err}"))?;
        match answer["type"].as_str() {
            Some("error") => Err(answer["error"]
                .as_str()
                .unwrap_or("unknown error")
                .to_owned()),
            _ => Ok(answer["metadata"].clone()),
        }
    }
}
