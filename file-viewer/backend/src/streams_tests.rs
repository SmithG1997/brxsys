//! The streams against a stand-in for the system on a local port: a file store with `Range`
//! support and a package URL, both recording what they were asked with.

use std::sync::Arc;

use axum::{
    body::to_bytes,
    extract::Request,
    http::{Request as HttpRequest, header::AUTHORIZATION},
    routing::any,
};
use futures_util::StreamExt;
use tokio::sync::Notify;
use tower::ServiceExt;

use super::*;

const TOKEN: &str = "pkg-token";
const ME: &str = "file-viewer";
/// The file store's `video` file.
const VIDEO_SIZE: u64 = 1_000_000;
/// The `big` file: larger than any buffer, to show it's streamed.
const BIG_SIZE: u64 = 150 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

/// Byte `i` of every stand-in file.
fn byte(i: u64) -> u8 {
    (i % 251) as u8
}

fn bytes(start: u64, end_inclusive: u64) -> Vec<u8> {
    (start..=end_inclusive).map(byte).collect()
}

/// What the stand-in system saw.
#[derive(Default)]
struct Seen {
    requests: Mutex<Vec<(Method, String, HeaderMap)>>,
    /// The `slow` file's rest is sent once this is notified.
    release: Notify,
}

impl Seen {
    fn last(&self) -> (Method, String, HeaderMap) {
        self.requests.lock().unwrap().last().cloned().unwrap()
    }
}

/// A body of `len` bytes of the pattern from `start`, made as it's read.
fn pattern_body(start: u64, len: u64) -> Body {
    let chunks = (0..len.div_ceil(CHUNK as u64)).map(move |n| {
        let from = start + n * CHUNK as u64;
        let to = (from + CHUNK as u64).min(start + len);
        Ok::<_, std::io::Error>(axum::body::Bytes::from((from..to).map(byte).collect::<Vec<_>>()))
    });
    Body::from_stream(futures_util::stream::iter(chunks))
}

async fn system_handler(State(seen): State<Arc<Seen>>, request: Request) -> Response {
    let method = request.method().clone();
    let path = request
        .uri()
        .path_and_query()
        .map(ToString::to_string)
        .unwrap_or_default();
    let headers = request.headers().clone();
    seen.requests
        .lock()
        .unwrap()
        .push((method.clone(), path.clone(), headers.clone()));
    if headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()) != Some(&format!("Bearer {TOKEN}"))
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let (content_type, size) = match path.as_str() {
        "/api/files/video" => ("video/mp4", VIDEO_SIZE),
        "/api/files/big" => ("video/mp4", BIG_SIZE),
        "/api/files/zip" => ("application/zip", 1000),
        "/api/files/slow" => {
            let first = Ok::<_, std::io::Error>(axum::body::Bytes::from(vec![1u8; 100]));
            let rest = async move {
                seen.release.notified().await;
                Ok(axum::body::Bytes::from(vec![2u8; 100]))
            };
            let stream = futures_util::stream::iter([first]).chain(futures_util::stream::once(rest));
            return ([(CONTENT_TYPE, "audio/mpeg")], Body::from_stream(stream)).into_response();
        }
        "/pkg/kanban/api/attachments/7" => ("audio/mpeg", 500),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mut headers = vec![
        (CONTENT_TYPE, content_type.to_owned()),
        (ACCEPT_RANGES, "bytes".to_owned()),
        (ETAG, "\"v1\"".to_owned()),
        (LAST_MODIFIED, "Wed, 02 Dec 2026 10:00:00 GMT".to_owned()),
        (CONTENT_DISPOSITION, "attachment".to_owned()),
        (HeaderName::from_static("x-secret"), "nope".to_owned()),
    ];
    let range = request
        .headers()
        .get(RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|v| v.split_once('-'))
        .map(|(a, b)| {
            let start: u64 = a.parse().unwrap();
            let end: u64 = if b.is_empty() { size - 1 } else { b.parse().unwrap() };
            (start, end.min(size - 1))
        });
    let if_range_ok = request
        .headers()
        .get(IF_RANGE)
        .is_none_or(|v| v == "\"v1\"");
    let (status, start, len) = match range {
        Some((start, _)) if start >= size => {
            headers.push((CONTENT_RANGE, format!("bytes */{size}")));
            headers.push((CONTENT_LENGTH, "0".into()));
            let headers: Vec<_> = headers
                .into_iter()
                .map(|(k, v)| (k, HeaderValue::from_str(&v).unwrap()))
                .collect();
            let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            response.headers_mut().extend(headers);
            return response;
        }
        Some((start, end)) if if_range_ok => {
            headers.push((CONTENT_RANGE, format!("bytes {start}-{end}/{size}")));
            (StatusCode::PARTIAL_CONTENT, start, end - start + 1)
        }
        _ => (StatusCode::OK, 0, size),
    };
    headers.push((CONTENT_LENGTH, len.to_string()));
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        pattern_body(start, len)
    };
    let mut response = (status, body).into_response();
    for (name, value) in headers {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_str(&value).unwrap());
    }
    response
}

/// The stand-in system on a local port, and what it sees.
async fn fake_system() -> (String, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let router = Router::new()
        .route("/{*path}", any(system_handler))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (format!("http://{addr}"), seen)
}

struct Setup {
    router: Router,
    seen: Arc<Seen>,
}

async fn setup_with_ttl(ttl: Duration) -> Setup {
    let (url, seen) = fake_system().await;
    let streams = Streams::new(System::new(&url, TOKEN.into(), ME.into()), ttl);
    Setup {
        router: crate::app(streams, None),
        seen,
    }
}

async fn setup() -> Setup {
    setup_with_ttl(TTL).await
}

impl Setup {
    async fn call(&self, request: HttpRequest<Body>) -> Response {
        self.router.clone().oneshot(request).await.unwrap()
    }

    /// `POST /api/streams` as user 3, with `body`.
    async fn create(&self, body: serde_json::Value) -> Response {
        self.call(
            HttpRequest::post("/api/streams")
                .header("x-brxsys-user", "3")
                .header("x-brxsys-username", "ann")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    /// A ticket's URL (from the package's root) for `src`.
    async fn ticket(&self, src: &str) -> String {
        let response = self
            .create(serde_json::json!({ "src": src, "name": "clip ü.mp4" }))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert_eq!(body["expires_in"], TTL.as_secs());
        let url = body["url"].as_str().unwrap().to_owned();
        assert!(url.starts_with("api/streams/"));
        // At least 128 random bits, hex-encoded.
        assert!(url.len() >= "api/streams/".len() + 32);
        format!("/{url}")
    }

    /// `GET` (or another method) of `url` with no token, with `headers`.
    async fn get(&self, method: Method, url: &str, headers: &[(HeaderName, &str)]) -> Response {
        let mut request = HttpRequest::builder().method(method).uri(url);
        for (name, value) in headers {
            request = request.header(name, *value);
        }
        self.call(request.body(Body::empty()).unwrap()).await
    }
}

async fn body_bytes(response: Response) -> Vec<u8> {
    to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

fn header<'a>(response: &'a Response, name: &HeaderName) -> &'a str {
    response
        .headers()
        .get(name)
        .unwrap_or_else(|| panic!("no {name}"))
        .to_str()
        .unwrap()
}

#[tokio::test]
async fn creating_a_ticket_needs_a_user_and_an_allowed_src() {
    let setup = setup().await;
    let anonymous = setup
        .call(
            HttpRequest::post("/api/streams")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"src":"/api/files/video"}"#))
                .unwrap(),
        )
        .await;
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    for src in [
        "https://example.com/a.mp4",
        "//example.com/a.mp4",
        "/api/auth/package-token",
        "/api/files/../auth/login",
        "/pkg/kanban/../../api/tokens",
        "/pkg/kanban/%2e%2e/x",
        // Its own URLs would only call itself.
        "/pkg/file-viewer/api/streams/x",
    ] {
        let response = setup.create(serde_json::json!({ "src": src })).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{src}");
        let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
        assert!(body["error"].is_string(), "{src}");
    }
    let bad_json = setup.create(serde_json::json!({ "source": "x" })).await;
    assert_eq!(bad_json.status(), StatusCode::BAD_REQUEST);
    // Nothing was fetched for any of them.
    assert!(setup.seen.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_ticket_streams_a_range_without_a_token() {
    let setup = setup().await;
    let url = setup.ticket("/api/files/video").await;
    let response = setup
        .get(Method::GET, &url, &[(RANGE, "bytes=1000-1999")])
        .await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(header(&response, &CONTENT_RANGE), "bytes 1000-1999/1000000");
    assert_eq!(header(&response, &CONTENT_LENGTH), "1000");
    assert_eq!(header(&response, &CONTENT_TYPE), "video/mp4");
    assert_eq!(header(&response, &ACCEPT_RANGES), "bytes");
    assert_eq!(header(&response, &ETAG), "\"v1\"");
    assert_eq!(
        header(&response, &LAST_MODIFIED),
        "Wed, 02 Dec 2026 10:00:00 GMT"
    );
    assert_eq!(header(&response, &CONTENT_DISPOSITION), "inline");
    assert_eq!(header(&response, &X_CONTENT_TYPE_OPTIONS), "nosniff");
    assert_eq!(
        header(&response, &CONTENT_SECURITY_POLICY),
        "default-src 'none'; sandbox"
    );
    let cache = header(&response, &CACHE_CONTROL).to_owned();
    let max_age: u64 = cache
        .strip_prefix("private, max-age=")
        .unwrap()
        .parse()
        .unwrap();
    assert!(max_age <= TTL.as_secs() && max_age > TTL.as_secs() - 60, "{cache}");
    // The system's other headers stay behind.
    assert!(response.headers().get("x-secret").is_none());
    assert_eq!(body_bytes(response).await, bytes(1000, 1999));

    // The system was asked with the package's token, the range and nothing of the browser's.
    let (method, path, headers) = setup.seen.last();
    assert_eq!(method, Method::GET);
    assert_eq!(path, "/api/files/video");
    assert_eq!(headers[AUTHORIZATION], format!("Bearer {TOKEN}"));
    assert_eq!(headers[RANGE], "bytes=1000-1999");
    assert!(headers.get(FOR_USER).is_none());

    // An open-ended range, and the whole file.
    let response = setup
        .get(Method::GET, &url, &[(RANGE, "bytes=999990-")])
        .await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(body_bytes(response).await, bytes(999_990, 999_999));
    let response = setup.get(Method::GET, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, &CONTENT_LENGTH), "1000000");
    assert_eq!(body_bytes(response).await, bytes(0, VIDEO_SIZE - 1));
}

#[tokio::test]
async fn if_range_and_unsatisfiable_ranges_are_passed_through() {
    let setup = setup().await;
    let url = setup.ticket("/api/files/video").await;
    let stale = setup
        .get(
            Method::GET,
            &url,
            &[(RANGE, "bytes=0-9"), (IF_RANGE, "\"old\"")],
        )
        .await;
    assert_eq!(stale.status(), StatusCode::OK);
    assert_eq!(setup.seen.last().2[IF_RANGE], "\"old\"");
    let fresh = setup
        .get(
            Method::GET,
            &url,
            &[(RANGE, "bytes=0-9"), (IF_RANGE, "\"v1\"")],
        )
        .await;
    assert_eq!(fresh.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(body_bytes(fresh).await, bytes(0, 9));

    let past = setup
        .get(Method::GET, &url, &[(RANGE, "bytes=2000000-")])
        .await;
    assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(header(&past, &CONTENT_RANGE), "bytes */1000000");
    assert!(body_bytes(past).await.is_empty());
}

#[tokio::test]
async fn head_answers_the_headers_only() {
    let setup = setup().await;
    let url = setup.ticket("/api/files/video").await;
    let response = setup.get(Method::HEAD, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, &CONTENT_LENGTH), "1000000");
    assert_eq!(header(&response, &CONTENT_TYPE), "video/mp4");
    assert_eq!(header(&response, &ACCEPT_RANGES), "bytes");
    assert!(body_bytes(response).await.is_empty());
    assert_eq!(setup.seen.last().0, Method::HEAD);
}

#[tokio::test]
async fn unknown_and_expired_tickets_are_not_found() {
    let setup = setup().await;
    for url in [
        "/api/streams/00000000000000000000000000000000",
        "/api/streams/x",
    ] {
        let response = setup.get(Method::GET, url, &[]).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{url}");
    }

    let expiring = setup_with_ttl(Duration::ZERO).await;
    let response = expiring
        .create(serde_json::json!({ "src": "/api/files/video" }))
        .await;
    let body: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    let url = format!("/{}", body["url"].as_str().unwrap());
    let response = expiring.get(Method::GET, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(expiring.seen.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_ticket_is_for_its_own_src_and_user() {
    let setup = setup().await;
    let url = setup.ticket("/pkg/kanban/api/attachments/7").await;
    // A query naming another file changes nothing.
    let response = setup
        .get(Method::GET, &format!("{url}?src=/api/files/video"), &[])
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, &CONTENT_TYPE), "audio/mpeg");
    assert_eq!(body_bytes(response).await, bytes(0, 499));
    let (_, path, headers) = setup.seen.last();
    assert_eq!(path, "/pkg/kanban/api/attachments/7");
    // A package's URL is fetched as the ticket's user.
    assert_eq!(headers[FOR_USER], "3");
    assert_eq!(headers[AUTHORIZATION], format!("Bearer {TOKEN}"));
    // Nor does a longer path.
    let response = setup.get(Method::GET, &format!("{url}/x"), &[]).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn other_types_are_attachments() {
    let setup = setup().await;
    let url = setup.ticket("/api/files/zip").await;
    let response = setup.get(Method::GET, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, &CONTENT_TYPE), "application/zip");
    assert_eq!(
        header(&response, &CONTENT_DISPOSITION),
        "attachment; filename=\"clip _.mp4\"; filename*=UTF-8''clip%20%C3%BC.mp4"
    );

    // Media too, when asked to download.
    let url = setup.ticket("/api/files/video").await;
    let response = setup
        .get(Method::GET, &format!("{url}?download=1"), &[])
        .await;
    assert!(header(&response, &CONTENT_DISPOSITION).starts_with("attachment; "));
}

#[tokio::test]
async fn long_names_are_cut_keeping_the_extension() {
    let setup = setup().await;
    let name = format!("{}.mp4", "ü".repeat(100_000));
    let response = setup
        .create(serde_json::json!({ "src": "/api/files/video", "name": name }))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let created: serde_json::Value = serde_json::from_slice(&body_bytes(response).await).unwrap();
    let url = created["url"].as_str().unwrap();
    let response = setup
        .get(Method::GET, &format!("/{url}?download=1"), &[])
        .await;
    let disposition = header(&response, &CONTENT_DISPOSITION);
    let expected = format!("{}.mp4", "_".repeat(251));
    assert!(disposition.starts_with(&format!("attachment; filename=\"{expected}\"; ")));
    assert!(disposition.ends_with(&format!("{}.mp4", "%C3%BC".repeat(251))));
}

#[tokio::test]
async fn refusals_of_the_system_are_not_passed_on() {
    let setup = setup().await;
    let url = setup.ticket("/api/files/missing").await;
    let response = setup.get(Method::GET, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let (system, _) = fake_system().await;
    let streams = Streams::new(System::new(&system, "wrong".into(), ME.into()), TTL);
    let wrong = Setup {
        router: crate::app(streams, None),
        seen: setup.seen.clone(),
    };
    let url = wrong.ticket("/api/files/video").await;
    let response = wrong.get(Method::GET, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn the_answer_is_passed_on_as_it_comes() {
    let setup = setup().await;
    let url = setup.ticket("/api/files/slow").await;
    let response = setup.get(Method::GET, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body().into_data_stream();
    // The first part arrives while the system still holds back the rest.
    let first = tokio::time::timeout(Duration::from_secs(5), body.next())
        .await
        .expect("the first part didn't come before the rest")
        .unwrap()
        .unwrap();
    assert_eq!(first.to_vec(), vec![1u8; 100]);
    setup.seen.release.notify_one();
    let rest = body.next().await.unwrap().unwrap();
    assert_eq!(rest.to_vec(), vec![2u8; 100]);
}

/// The process's resident memory, in bytes.
fn rss() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kb: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|value| value.trim().strip_suffix("kB"))
        .and_then(|value| value.trim().parse().ok())
        .unwrap();
    kb * 1024
}

#[tokio::test]
async fn a_large_file_doesnt_grow_the_memory() {
    let setup = setup().await;
    let url = setup.ticket("/api/files/big").await;
    let response = setup.get(Method::GET, &url, &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, &CONTENT_LENGTH), BIG_SIZE.to_string());
    let before = rss();
    let mut peak = before;
    let mut total = 0u64;
    let mut body = response.into_body().into_data_stream();
    while let Some(chunk) = body.next().await {
        total += chunk.unwrap().len() as u64;
        if total % (8 * 1024 * 1024) < CHUNK as u64 {
            peak = peak.max(rss());
        }
    }
    assert_eq!(total, BIG_SIZE);
    // Far below the file's 150 MB: only a few chunks are ever held (other tests run alongside).
    let grown = peak.saturating_sub(before);
    assert!(grown < 40 * 1024 * 1024, "memory grew by {grown} bytes");
}
