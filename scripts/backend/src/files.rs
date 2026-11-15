//! A script's files, read-only, for the page to show:
//! - `GET /scripts/{name}/files`: every file in its folder, by path;
//! - `GET /scripts/{name}/files/{*path}`: one file as text (the start of a big one).
//!
//! Only what's inside the script's folder: paths with `..` are refused, and symlinks are neither
//! listed nor followed, so nothing outside the folder can be read through one.

use std::path::{Component, Path, PathBuf};

use axum::{
    Json, Router,
    extract::{Path as UrlPath, State},
    routing::get,
};
use serde::Serialize;
use tokio::io::AsyncReadExt;

use crate::{AppState, error::ApiError, scripts, user::User};

/// The most files listed; a folder with more is listed in part.
pub const MAX_FILES: usize = 500;
/// How deep the listing goes into subfolders.
const MAX_DEPTH: usize = 8;
/// The most of a file that's sent; the rest is cut off.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/scripts/{name}/files", get(list))
        .route("/scripts/{name}/files/{*path}", get(read))
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Entry {
    /// Relative to the script's folder, with `/` between folders.
    pub path: String,
    pub size: u64,
}

#[derive(Serialize)]
pub struct Listing {
    pub files: Vec<Entry>,
    /// Whether there were more files than are listed.
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct FileView {
    pub path: String,
    pub size: u64,
    /// The text, or its start when `truncated`; none for a binary file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    pub truncated: bool,
    /// Not UTF-8 text, so there's no content to show.
    pub binary: bool,
}

/// The script's folder: a real one (not a symlink), named as a script can be.
async fn folder(root: &Path, name: &str) -> Result<PathBuf, ApiError> {
    let missing = || ApiError::NotFound(format!("there's no script named {name:?}"));
    if !scripts::valid_name(name) {
        return Err(missing());
    }
    let dir = root.join(name);
    match tokio::fs::symlink_metadata(&dir).await {
        Ok(meta) if meta.is_dir() => Ok(dir),
        _ => Err(missing()),
    }
}

async fn list(
    State(state): State<AppState>,
    _user: User,
    UrlPath(name): UrlPath<String>,
) -> Result<Json<Listing>, ApiError> {
    let dir = folder(state.runner.scripts_dir(), &name).await?;
    Ok(Json(list_dir(&dir).await?))
}

/// Every regular file under `dir`, sorted by path, at most [`MAX_FILES`].
pub async fn list_dir(dir: &Path) -> std::io::Result<Listing> {
    let mut files = Vec::new();
    let mut truncated = false;
    // Folders still to read, with their path relative to `dir`.
    let mut pending = vec![(dir.to_owned(), String::new(), 0)];
    while let Some((path, prefix, depth)) = pending.pop() {
        let mut entries = tokio::fs::read_dir(&path).await?;
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = format!("{prefix}{name}");
            // `file_type` doesn't follow symlinks: they're neither files nor folders here.
            let kind = entry.file_type().await?;
            if kind.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    pending.push((entry.path(), format!("{relative}/"), depth + 1));
                } else {
                    truncated = true;
                }
            } else if kind.is_file() {
                if files.len() == MAX_FILES {
                    truncated = true;
                    continue;
                }
                let size = entry.metadata().await.map(|meta| meta.len()).unwrap_or(0);
                files.push(Entry {
                    path: relative,
                    size,
                });
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Listing { files, truncated })
}

async fn read(
    State(state): State<AppState>,
    _user: User,
    UrlPath((name, path)): UrlPath<(String, String)>,
) -> Result<Json<FileView>, ApiError> {
    let dir = folder(state.runner.scripts_dir(), &name).await?;
    Ok(Json(read_file(&dir, &path).await?))
}

/// The file at `path` in `dir`, refusing anything that would leave it.
pub async fn read_file(dir: &Path, path: &str) -> Result<FileView, ApiError> {
    let missing = || ApiError::NotFound(format!("there's no file {path:?} in the script's folder"));
    let relative = Path::new(path);
    let inside = !path.is_empty()
        && relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    if !inside {
        return Err(ApiError::BadRequest(format!(
            "{path:?} isn't a path inside the script's folder"
        )));
    }

    // Each step must be a real folder, and the last a regular file: no symlink is followed.
    let mut full = dir.to_owned();
    let components: Vec<_> = relative.components().collect();
    for (index, component) in components.iter().enumerate() {
        full.push(component);
        let meta = tokio::fs::symlink_metadata(&full)
            .await
            .map_err(|_| missing())?;
        let last = index + 1 == components.len();
        if (last && !meta.is_file()) || (!last && !meta.is_dir()) {
            return Err(missing());
        }
    }

    let file = tokio::fs::File::open(&full).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            ApiError::Forbidden(format!("the file {path:?} can't be read: permission denied"))
        } else {
            ApiError::from(err)
        }
    })?;
    let size = file.metadata().await?.len();
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).await?;
    let truncated = (bytes.len() as u64) < size;
    let content = if bytes.contains(&0) {
        None
    } else {
        match String::from_utf8(bytes) {
            Ok(text) => Some(text),
            // The cut can fall inside a character: drop the part of it that's there.
            Err(err) if truncated && err.utf8_error().error_len().is_none() => {
                let valid = err.utf8_error().valid_up_to();
                let mut bytes = err.into_bytes();
                bytes.truncate(valid);
                String::from_utf8(bytes).ok()
            }
            Err(_) => None,
        }
    };
    Ok(FileView {
        path: path.to_owned(),
        size,
        binary: content.is_none(),
        content,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_listing_has_the_files_but_no_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("script.yml"), "image: alpine\n").unwrap();
        std::fs::create_dir_all(root.join("lib/deep")).unwrap();
        std::fs::write(root.join("lib/deep/a.py"), "x = 1\n").unwrap();
        std::fs::write(root.join(".env.example"), "").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("passwd")).unwrap();
        std::os::unix::fs::symlink("/etc", root.join("etc")).unwrap();

        let listing = list_dir(root).await.unwrap();
        assert!(!listing.truncated);
        assert_eq!(
            listing.files,
            [
                Entry {
                    path: ".env.example".into(),
                    size: 0
                },
                Entry {
                    path: "lib/deep/a.py".into(),
                    size: 6
                },
                Entry {
                    path: "script.yml".into(),
                    size: 14
                },
            ]
        );
    }

    #[tokio::test]
    async fn a_listing_of_many_files_is_cut() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..=MAX_FILES {
            std::fs::write(dir.path().join(format!("f{index}")), "").unwrap();
        }
        let listing = list_dir(dir.path()).await.unwrap();
        assert!(listing.truncated);
        assert_eq!(listing.files.len(), MAX_FILES);
    }

    #[tokio::test]
    async fn files_are_read_as_text_cut_or_binary() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("lib")).unwrap();
        std::fs::write(root.join("lib/a.py"), "print('hi')\n").unwrap();
        std::fs::write(root.join("blob"), [0u8, 159, 146, 150]).unwrap();
        // A 2-byte character across the cut.
        let mut big = "a".repeat(MAX_FILE_BYTES as usize - 1);
        big.push('é');
        std::fs::write(root.join("big.txt"), &big).unwrap();

        let file = read_file(root, "lib/a.py").await.unwrap();
        assert_eq!(file.content.as_deref(), Some("print('hi')\n"));
        assert_eq!(file.size, 12);
        assert!(!file.truncated && !file.binary);

        let file = read_file(root, "blob").await.unwrap();
        assert!(file.binary);
        assert_eq!(file.content, None);

        let file = read_file(root, "big.txt").await.unwrap();
        assert!(file.truncated && !file.binary);
        assert_eq!(file.size, MAX_FILE_BYTES + 1);
        assert_eq!(file.content.unwrap().len(), MAX_FILE_BYTES as usize - 1);
    }

    #[tokio::test]
    async fn an_unreadable_file_is_forbidden() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locked");
        std::fs::write(&path, "s").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads it anyway: nothing to check then.
        if std::fs::File::open(&path).is_ok() {
            return;
        }
        let err = read_file(dir.path(), "locked").await.unwrap_err();
        assert!(matches!(err, ApiError::Forbidden(_)), "{err:?}");
    }

    #[tokio::test]
    async fn nothing_outside_the_folder_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demo");
        std::fs::create_dir_all(root.join("lib")).unwrap();
        std::fs::write(dir.path().join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret"), root.join("link")).unwrap();
        std::os::unix::fs::symlink(dir.path(), root.join("up")).unwrap();

        for bad in ["../secret", "/etc/passwd", "lib/../../secret", "./lib", ""] {
            let err = read_file(&root, bad).await.unwrap_err();
            assert!(matches!(err, ApiError::BadRequest(_)), "{bad:?}: {err:?}");
        }
        for missing in ["link", "up/secret", "lib", "nope"] {
            let err = read_file(&root, missing).await.unwrap_err();
            assert!(matches!(err, ApiError::NotFound(_)), "{missing:?}: {err:?}");
        }
    }
}
