use std::{env, path::PathBuf};

use base64::{Engine, prelude::BASE64_STANDARD};

/// Settings from the environment (see the README).
pub struct Config {
    /// The system's address, e.g. `http://brxsys-system:8080` or `https://brxsys.example.com`.
    pub server: String,
    pub token: String,
    /// The app being developed, e.g. `http://app:8080`.
    pub target: String,
    pub manifest: PathBuf,
    /// Put before the manifest's name, e.g. `dev_`, to tunnel an app that's also installed.
    pub name_prefix: String,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let server = required("BRXSYS_SERVER")?.trim_end_matches('/').to_owned();
        if !server.starts_with("http://") && !server.starts_with("https://") {
            return Err(format!(
                "BRXSYS_SERVER must be an http:// or https:// URL, got {server:?}"
            ));
        }
        let target = required("TARGET")?.trim_end_matches('/').to_owned();
        if !target.starts_with("http://") {
            return Err(format!("TARGET must be an http:// URL, got {target:?}"));
        }
        Ok(Self {
            server,
            token: required("BRXSYS_API_TOKEN")?,
            target,
            manifest: env::var_os("MANIFEST")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/manifest.json")),
            name_prefix: env::var("NAME_PREFIX").unwrap_or_default(),
        })
    }

    /// The tunnel's WebSocket endpoint: `wss://` for an `https://` server, checked against the
    /// public root certificates.
    pub fn tunnel_url(&self) -> String {
        let (scheme, host) = match self.server.strip_prefix("https://") {
            Some(host) => ("wss", host),
            None => ("ws", self.server.trim_start_matches("http://")),
        };
        format!("{scheme}://{host}/api/tunnels/connect")
    }

    /// The manifest as sent to the server, with the name prefix applied. Read on every connect,
    /// so edits take effect on the next reconnect.
    pub fn read_manifest(&self) -> Result<serde_json::Value, String> {
        let path = self.manifest.display();
        let text = std::fs::read_to_string(&self.manifest)
            .map_err(|err| format!("can't read the manifest at {path}: {err}"))?;
        let mut manifest: serde_json::Value = serde_json::from_str(&text)
            .map_err(|err| format!("invalid manifest at {path}: {err}"))?;
        let name = manifest
            .get("name")
            .and_then(|name| name.as_str())
            .ok_or_else(|| format!("the manifest at {path} has no name"))?;
        manifest["name"] = format!("{}{name}", self.name_prefix).into();
        Ok(manifest)
    }

    /// The icon the manifest names, relative to the manifest, base64. Optional, so the tunnel
    /// works without it: the error says why it's missing.
    pub fn read_icon(&self, manifest: &serde_json::Value) -> Result<String, String> {
        let icon = manifest
            .get("icon")
            .and_then(|icon| icon.as_str())
            .ok_or("the manifest names no icon")?;
        let path = self
            .manifest
            .parent()
            .unwrap_or(std::path::Path::new("/"))
            .join(icon.trim_start_matches("./"));
        let data = std::fs::read(&path)
            .map_err(|err| format!("can't read the icon at {}: {err}", path.display()))?;
        Ok(BASE64_STANDARD.encode(data))
    }
}

fn required(name: &str) -> Result<String, String> {
    match env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(format!("{name} must be set")),
    }
}
