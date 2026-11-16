//! The Incus daemon in this container, over its REST API on the unix socket
//! (`$INCUS_DIR/unix.socket`). Answers come wrapped: `{"type": "sync", "metadata": ...}`,
//! `{"type": "async", "operation": "/1.0/operations/<id>", "metadata": <the operation>}` for work
//! that goes on in the background, or `{"type": "error", "error_code": 404, "error": "..."}`.

use std::{fmt, path::PathBuf};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::Incoming,
    header::{CONTENT_LENGTH, CONTENT_TYPE, HOST},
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

    /// One request as it is; its answer, whose body is still to be read.
    async fn open(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, String)],
        body: Bytes,
    ) -> Result<Response<Incoming>, Error> {
        let stream = self.connect().await?;
        let talk = |err: hyper::Error| Error::unreachable(format!("couldn't talk to Incus: {err}"));
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(talk)?;
        tokio::spawn(connection);

        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(HOST, "incus");
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let request = request
            .body(Full::new(body))
            .map_err(|err| Error::unreachable(format!("couldn't make the request: {err}")))?;
        sender.send_request(request).await.map_err(talk)
    }

    /// One request as it is; its answer's status, headers and body.
    async fn send(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, String)],
        body: Bytes,
    ) -> Result<(StatusCode, HeaderMap, Bytes), Error> {
        let response = self.open(method, path, headers, body).await?;
        let (parts, body) = response.into_parts();
        let body = body
            .collect()
            .await
            .map_err(|err| Error::unreachable(format!("couldn't read Incus' answer: {err}")))?
            .to_bytes();
        Ok((parts.status, parts.headers, body))
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Answer, Error> {
        let body = body.map(|body| body.to_string()).unwrap_or_default();
        let json = [(CONTENT_TYPE.as_str(), "application/json".to_owned())];
        let (_, _, body) = self.send(method, path, &json, Bytes::from(body)).await?;
        let answer: Value = serde_json::from_slice(&body)
            .map_err(|err| Error::unreachable(format!("Incus answered something else: {err}")))?;
        answer_of(&answer)
    }

    /// A file in an instance (through its agent, in a VM): its contents, or a directory's entries.
    pub async fn read_file(&self, instance: &str, path: &str) -> Result<Entry, Error> {
        self.read_file_up_to(instance, path, u64::MAX).await
    }

    /// Like `read_file`, but a file of more than `max` bytes is only measured: `Entry::TooBig`.
    pub async fn read_file_up_to(
        &self,
        instance: &str,
        path: &str,
        max: u64,
    ) -> Result<Entry, Error> {
        let url = files_url(instance, path);
        let response = self.open(Method::GET, &url, &[], Bytes::new()).await?;
        let (parts, body) = response.into_parts();
        let (status, headers) = (parts.status, parts.headers);
        let is_file = status.is_success()
            && headers
                .get("x-incus-type")
                .is_some_and(|kind| kind.as_bytes() == b"file");
        let header = |name: &str| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        let number = |name: &str, radix| u32::from_str_radix(&header(name), radix).ok();
        let owner = Owner {
            uid: number("x-incus-uid", 10).unwrap_or(0),
            gid: number("x-incus-gid", 10).unwrap_or(0),
            mode: number("x-incus-mode", 8).unwrap_or(0o644),
        };
        let body = if is_file {
            match read_up_to(body, &headers, max).await? {
                Ok(body) => body,
                Err(size) => return Ok(Entry::TooBig { size, owner }),
            }
        } else {
            body.collect()
                .await
                .map_err(|err| Error::unreachable(format!("couldn't read Incus' answer: {err}")))?
                .to_bytes()
        };
        // Errors, and a directory's entries, come as JSON answers.
        let is_json = header(CONTENT_TYPE.as_str()).starts_with("application/json");
        if !status.is_success() || is_json {
            let answer: Value = serde_json::from_slice(&body).map_err(|err| {
                Error::unreachable(format!("Incus answered something else: {err}"))
            })?;
            if let Answer::Sync(entries) = answer_of(&answer)? {
                let entries = entries
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| entry.as_str().map(str::to_owned))
                    .collect();
                return Ok(Entry::Directory(entries));
            }
        }
        Ok(match header("x-incus-type").as_str() {
            "directory" => Entry::Directory(Vec::new()),
            "symlink" => Entry::Symlink(String::from_utf8_lossy(&body).trim().to_owned()),
            _ => Entry::File {
                contents: body,
                owner,
            },
        })
    }

    /// Writes a file in an instance, replacing it if it's there. Its directory must exist.
    pub async fn write_file(
        &self,
        instance: &str,
        path: &str,
        contents: Bytes,
        owner: Owner,
    ) -> Result<(), Error> {
        let url = files_url(instance, path);
        let headers = [
            ("x-incus-type", "file".to_owned()),
            ("x-incus-write", "overwrite".to_owned()),
            ("x-incus-uid", owner.uid.to_string()),
            ("x-incus-gid", owner.gid.to_string()),
            ("x-incus-mode", format!("{:04o}", owner.mode)),
            (CONTENT_TYPE.as_str(), "application/octet-stream".to_owned()),
        ];
        let (_, _, body) = self.send(Method::POST, &url, &headers, contents).await?;
        let answer: Value = serde_json::from_slice(&body)
            .map_err(|err| Error::unreachable(format!("Incus answered something else: {err}")))?;
        answer_of(&answer).map(|_| ())
    }

    /// Makes a directory in an instance, owned by root; its parent must exist.
    pub async fn make_dir(&self, instance: &str, path: &str) -> Result<(), Error> {
        let url = files_url(instance, path);
        let headers = [
            ("x-incus-type", "directory".to_owned()),
            ("x-incus-uid", "0".to_owned()),
            ("x-incus-gid", "0".to_owned()),
            ("x-incus-mode", "0755".to_owned()),
        ];
        let (_, _, body) = self
            .send(Method::POST, &url, &headers, Bytes::new())
            .await?;
        let answer: Value = serde_json::from_slice(&body)
            .map_err(|err| Error::unreachable(format!("Incus answered something else: {err}")))?;
        answer_of(&answer).map(|_| ())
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

/// A file's body if it's at most `max` bytes, else (`Err`) its size: from its `Content-Length`
/// when Incus gives one, else counted while it's read and dropped.
async fn read_up_to(
    mut body: Incoming,
    headers: &HeaderMap,
    max: u64,
) -> Result<Result<Bytes, u64>, Error> {
    let length = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
    if let Some(length) = length
        && length > max
    {
        return Ok(Err(length));
    }
    let mut kept = Vec::new();
    let mut size: u64 = 0;
    while let Some(frame) = body.frame().await {
        let frame =
            frame.map_err(|err| Error::unreachable(format!("couldn't read the file: {err}")))?;
        if let Ok(data) = frame.into_data() {
            size += data.len() as u64;
            if size <= max {
                kept.extend_from_slice(&data);
            } else if !kept.is_empty() {
                kept = Vec::new();
            }
        }
    }
    Ok(if size <= max {
        Ok(Bytes::from(kept))
    } else {
        Err(size)
    })
}

/// What an answer says: its metadata, the operation it started, or its error.
fn answer_of(answer: &Value) -> Result<Answer, Error> {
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

/// What's at a path in an instance.
pub enum Entry {
    File {
        contents: Bytes,
        owner: Owner,
    },
    /// A file bigger than asked for, with its size.
    TooBig {
        size: u64,
        owner: Owner,
    },
    /// Its entries' names.
    Directory(Vec<String>),
    /// Where it points.
    Symlink(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
}

impl Owner {
    pub const ROOT: Self = Self {
        uid: 0,
        gid: 0,
        mode: 0o644,
    };
}

fn files_url(instance: &str, path: &str) -> String {
    format!("/1.0/instances/{instance}/files?path={}", encode(path))
}

/// Percent-encodes a query value, keeping `/` as it is.
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_paths() {
        assert_eq!(encode("/root/a b&c=é.txt"), "/root/a%20b%26c%3D%C3%A9.txt");
    }
}
