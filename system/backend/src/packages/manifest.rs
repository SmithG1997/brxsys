use serde::Deserialize;

use super::storage::SHARED_DIR;
use crate::labels::{self, Labels};

/// The host's Docker socket is mounted into the container at `/var/run/docker.sock`. With it the
/// package controls the host's Docker: other packages, the system, and in effect the host.
pub const DOCKER_HOST_ACCESS: &str = "docker_host_access";

/// The container runs privileged: all capabilities and devices, no seccomp or AppArmor profile, a
/// writable /sys and cgroup tree. For a package that runs containers of its own (e.g. Incus); it
/// can take over the host.
pub const PRIVILEGED: &str = "privileged";

/// Permissions a manifest may request. Each needs an explicit grant at install.
pub const KNOWN_PERMISSIONS: &[&str] = &[DOCKER_HOST_ACCESS, PRIVILEGED];

/// `manifest.json` in a package. Unknown fields are ignored, so newer packages still install.
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    /// The HTTP port the container listens on.
    pub port: u16,
    /// Path of the icon inside the package.
    pub icon: String,
    /// Where the package's persistent data dir is mounted in the container. The shared dir is
    /// always at `/shared`.
    #[serde(default = "default_data_dir")]
    pub data_dir: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Free-form, for packages to find each other by (see `labels.rs`).
    #[serde(default)]
    pub labels: Labels,
}

fn default_data_dir() -> String {
    "/data".into()
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Self, String> {
        let manifest: Self =
            serde_json::from_str(json).map_err(|err| format!("invalid manifest.json: {err}"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), String> {
        if !is_valid_name(&self.name) {
            return Err(format!(
                "invalid package name {:?}: use lowercase letters and digits, separated by single - or _",
                self.name
            ));
        }
        if self.version.is_empty()
            || self.version.len() > 64
            || self.version.chars().any(char::is_control)
        {
            return Err("invalid version: must be 1-64 printable characters".into());
        }
        if self.port == 0 {
            return Err("invalid port: must be 1-65535".into());
        }
        if !self.data_dir.starts_with('/')
            || matches!(self.data_dir.trim_end_matches('/'), "" | SHARED_DIR)
        {
            return Err(format!(
                "invalid data_dir {:?}: must be an absolute path other than / and {SHARED_DIR}",
                self.data_dir
            ));
        }
        if let Some(unknown) = self
            .permissions
            .iter()
            .find(|permission| !KNOWN_PERMISSIONS.contains(&permission.as_str()))
        {
            return Err(format!("unknown permission {unknown:?}"));
        }
        labels::validate(&self.labels)
    }
}

/// The name ends up in the URL, the container name and the image name, so keep it to what all three
/// accept: lowercase alphanumeric runs joined by single `-` or `_`, at most 64 characters.
pub fn is_valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.split(['-', '_']).all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for valid in ["hello_world", "a", "app-2", "x_y-z"] {
            assert!(is_valid_name(valid), "{valid}");
        }
        for invalid in [
            "",
            "Hello",
            "-a",
            "a-",
            "a__b",
            "a b",
            "a.b",
            &"a".repeat(65),
        ] {
            assert!(!is_valid_name(invalid), "{invalid}");
        }
    }

    #[test]
    fn defaults_and_validation() {
        let manifest =
            Manifest::parse(r#"{"name":"hi","version":"1","port":80,"icon":"i.svg","extra":1}"#)
                .unwrap();
        assert_eq!(manifest.data_dir, "/data");
        assert!(manifest.permissions.is_empty());
        assert!(manifest.labels.is_empty());

        assert!(Manifest::parse(r#"{"name":"hi","version":"1","port":0,"icon":"i.svg"}"#).is_err());
        assert!(
            Manifest::parse(
                r#"{"name":"hi","version":"1","port":80,"icon":"i.svg","permissions":["root"]}"#
            )
            .is_err()
        );
        let manifest = Manifest::parse(
            r#"{"name":"hi","version":"1","port":80,"icon":"i.svg","permissions":["docker_host_access","privileged"]}"#,
        )
        .unwrap();
        assert_eq!(manifest.permissions, [DOCKER_HOST_ACCESS, PRIVILEGED]);
        assert!(
            Manifest::parse(
                r#"{"name":"hi","version":"1","port":80,"icon":"i.svg","data_dir":"rel"}"#
            )
            .is_err()
        );
        assert!(
            Manifest::parse(
                r#"{"name":"hi","version":"1","port":80,"icon":"i.svg","data_dir":"/shared/"}"#
            )
            .is_err()
        );

        let labelled =
            r#"{"name":"hi","version":"1","port":80,"icon":"i.svg","labels":{"a.b":"1"}}"#;
        assert_eq!(Manifest::parse(labelled).unwrap().labels["a.b"], "1");
        assert!(
            Manifest::parse(
                r#"{"name":"hi","version":"1","port":80,"icon":"i.svg","labels":{"A":"1"}}"#
            )
            .is_err()
        );
    }
}
