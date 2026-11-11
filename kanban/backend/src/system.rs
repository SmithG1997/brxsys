//! Talking to the brxsys system: the container gets its address and a token in BRXSYS_URL and
//! BRXSYS_TOKEN, and its name in BRXSYS_PKG_NAME. In dev, BRXSYS_DEV_REMOTE_URL and
//! BRXSYS_DEV_REMOTE_TOKEN name a second system the app is tunnelled into.

use std::{env, time::Duration};

use serde::Serialize;

#[derive(Serialize)]
struct Page<'a> {
    package: &'a str,
    /// `page` (can be pinned in the shell) or `settings` (a section of the app's settings).
    kind: &'a str,
    /// Settings pages' route in the app's settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    path: &'a str,
    title: &'a str,
}

/// The pages this app shows in the system: kind, name (settings pages only), path and title.
const PAGES: &[(&str, Option<&str>, &str, &str)] = &[
    ("page", None, "/", "Kanban"),
    ("settings", Some("agents"), "/settings", "Agents"),
];

/// Registers the app's pages with the system, and in dev also with a remote one (see
/// [`targets`]), retrying until each takes them: it may not be up yet, or the dev tunnel may still
/// be connecting. Registering is idempotent, so this runs on every start.
pub async fn register_pages() {
    let Some(package) = non_empty("BRXSYS_PKG_NAME") else {
        tracing::warn!("BRXSYS_PKG_NAME isn't set; not registering pages");
        return;
    };
    let targets = targets();
    if targets.is_empty() {
        tracing::warn!("BRXSYS_URL or BRXSYS_TOKEN isn't set; not registering pages");
        return;
    }
    // Each system on its own, so one that's down doesn't hold up the others.
    let client = reqwest::Client::new();
    let registrations = targets.into_iter().map(|(url, token)| {
        let (client, package) = (client.clone(), package.clone());
        tokio::spawn(async move { register_with(&client, &url, &token, &package).await })
    });
    for registration in registrations.collect::<Vec<_>>() {
        let _ = registration.await;
    }
}

/// The systems to register with: the one the package runs in (BRXSYS_URL and BRXSYS_TOKEN), and
/// in dev a remote one its pages are also tunnelled into (BRXSYS_DEV_REMOTE_URL and
/// BRXSYS_DEV_REMOTE_TOKEN), so they can be pinned there too.
fn targets() -> Vec<(String, String)> {
    [
        ("BRXSYS_URL", "BRXSYS_TOKEN"),
        ("BRXSYS_DEV_REMOTE_URL", "BRXSYS_DEV_REMOTE_TOKEN"),
    ]
    .into_iter()
    .filter_map(|(url, token)| non_empty(url).zip(non_empty(token)))
    .collect()
}

async fn register_with(client: &reqwest::Client, url: &str, token: &str, package: &str) {
    let endpoint = format!("{}/api/pages", url.trim_end_matches('/'));
    for &(kind, name, path, title) in PAGES {
        let mut delay = Duration::from_secs(1);
        loop {
            let result = client
                .put(&endpoint)
                .bearer_auth(token)
                .json(&Page {
                    package,
                    kind,
                    name,
                    path,
                    title,
                })
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            match result {
                Ok(_) => {
                    tracing::info!(system = url, kind, path, title, "registered page");
                    break;
                }
                Err(err) => {
                    tracing::warn!(system = url, path, %err, retry_in = ?delay, "couldn't register page");
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(30));
                }
            }
        }
    }
}

fn non_empty(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}
