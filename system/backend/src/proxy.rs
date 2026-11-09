//! Reverse proxy: `/pkg/<name>/...` is forwarded to the package with the `/pkg/<name>` prefix
//! stripped, so the package sees itself at `/`. Bodies are streamed both ways (uploads, SSE), and
//! WebSocket (or any other `Upgrade`) connections are piped through after the handshake.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, Version,
        header::{CONNECTION, HOST, LOCATION, UPGRADE},
    },
    response::{IntoResponse, Redirect, Response},
};
use hyper::upgrade::OnUpgrade;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::{TokioExecutor, TokioIo},
};

use tokio::io::{AsyncRead, AsyncWrite};

use crate::{AppState, tunnels::Tunnel};

pub type HttpClient = Client<HttpConnector, Body>;

const PREFIX: &str = "/pkg/";

/// Headers that describe a single connection, so they must not be forwarded (RFC 9110 7.6.1).
const HOP_BY_HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
];

pub fn client() -> HttpClient {
    let mut connector = HttpConnector::new();
    // A stopped container fails fast (its name stops resolving); this covers one that hangs.
    connector.set_connect_timeout(Some(Duration::from_secs(5)));
    Client::builder(TokioExecutor::new()).build(connector)
}

/// Where a package's requests go: its container, or the dev client of a connected tunnel.
enum Upstream {
    Container(String),
    Tunnel(Arc<Tunnel>),
}

/// Handles everything under `/pkg/`.
pub async fn handle(State(state): State<AppState>, mut req: Request) -> Response {
    let uri = req.uri().clone();
    let path = uri.path().strip_prefix(PREFIX).unwrap_or_default();
    let Some((name, rest)) = path.split_once('/') else {
        // `/pkg/<name>` → `/pkg/<name>/`, or the package's relative URLs would resolve against `/pkg/`.
        let query = uri
            .query()
            .map(|query| format!("?{query}"))
            .unwrap_or_default();
        return Redirect::permanent(&format!("{}/{query}", uri.path())).into_response();
    };
    let upstream = match (state.tunnels.get(name), state.packages.upstream(name)) {
        (Some(tunnel), _) => Upstream::Tunnel(tunnel),
        (None, Some(address)) => Upstream::Container(address),
        (None, None) => return (StatusCode::NOT_FOUND, "No such package.").into_response(),
    };
    let prefix = format!("{PREFIX}{name}");
    let path_and_query = format!(
        "/{rest}{}",
        uri.query()
            .map(|query| format!("?{query}"))
            .unwrap_or_default()
    );

    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip());
    // HTTP/2 requests carry the host in the URI instead of a header.
    let host = req.headers().get(HOST).cloned().or_else(|| {
        uri.authority()
            .and_then(|a| HeaderValue::from_str(a.as_str()).ok())
    });
    let upgrade = upgrade_protocol(req.headers());
    let client_upgrade = upgrade.is_some().then(|| hyper::upgrade::on(&mut req));

    let headers = req.headers_mut();
    remove_hop_by_hop(headers);
    remove_identity_headers(headers);
    if let Some(protocol) = &upgrade {
        headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(UPGRADE, protocol.clone());
    }
    // The package sees the address the browser used, so it can build absolute URLs.
    if let Some(host) = &host {
        headers.insert(HOST, host.clone());
        if !headers.contains_key("x-forwarded-host") {
            headers.insert("x-forwarded-host", host.clone());
        }
    }
    if !headers.contains_key("x-forwarded-proto") {
        headers.insert("x-forwarded-proto", HeaderValue::from_static("http"));
    }
    if let Some(peer) = peer {
        let forwarded_for = match headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            Some(previous) => format!("{previous}, {peer}"),
            None => peer.to_string(),
        };
        if let Ok(value) = HeaderValue::from_str(&forwarded_for) {
            headers.insert("x-forwarded-for", value);
        }
    }
    if let Ok(value) = HeaderValue::from_str(&prefix) {
        headers.insert("x-forwarded-prefix", value);
    }

    let mut res = match &upstream {
        Upstream::Container(address) => {
            let Ok(target) = format!("http://{address}{path_and_query}").parse::<Uri>() else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            *req.uri_mut() = target;
            // The client only speaks HTTP/1 to packages.
            *req.version_mut() = Version::HTTP_11;
            match state.proxy.request(req).await {
                Ok(mut res) => {
                    if res.status() == StatusCode::SWITCHING_PROTOCOLS
                        && let Some(client_upgrade) = client_upgrade
                    {
                        let upstream_upgrade = hyper::upgrade::on(&mut res);
                        pipe(name, client_upgrade, async move {
                            upstream_upgrade.await.map(TokioIo::new)
                        });
                    }
                    res.map(Body::new)
                }
                Err(err) => {
                    tracing::debug!(%err, package = name, "package unreachable");
                    return unreachable();
                }
            }
        }
        Upstream::Tunnel(tunnel) => {
            match tunnel.forward(req, path_and_query, upgrade.is_some()).await {
                Ok((res, upstream_stream)) => {
                    if let (Some(client_upgrade), Some(stream)) = (client_upgrade, upstream_stream)
                    {
                        pipe(name, client_upgrade, async move {
                            Ok::<_, std::convert::Infallible>(stream)
                        });
                    }
                    res
                }
                Err(err) => {
                    tracing::debug!(%err, tunnel = name, "dev tunnel request failed");
                    return unreachable();
                }
            }
        }
    };

    if res.status() != StatusCode::SWITCHING_PROTOCOLS {
        remove_hop_by_hop(res.headers_mut());
    }

    let upstream_address = match &upstream {
        Upstream::Container(address) => Some(address.as_str()),
        Upstream::Tunnel(_) => None,
    };
    if let Some(location) = res.headers().get(LOCATION)
        && let Some(rewritten) =
            rewrite_location(location, &prefix, host.as_ref(), upstream_address)
    {
        res.headers_mut().insert(LOCATION, rewritten);
    }

    res
}

fn unreachable() -> Response {
    (StatusCode::BAD_GATEWAY, "The package isn't responding.").into_response()
}

/// Pipes the browser's upgraded connection to the package's. Both sides switch protocols only
/// once the 101 response is sent, so this waits for them in the background.
fn pipe<S, E>(
    package: &str,
    client_upgrade: OnUpgrade,
    upstream: impl Future<Output = Result<S, E>> + Send + 'static,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    E: std::fmt::Display + Send + 'static,
{
    let package = package.to_owned();
    tokio::spawn(async move {
        let client = match client_upgrade.await {
            Ok(client) => client,
            Err(err) => return tracing::debug!(%err, package, "upgrade failed"),
        };
        match upstream.await {
            Ok(mut upstream) => {
                let _ =
                    tokio::io::copy_bidirectional(&mut TokioIo::new(client), &mut upstream).await;
            }
            Err(err) => tracing::debug!(%err, package, "upgrade failed"),
        }
    });
}

/// The protocol of an `Upgrade` request (e.g. `websocket`), if it is one.
fn upgrade_protocol(headers: &HeaderMap) -> Option<HeaderValue> {
    let connection = headers.get(CONNECTION)?.to_str().ok()?;
    connection
        .split(',')
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
        .then(|| headers.get(UPGRADE).cloned())
        .flatten()
}

fn remove_hop_by_hop(headers: &mut HeaderMap) {
    // `Connection` can name further headers that only apply to this hop.
    let listed: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| HeaderName::try_from(name.trim()).ok())
        .collect();
    for name in listed {
        headers.remove(name);
    }
    for name in HOP_BY_HOP {
        headers.remove(name);
    }
    headers.remove(UPGRADE);
}

/// `X-Brxsys-*` headers are reserved for the system to tell packages who is calling; a caller
/// can't set them.
fn remove_identity_headers(headers: &mut HeaderMap) {
    let reserved: Vec<HeaderName> = headers
        .keys()
        .filter(|name| name.as_str().starts_with("x-brxsys-"))
        .cloned()
        .collect();
    for name in reserved {
        headers.remove(name);
    }
}

/// Points a redirect from the package back under its prefix. Handles root-relative paths and
/// absolute URLs to the package itself (by the browser's host or, for a container, its address on
/// the network).
/// Locations that already carry the prefix (the package used `X-Forwarded-Prefix`) and ones to
/// other sites are left alone.
fn rewrite_location(
    location: &HeaderValue,
    prefix: &str,
    host: Option<&HeaderValue>,
    upstream: Option<&str>,
) -> Option<HeaderValue> {
    let location = location.to_str().ok()?;
    let path = if location.starts_with('/') && !location.starts_with("//") {
        location
    } else {
        let rest = location
            .strip_prefix("http://")
            .or_else(|| location.strip_prefix("https://"))?;
        let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
        let own_host = host.and_then(|host| host.to_str().ok()) == Some(authority);
        if !own_host && Some(authority) != upstream {
            return None;
        }
        path
    };
    if path == prefix || path.starts_with(&format!("{prefix}/")) {
        return (path != location).then(|| HeaderValue::from_str(path).ok())?;
    }
    let separator = if path.starts_with('/') { "" } else { "/" };
    HeaderValue::from_str(&format!("{prefix}{separator}{path}")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rewrite(location: &str) -> Option<String> {
        let host = HeaderValue::from_static("localhost:8080");
        rewrite_location(
            &HeaderValue::from_str(location).unwrap(),
            "/pkg/app",
            Some(&host),
            Some("brxsys-pkg-app:80"),
        )
        .map(|value| value.to_str().unwrap().to_owned())
    }

    #[test]
    fn prefixes_root_relative_paths() {
        assert_eq!(
            rewrite("/login?next=/").as_deref(),
            Some("/pkg/app/login?next=/")
        );
        assert_eq!(rewrite("/").as_deref(), Some("/pkg/app/"));
    }

    #[test]
    fn rewrites_absolute_urls_to_the_package() {
        assert_eq!(
            rewrite("http://localhost:8080/login").as_deref(),
            Some("/pkg/app/login")
        );
        assert_eq!(
            rewrite("http://brxsys-pkg-app:80/a?b").as_deref(),
            Some("/pkg/app/a?b")
        );
        assert_eq!(
            rewrite("http://brxsys-pkg-app:80").as_deref(),
            Some("/pkg/app/")
        );
        assert_eq!(
            rewrite("https://localhost:8080/pkg/app/x").as_deref(),
            Some("/pkg/app/x")
        );
    }

    #[test]
    fn leaves_other_locations_alone() {
        assert_eq!(rewrite("/pkg/app/login"), None);
        assert_eq!(rewrite("/pkg/app"), None);
        assert_eq!(rewrite("relative/path"), None);
        assert_eq!(rewrite("//cdn.example.com/x"), None);
        assert_eq!(rewrite("https://example.com/login"), None);
    }
}
