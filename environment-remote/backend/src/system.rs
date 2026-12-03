//! Talking to the brxsys system: the container gets its address and a token in BRXSYS_URL and
//! BRXSYS_TOKEN, and its name in BRXSYS_PKG_NAME.

use std::{env, sync::Arc};

use crate::machines::Access;

pub fn non_empty(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

/// What the machines are given: the relay's target (the system) and this package's token. Without
/// them, `BRX_URL` can't work, and no machine is taken.
pub fn access() -> Option<Access> {
    let (Some(url), Some(key)) = (non_empty("BRXSYS_URL"), non_empty("BRXSYS_TOKEN")) else {
        tracing::warn!("BRXSYS_URL or BRXSYS_TOKEN isn't set; machines can't reach the system");
        return None;
    };
    let Some(system) = authority(&url) else {
        tracing::warn!(
            url,
            "BRXSYS_URL isn't an http:// URL; machines can't reach the system"
        );
        return None;
    };
    Some(Access {
        system: Arc::from(system),
        key,
    })
}

/// `host:port` of an `http://` URL.
fn authority(url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest
        .split('/')
        .next()
        .filter(|authority| !authority.is_empty())?;
    Some(if authority.contains(':') {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorities() {
        assert_eq!(
            authority("http://brxsys-system:8080").as_deref(),
            Some("brxsys-system:8080")
        );
        assert_eq!(authority("http://system/").as_deref(), Some("system:80"));
        assert_eq!(authority("https://system"), None);
        assert_eq!(authority("http://"), None);
    }
}
