//! Streaming video and audio to the browser. A `<video>` can't send a token, so the page asks for
//! a ticket (`POST api/streams { src }`, as the user) and gives the media element
//! `api/streams/<ticket>`, which needs no token: it fetches `src` from the system as that user and
//! streams the answer back as it comes, passing `Range` through so the player can seek.
//!
//! Tickets are random, tied to the user and the `src`, valid for [`TTL`], and kept in memory:
//! losing them on a restart only means the page asks again.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, RawQuery, State, rejection::JsonRejection},
    http::{
        HeaderMap, HeaderName, HeaderValue, Method, StatusCode,
        header::{
            ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE,
            CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, IF_RANGE, LAST_MODIFIED, RANGE,
            X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

use crate::source::{self, Source};

/// How long a ticket is valid.
pub const TTL: Duration = Duration::from_secs(12 * 60 * 60);
/// Random bytes in a ticket; hex-encoded, a ticket is twice as long.
const TICKET_BYTES: usize = 16;
/// The proxy's header naming the user a package's call is made for (see the system's `proxy.rs`).
const FOR_USER: &str = "brxsys-for-user";
/// The headers of the system's answer that are passed on to the browser.
const PASSED_ON: [HeaderName; 6] = [
    CONTENT_TYPE,
    CONTENT_LENGTH,
    CONTENT_RANGE,
    ACCEPT_RANGES,
    ETAG,
    LAST_MODIFIED,
];

/// Where the system is, and how this package calls it.
#[derive(Clone)]
pub struct System {
    /// e.g. `http://brxsys-system:8080`, without a trailing slash.
    pub url: String,
    /// The package's token (`BRXSYS_TOKEN`).
    pub token: String,
    /// This package's name: a stream of its own URLs would only call itself.
    pub package: String,
    pub client: reqwest::Client,
}

impl System {
    pub fn new(url: &str, token: String, package: String) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            // The answer is passed on as it is; a redirect could lead anywhere with the token.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("failed to build the HTTP client");
        Self {
            url: url.trim_end_matches('/').to_owned(),
            token,
            package,
            client,
        }
    }
}

struct Ticket {
    user: i64,
    src: String,
    name: Option<String>,
    expires: Instant,
}

#[derive(Clone)]
pub struct Streams {
    tickets: Arc<Mutex<HashMap<String, Ticket>>>,
    ttl: Duration,
    system: System,
}

impl Streams {
    pub fn new(system: System, ttl: Duration) -> Self {
        Self {
            tickets: Arc::default(),
            ttl,
            system,
        }
    }

    fn issue(&self, user: i64, src: String, name: Option<String>) -> String {
        let mut bytes = [0u8; TICKET_BYTES];
        getrandom::fill(&mut bytes).expect("failed to read OS randomness");
        let ticket: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let now = Instant::now();
        let mut tickets = self.tickets.lock().unwrap();
        tickets.retain(|_, ticket| ticket.expires > now);
        tickets.insert(
            ticket.clone(),
            Ticket {
                user,
                src,
                name,
                expires: now + self.ttl,
            },
        );
        ticket
    }

    /// The ticket's user, `src`, name and time left, while it's valid.
    fn find(&self, ticket: &str) -> Option<(i64, String, Option<String>, Duration)> {
        let now = Instant::now();
        let mut tickets = self.tickets.lock().unwrap();
        let found = tickets.get(ticket)?;
        if found.expires <= now {
            tickets.remove(ticket);
            return None;
        }
        Some((
            found.user,
            found.src.clone(),
            found.name.clone(),
            found.expires - now,
        ))
    }
}

pub fn router() -> Router<Streams> {
    Router::new()
        .route("/", post(create))
        .route("/{ticket}", get(stream).head(stream))
}

#[derive(Deserialize)]
struct CreateStream {
    src: String,
    /// The file's name, for `?download=1`.
    name: Option<String>,
}

#[derive(Serialize)]
struct Created {
    /// Relative to the package's root, e.g. `api/streams/<ticket>`.
    url: String,
    /// Seconds the ticket is valid.
    expires_in: u64,
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

/// A ticket for `src`, for the user of the page asking (as the system's proxy says).
async fn create(
    State(streams): State<Streams>,
    headers: HeaderMap,
    body: Result<Json<CreateStream>, JsonRejection>,
) -> Response {
    let user = headers
        .get("x-brxsys-user")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok());
    let Some(user) = user else {
        return error(StatusCode::UNAUTHORIZED, "sign in to stream files");
    };
    let Json(body) = match body {
        Ok(body) => body,
        Err(err) => return error(StatusCode::BAD_REQUEST, &err.body_text()),
    };
    match source::parse(&body.src) {
        Err(reason) => return error(StatusCode::BAD_REQUEST, reason),
        Ok(Source::Package { package, .. }) if package == streams.system.package => {
            return error(StatusCode::BAD_REQUEST, "src is this package's own URL");
        }
        Ok(_) => {}
    }
    let name = body
        .name
        .filter(|name| !name.trim().is_empty())
        .map(|name| short_name(&name));
    let ticket = streams.issue(user, body.src, name);
    Json(Created {
        url: format!("api/streams/{ticket}"),
        expires_in: streams.ttl.as_secs(),
    })
    .into_response()
}

/// The ticket's file, fetched from the system as the ticket's user and streamed back as it comes.
/// `?download=1` asks for it as an attachment under its name.
async fn stream(
    State(streams): State<Streams>,
    Path(ticket): Path<String>,
    RawQuery(query): RawQuery,
    method: Method,
    request_headers: HeaderMap,
) -> Response {
    let Some((user, src, name, left)) = streams.find(&ticket) else {
        return (StatusCode::NOT_FOUND, "No such stream.").into_response();
    };
    let download = query
        .as_deref()
        .is_some_and(|query| query.split('&').any(|pair| pair == "download=1"));
    let system = &streams.system;
    let mut request = system
        .client
        .request(method.clone(), format!("{}{src}", system.url))
        .bearer_auth(&system.token);
    // The file store needs only a token; a package sees the user through the proxy.
    if matches!(source::parse(&src), Ok(Source::Package { .. })) {
        request = request.header(FOR_USER, user.to_string());
    }
    for name in [RANGE, IF_RANGE] {
        if let Some(value) = request_headers.get(&name) {
            request = request.header(name, value);
        }
    }
    let upstream = match request.send().await {
        Ok(upstream) => upstream,
        Err(err) => {
            tracing::warn!(%err, "couldn't reach the system for a stream");
            return (StatusCode::BAD_GATEWAY, "Couldn't fetch the file.").into_response();
        }
    };
    let status = upstream.status();
    if !matches!(status.as_u16(), 200 | 206 | 416) {
        tracing::debug!(%status, "the system refused a stream's file");
        let status = if status == StatusCode::NOT_FOUND {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_GATEWAY
        };
        return (status, "Couldn't fetch the file.").into_response();
    }

    let mut headers = HeaderMap::new();
    for name in PASSED_ON {
        if let Some(value) = upstream.headers().get(&name) {
            headers.insert(name, value.clone());
        }
    }
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let media = content_type.starts_with("video/") || content_type.starts_with("audio/");
    let disposition = match (&name, media && !download) {
        (_, true) => "inline".to_owned(),
        (Some(name), false) => attachment_disposition(name),
        (None, false) => "attachment".to_owned(),
    };
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(CONTENT_DISPOSITION, value);
    }
    if let Ok(value) = HeaderValue::from_str(&format!("private, max-age={}", left.as_secs())) {
        headers.insert(CACHE_CONTROL, value);
    }
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );

    let body = if method == Method::HEAD || status == StatusCode::RANGE_NOT_SATISFIABLE {
        Body::empty()
    } else {
        // Chunk by chunk as they arrive: a large file never sits in memory.
        Body::from_stream(upstream.bytes_stream())
    };
    let mut response = (status, body).into_response();
    *response.headers_mut() = headers;
    response
}

/// The longest file name kept for a download, in characters: as long as file systems allow.
/// A longer one would make a header the system's proxy refuses, and be kept for the ticket's life.
const NAME_MAX_CHARS: usize = 255;

/// `name` cut to [`NAME_MAX_CHARS`], keeping a short extension so the download still opens.
fn short_name(name: &str) -> String {
    if name.chars().count() <= NAME_MAX_CHARS {
        return name.to_owned();
    }
    let extension = name
        .rfind('.')
        .map(|dot| &name[dot..])
        .filter(|extension| extension.chars().count() <= 16)
        .unwrap_or("");
    let keep = NAME_MAX_CHARS - extension.chars().count();
    let stem: String = name.chars().take(keep).collect();
    format!("{stem}{extension}")
}

/// `attachment` with the name twice: an ASCII fallback in `filename` and the UTF-8 name in
/// `filename*` (RFC 6266), so no name can break out of the header. As in the system's file store.
fn attachment_disposition(filename: &str) -> String {
    let fallback: String = filename
        .chars()
        .map(|c| match c {
            // `%` too: some clients percent-decode the fallback.
            ' '..='~' if !matches!(c, '"' | '\\' | '%') => c,
            _ => '_',
        })
        .collect();
    let encoded: String = filename
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => (byte as char).to_string(),
            b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
#[path = "streams_tests.rs"]
mod tests;
