//! Which files the viewer may fetch: a path on the system's origin, and only the system file store
//! (`/api/files/<id>`) or a package's own URL (`/pkg/<package>/<path>`). Anything else (another
//! origin, `..`, the system's other `/api/` paths) is refused. The frontend has the same rules in
//! `src/files.ts`; keep them alike.

/// The longest `src` taken.
pub const MAX_LEN: usize = 2048;

/// Where a file comes from.
#[derive(Debug, PartialEq, Eq)]
pub enum Source<'a> {
    /// The system file store's `/api/files/<id>`.
    File { id: &'a str },
    /// `/pkg/<package>/<path>`, with the query if any.
    Package { package: &'a str, path: &'a str },
}

/// `src`, if it's one the viewer may fetch.
pub fn parse(src: &str) -> Result<Source<'_>, &'static str> {
    if src.is_empty() || src.len() > MAX_LEN {
        return Err("src is empty or too long");
    }
    // Printable ASCII only (browsers send URLs percent-encoded), and nothing that a URL parser
    // reads as another host, a fragment or a separator.
    if !src.bytes().all(|byte| byte.is_ascii_graphic()) || src.contains(['\\', '#']) {
        return Err("src has characters a path mustn't have");
    }
    if let Some(id) = src.strip_prefix("/api/files/") {
        let valid = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric());
        return if valid {
            Ok(Source::File { id })
        } else {
            Err("not a file of the file store")
        };
    }
    let Some(rest) = src.strip_prefix("/pkg/") else {
        return Err("src must be /api/files/<id> or /pkg/<package>/<path>");
    };
    let Some((package, path)) = rest.split_once('/') else {
        return Err("src names no path in the package");
    };
    let valid_package = !package.is_empty()
        && package.len() <= 64
        && package
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if !valid_package {
        return Err("not a package name");
    }
    let path_only = path.split_once('?').map_or(path, |(path, _)| path);
    if path_only.is_empty() {
        return Err("src names no path in the package");
    }
    // Dots and slashes, also encoded, could step out of the package once decoded.
    let lower = path_only.to_ascii_lowercase();
    if ["%2e", "%2f", "%5c", "%00"].iter().any(|bad| lower.contains(bad)) {
        return Err("src has encoded dots or slashes");
    }
    if path_only
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err("src has empty or dot segments");
    }
    Ok(Source::Package {
        package,
        path: &src["/pkg/".len() + package.len()..],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_file_store_and_package_urls() {
        assert_eq!(
            parse("/api/files/0123abcdef"),
            Ok(Source::File { id: "0123abcdef" })
        );
        assert_eq!(
            parse("/pkg/kanban/api/attachments/12"),
            Ok(Source::Package {
                package: "kanban",
                path: "/api/attachments/12"
            })
        );
        assert_eq!(
            parse("/pkg/dev_kanban/api/attachments/12?download=1"),
            Ok(Source::Package {
                package: "dev_kanban",
                path: "/api/attachments/12?download=1"
            })
        );
        assert!(parse("/pkg/file-viewer/x.mp4").is_ok());
    }

    #[test]
    fn refuses_everything_else() {
        for src in [
            "",
            "https://example.com/a.png",
            "//example.com/a.png",
            "http:/api/files/abc",
            "api/files/abc",
            "/api/auth/package-token",
            "/api/files",
            "/api/files/",
            "/api/files/abc/meta",
            "/api/files/abc?x=1",
            "/api/files/../auth/login",
            "/api/files/%2e%2e",
            "/api/tokens",
            "/api/packages",
            "/pages/kanban/",
            "/pkg/",
            "/pkg/kanban",
            "/pkg/kanban/",
            "/pkg/kanban/?a=1",
            "/pkg/Kanban/x",
            "/pkg/kan ban/x",
            "/pkg/../api/auth/login",
            "/pkg/kanban/../../api/auth/login",
            "/pkg/kanban/a/../b",
            "/pkg/kanban/./a",
            "/pkg/kanban/a//b",
            "/pkg/kanban/%2e%2e/x",
            "/pkg/kanban/%2E%2E/x",
            "/pkg/kanban/a%2fb",
            "/pkg/kanban/a%5Cb",
            "/pkg/kanban/a\\b",
            "/pkg/kanban/a#b",
            "/pkg/kanban/a b",
            "/pkg/kanban/é",
            "/pkg/kanban/a\nb",
            "javascript:alert(1)",
            "data:text/html,x",
        ] {
            assert!(parse(src).is_err(), "{src:?} was taken");
        }
        let long = format!("/pkg/kanban/{}", "a".repeat(MAX_LEN));
        assert!(parse(&long).is_err());
    }
}
