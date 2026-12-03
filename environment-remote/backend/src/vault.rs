//! The vault package, when it's installed: a machine's credentials can be a shared entry of it,
//! read each time the machine connects. The vault is never needed: without it, credentials are
//! kept here.
//!
//! A package reads the vault's shared entries only (`/api/v1/entries`), so those are what the
//! create form offers. An entry gives `password`, or `private_key` (a text, secret or file field)
//! and maybe `passphrase`.

use std::{collections::BTreeMap, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ssh::Secret, system::non_empty};

const TIMEOUT: Duration = Duration::from_secs(5);

pub struct Vault {
    /// The system's address without a trailing slash, and the package's token.
    system: Option<(String, String)>,
    /// This package's name, to tell a dev setup (`dev_…`) from an installed one.
    own_name: String,
    /// The vault package's name, when it's set rather than looked for.
    name: Option<String>,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Package {
    name: String,
}

/// An entry the vault lists, without values.
#[derive(Serialize, Deserialize, Debug)]
pub struct Listed {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub fields: Vec<ListedField>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct ListedField {
    pub name: String,
    pub kind: String,
}

/// An entry as the vault reads it: text fields as strings, files described.
#[derive(Deserialize)]
struct Read {
    fields: BTreeMap<String, Value>,
}

impl Vault {
    pub fn from_env() -> Self {
        Self {
            system: non_empty("BRXSYS_URL")
                .map(|url| url.trim_end_matches('/').to_owned())
                .zip(non_empty("BRXSYS_TOKEN")),
            own_name: non_empty("BRXSYS_PKG_NAME").unwrap_or_default(),
            name: non_empty("VAULT_PACKAGE"),
            http: reqwest::Client::builder()
                .timeout(TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    /// Without a system (tests).
    #[cfg(test)]
    pub fn none() -> Self {
        Self {
            system: None,
            own_name: String::new(),
            name: None,
            http: reqwest::Client::new(),
        }
    }

    async fn get(&self, path: &str) -> Result<reqwest::Response, String> {
        let (url, token) = self
            .system
            .as_ref()
            .ok_or("this package doesn't know the system's address")?;
        let response = self
            .http
            .get(format!("{url}{path}"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|err| format!("couldn't reach the vault: {err}"))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let error = response
            .json::<Value>()
            .await
            .ok()
            .and_then(|body| body["error"].as_str().map(str::to_owned))
            .unwrap_or_else(|| status.to_string());
        Err(format!("the vault says: {error}"))
    }

    /// The vault package's name, if it's installed: `vault`, or `dev_vault` next to a dev
    /// tunnel of this package.
    pub async fn package(&self) -> Option<String> {
        if let Some(name) = &self.name {
            return Some(name.clone());
        }
        let packages: Vec<Package> = self.get("/api/packages").await.ok()?.json().await.ok()?;
        let has = |name: &str| packages.iter().any(|package| package.name == name);
        let preferred: &[&str] = if self.own_name.starts_with("dev_") {
            &["dev_vault", "vault"]
        } else {
            &["vault", "dev_vault"]
        };
        preferred
            .iter()
            .find(|name| has(name))
            .map(|name| (*name).to_owned())
    }

    /// The shared entries, or none when the vault isn't installed.
    pub async fn entries(&self) -> Result<Option<(String, Vec<Listed>)>, String> {
        let Some(package) = self.package().await else {
            return Ok(None);
        };
        let entries = self
            .get(&format!("/pkg/{package}/api/v1/entries"))
            .await?
            .json::<Vec<Listed>>()
            .await
            .map_err(|err| format!("the vault answered something else: {err}"))?;
        Ok(Some((package, entries)))
    }

    /// The credentials in a shared entry.
    pub async fn secret(&self, entry: &str) -> Result<Secret, String> {
        let package = self
            .package()
            .await
            .ok_or("the credentials are in the vault, but the vault package isn't installed")?;
        let base = format!("/pkg/{package}/api/v1/entries/{}", segment(entry));
        let read: Read = self
            .get(&base)
            .await?
            .json()
            .await
            .map_err(|err| format!("the vault answered something else: {err}"))?;
        let passphrase = self
            .field(&read, &base, "passphrase")
            .await?
            .filter(|text| !text.is_empty());
        if let Some(private_key) = self.field(&read, &base, "private_key").await? {
            return Ok(Secret::Key {
                private_key,
                passphrase,
            });
        }
        if let Some(password) = self.field(&read, &base, "password").await? {
            return Ok(Secret::Password(password));
        }
        Err(format!(
            "the vault entry {entry} has neither a password nor a private_key field"
        ))
    }
}

impl Vault {
    /// A field of an entry: text fields are in it, a file (a key file) is read on its own.
    async fn field(&self, read: &Read, base: &str, name: &str) -> Result<Option<String>, String> {
        match read.fields.get(name) {
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => self
                .get(&format!("{base}/{name}"))
                .await?
                .text()
                .await
                .map(Some)
                .map_err(|err| format!("couldn't read {name} from the vault: {err}")),
            None => Ok(None),
        }
    }
}

/// A path segment, percent-encoded.
fn segment(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_entry_names() {
        assert_eq!(segment("ssh-box_1.x"), "ssh-box_1.x");
        assert_eq!(segment("a b/c"), "a%20b%2Fc");
    }
}
