//! The agent's own tools: files in the shared folder, `/shared`, which every package has mounted and
//! which outlives them. The model sees them as `shared_<name>`, as if they were a package's, and
//! writes paths as they are in the agent's container. Paths must stay under `/shared`, through links
//! too: a link may point elsewhere, but these tools don't follow it there. `share_file` uploads a
//! file to the system's file store, for showing it to the user in the chat; `save_file` saves one
//! from it here, e.g. a file the user attached, to work on it. Both stream the file, as it may be
//! as big as the file store takes (200 MB).

use std::{
    fs,
    io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use brxsys_tool_api::{ToolDefinition, ToolOutput};
use futures_util::Stream;
use regex::{Regex, RegexBuilder};
use reqwest::{
    Body, StatusCode, Url,
    header::{CONTENT_LENGTH, CONTENT_TYPE},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    images::{self, size},
    system_api::SystemApi,
};

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "shared";
/// The folder as the model sees it.
const SHARED: &str = "/shared";

/// Lines `read_file` returns unless asked for fewer, and how long one may be.
const DEFAULT_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 2000;
/// What `read_file` returns at most.
const MAX_READ_BYTES: usize = 256 * 1024;
/// What the file tools handle at most.
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// What `list` and `search` return at most.
const MAX_ENTRIES: usize = 1000;
const MAX_MATCHES: usize = 200;
const MAX_MATCH_CHARS: usize = 300;
/// A directory `list` and `search` don't go into.
const SKIPPED_DIR: &str = ".git";
/// The tool that uploads a file to the system's file store; it needs the system, so the tools
/// call it apart from the others.
pub const SHARE_FILE: &str = "share_file";
/// The tool that saves a file from the system's file store here; the same.
pub const SAVE_FILE: &str = "save_file";
/// What `share_file` uploads and `save_file` saves at most: what the file store takes.
const MAX_SHARE_BYTES: u64 = 200 * 1024 * 1024;
/// The longest file name the system's file store takes, in characters.
const MAX_SHARE_FILENAME_CHARS: usize = 255;
/// An upload or download that takes longer in all is given up.
const SHARE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// A download that sends nothing for this long is given up.
const SAVE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// How much of a file an upload reads at a time.
const SHARE_CHUNK_BYTES: usize = 256 * 1024;
/// What the chat shows as images, as the system serves them inline; other files are links.
const IMAGE_TYPES: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
];

#[derive(Clone)]
pub struct Shared {
    /// Where `/shared` is here; elsewhere only in tests.
    root: PathBuf,
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDefinition {
    ToolDefinition {
        name: name.into(),
        description: description.into(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        requires_approval: false,
    }
}

pub fn definitions() -> Vec<ToolDefinition> {
    let path = json!({ "type": "string", "description": "An absolute path under /shared." });
    let dir = json!({
        "type": "string",
        "description": "An absolute path under /shared.",
        "default": SHARED,
    });
    vec![
        tool(
            "list",
            &format!(
                "List a directory in the shared folder. Directories end with /, links show where \
                 they point, files show their size. With recursive, lists everything under it \
                 (not going into {SKIPPED_DIR}), up to {MAX_ENTRIES} entries."
            ),
            json!({ "path": dir, "recursive": { "type": "boolean", "default": false } }),
            &[],
        ),
        tool(
            "read_file",
            "Read a text file in the shared folder. Returns its lines numbered, like `cat -n`; a \
             long file is read in parts with offset and limit. A PNG, JPEG, GIF or WebP image \
             comes back as an image you can see (e.g. a screenshot, to check how a page looks), \
             with its size.",
            json!({
                "path": path,
                "offset": { "type": "integer", "minimum": 1, "description": "The first line to read (1 is the first)." },
                "limit": { "type": "integer", "minimum": 1, "description": format!("How many lines; {DEFAULT_LINES} by default.") },
            }),
            &["path"],
        ),
        tool(
            "write_file",
            "Write a file in the shared folder, replacing it if it's there, or creating it and its \
             directories. For changing part of a file, use shared_edit_file.",
            json!({ "path": path, "content": { "type": "string" } }),
            &["path", "content"],
        ),
        tool(
            "edit_file",
            "Replace text in a file in the shared folder. old_text must be in the file exactly \
             once (give enough of the surroundings to make it unique), unless replace_all is set, \
             which replaces every one. Read the file first: the text must match exactly, \
             whitespace included.",
            json!({
                "path": path,
                "old_text": { "type": "string" },
                "new_text": { "type": "string" },
                "replace_all": { "type": "boolean", "default": false },
            }),
            &["path", "old_text", "new_text"],
        ),
        tool(
            "search",
            &format!(
                "Search the text files under a directory of the shared folder (or one file) for a \
                 regular expression, line by line. Returns path:line: text for each matching \
                 line, up to {MAX_MATCHES}. Doesn't go into {SKIPPED_DIR}."
            ),
            json!({
                "pattern": { "type": "string", "description": "A regular expression (Rust regex syntax)." },
                "path": dir,
                "files": { "type": "string", "description": "Only files whose name matches this, with * and ?, e.g. *.md." },
                "ignore_case": { "type": "boolean", "default": false },
            }),
            &["pattern"],
        ),
        tool(
            "move",
            "Move or rename a file or directory in the shared folder. The destination mustn't \
             exist; its directories are created.",
            json!({ "from": path, "to": path }),
            &["from", "to"],
        ),
        tool(
            "delete",
            "Delete a file, link or empty directory in the shared folder. With recursive, deletes \
             a directory with everything in it.",
            json!({ "path": path, "recursive": { "type": "boolean", "default": false } }),
            &["path"],
        ),
        tool(
            SHARE_FILE,
            &format!(
                "Share a file in the shared folder with the user: uploads it to the system's file \
                 store and returns its id and the Markdown to put in your reply, which shows an \
                 image in the chat (other files as a link). For showing the user a screenshot, a \
                 design export or a chart; to look at an image yourself, read it with \
                 shared_read_file. At most {} MB.",
                MAX_SHARE_BYTES / 1024 / 1024
            ),
            json!({
                "path": path,
                "filename": { "type": "string", "description": "The name the user sees; the file's own by default." },
            }),
            &["path"],
        ),
        tool(
            SAVE_FILE,
            &format!(
                "Save a file from the system's file store (e.g. one the user attached, by its file \
                 id) to the shared folder, to work on it there: creates its directories, and \
                 refuses to replace a file that's there unless overwrite is set. At most {} MB.",
                MAX_SHARE_BYTES / 1024 / 1024
            ),
            json!({
                "id": { "type": "string", "description": "The file's id: the hex after /api/files/." },
                "path": { "type": "string", "description": "An absolute path under /shared, with the file's name." },
                "overwrite": { "type": "boolean", "default": false },
            }),
            &["id", "path"],
        ),
    ]
}

fn shared() -> String {
    SHARED.into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    #[serde(default = "shared")]
    path: String,
    #[serde(default)]
    recursive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteInput {
    pub path: String,
    pub content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditInput {
    pub path: String,
    pub old_text: String,
    pub new_text: String,
    #[serde(default)]
    pub replace_all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchInput {
    pattern: String,
    #[serde(default = "shared")]
    path: String,
    files: Option<String>,
    #[serde(default)]
    ignore_case: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveInput {
    from: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteInput {
    pub path: String,
    #[serde(default)]
    pub recursive: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShareInput {
    path: String,
    filename: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveInput {
    id: String,
    path: String,
    #[serde(default)]
    overwrite: bool,
}

/// What the file store answers for an upload.
#[derive(Deserialize)]
struct Uploaded {
    id: String,
    filename: String,
    content_type: String,
    size: u64,
    url: String,
}

fn input<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T, String> {
    serde_json::from_value(input).map_err(|err| format!("invalid input: {err}"))
}

impl Shared {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Runs one of the tools, by its name without the prefix. Whatever goes wrong is its error.
    pub async fn call(&self, name: &str, input: Value) -> ToolOutput {
        let shared = self.clone();
        let name = name.to_owned();
        let run = move || match name.as_str() {
            // It may answer with an image.
            "read_file" => shared.read_file(self::input(input)?),
            _ => shared.run(&name, input).map(ToolOutput::text),
        };
        match tokio::task::spawn_blocking(run).await {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => ToolOutput::error(error),
            Err(err) => ToolOutput::error(format!("the tool failed: {err}")),
        }
    }

    /// `share_file`: uploads a file to the system's file store as this package, and answers with
    /// its id and the Markdown that shows it in the chat.
    pub async fn share_file(&self, api: &SystemApi, input: Value) -> ToolOutput {
        let shared = self.clone();
        let read = match tokio::task::spawn_blocking(move || shared.read_shared(input)).await {
            Ok(read) => read,
            Err(err) => return ToolOutput::error(format!("the tool failed: {err}")),
        };
        let result = match read {
            Ok((path, filename, file, len)) => upload(api, &path, &filename, file, len).await,
            Err(err) => Err(err),
        };
        result.unwrap_or_else(ToolOutput::error)
    }

    /// The path, the name to give it, the opened file and its size, of the file `share_file`
    /// uploads.
    fn read_shared(&self, value: Value) -> Result<(String, String, fs::File, u64), String> {
        let input: ShareInput = input(value)?;
        let path = input.path;
        let local = self.resolve(&path, true)?;
        let meta = fs::metadata(&local).map_err(|err| failed(&path, err))?;
        if meta.is_dir() {
            return Err(format!("{path} is a directory: share a file in it"));
        }
        // Devices, FIFOs and sockets: reading them may never end (`/dev/zero`) or never start.
        let not_a_file = || format!("{path} isn't a regular file: only files can be shared");
        if !meta.is_file() {
            return Err(not_a_file());
        }
        let too_big = |len: u64| {
            format!(
                "{path} is too big to share ({}): the file store takes at most {} MB",
                size(len),
                MAX_SHARE_BYTES / 1024 / 1024
            )
        };
        if meta.len() > MAX_SHARE_BYTES {
            return Err(too_big(meta.len()));
        }
        let filename = input
            .filename
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .or_else(|| {
                local
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .ok_or_else(|| format!("{path} has no file name: give a filename"))?;
        if filename.chars().count() > MAX_SHARE_FILENAME_CHARS {
            return Err(format!(
                "the filename is too long: the file store takes at most \
                 {MAX_SHARE_FILENAME_CHARS} characters"
            ));
        }
        let file = fs::File::open(&local).map_err(|err| failed(&path, err))?;
        // It may have been replaced since.
        let meta = file.metadata().map_err(|err| failed(&path, err))?;
        if !meta.is_file() {
            return Err(not_a_file());
        }
        if meta.len() > MAX_SHARE_BYTES {
            return Err(too_big(meta.len()));
        }
        Ok((path, filename, file, meta.len()))
    }

    /// `save_file`: downloads a file from the system's file store as this package, and writes it
    /// in the shared folder.
    pub async fn save_file(&self, api: &SystemApi, input: Value) -> ToolOutput {
        self.try_save_file(api, input)
            .await
            .map_or_else(ToolOutput::error, ToolOutput::text)
    }

    async fn try_save_file(&self, api: &SystemApi, value: Value) -> Result<String, String> {
        let input: SaveInput = input(value)?;
        if input.id.is_empty() || !input.id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(format!("{:?} isn't a file id", input.id));
        }
        let SaveInput { id, path, overwrite } = input;
        // A path naming a directory (`/shared/new/`, `/shared/new/.`) would otherwise save a file
        // named after it.
        if path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..") {
            return Err(format!("{path} names a directory: give the path of a file"));
        }
        let shared = self.clone();
        let target = path.clone();
        // Checked before downloading, so a call that can't save doesn't download, and again
        // before writing. Said back as it's saved, `//shared/./x` as `/shared/x`.
        let path = blocking(move || {
            let local = shared.save_target(&target, overwrite)?;
            Ok(shared.shown(&local))
        })
        .await?;
        let response = download(api, &id).await?;
        // Streamed to a temporary file next to it, which takes its place once it's all there: a
        // download that breaks off (or a call that's stopped) leaves nothing half saved.
        let shared = self.clone();
        let target = path.clone();
        let (temp, file) = blocking(move || shared.save_temp(&target, overwrite)).await?;
        let len = write_download(response, tokio::fs::File::from_std(file), &id, &path).await?;
        let shared = self.clone();
        let target = path.clone();
        blocking(move || shared.finish_save(&target, overwrite, temp)).await?;
        Ok(format!("saved file {id} to {path} ({})", size(len)))
    }

    /// Where `save_file` writes a path: a file that isn't there yet, or one it may replace.
    fn save_target(&self, path: &str, overwrite: bool) -> Result<PathBuf, String> {
        let local = self.resolve(path, true)?;
        match fs::metadata(&local) {
            Ok(meta) if meta.is_dir() => {
                Err(format!("{path} is a directory: give the path of a file in it"))
            }
            Ok(meta) if !meta.is_file() => Err(format!("{path} isn't a regular file")),
            Ok(_) if !overwrite => Err(already_there(path)),
            _ => Ok(local),
        }
    }

    /// Where `save_file` writes a path in the end: the file a link there leads to (a link stays
    /// one, as when it was written through), or the path itself.
    fn save_destination(&self, path: &str, overwrite: bool) -> Result<PathBuf, String> {
        let local = self.save_target(path, overwrite)?;
        Ok(fs::canonicalize(&local).unwrap_or(local))
    }

    /// A new, hidden temporary file in the directory `save_file` saves `path` in (made if need
    /// be), for the download, so it can be renamed into place.
    fn save_temp(&self, path: &str, overwrite: bool) -> Result<(TempFile, fs::File), String> {
        let destination = self.save_destination(path, overwrite)?;
        make_parents(&destination, path)?;
        let dir = destination.parent().unwrap_or(&self.root);
        let name = destination
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(
            ".{name}.{}-{nanos}-{count}.part",
            std::process::id()
        ));
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|err| failed(path, err))?;
        Ok((TempFile(Some(temp)), file))
    }

    /// Puts a downloaded file in its place. Without overwrite, a file that came meanwhile isn't
    /// replaced either.
    fn finish_save(&self, path: &str, overwrite: bool, mut temp: TempFile) -> Result<(), String> {
        let destination = self.save_destination(path, overwrite)?;
        let from = temp.0.clone().unwrap_or_default();
        if overwrite {
            fs::rename(&from, &destination).map_err(|err| failed(path, err))?;
            temp.0 = None;
        } else {
            // A hard link is made only where nothing is; where the file system has none, a
            // rename after checking again.
            match fs::hard_link(&from, &destination) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    return Err(already_there(path));
                }
                Err(_) if fs::symlink_metadata(&destination).is_ok() => {
                    return Err(already_there(path));
                }
                Err(_) => {
                    fs::rename(&from, &destination).map_err(|err| failed(path, err))?;
                    temp.0 = None;
                }
            }
        }
        // Linked: the temporary name is removed here.
        drop(temp);
        Ok(())
    }

    fn run(&self, name: &str, value: Value) -> Result<String, String> {
        match name {
            "list" => self.list(input(value)?),
            "write_file" => self.write_file(input(value)?),
            "edit_file" => self.edit_file(input(value)?, |_| Ok(())),
            "search" => self.search(input(value)?),
            "move" => self.move_entry(input(value)?),
            "delete" => self.delete(input(value)?),
            _ => Err(format!("there's no tool {NAME}_{name}")),
        }
    }

    /// Where a path the model wrote is here. It must be under `/shared` once `.` and `..` are
    /// taken out, and so must what it leads to through links: all of it when `follow`, else up to
    /// its parent, for calls that act on a link itself.
    fn resolve(&self, path: &str, follow: bool) -> Result<PathBuf, String> {
        let outside = || format!("{path} isn't in {SHARED}");
        if !path.starts_with('/') || path.contains('\0') {
            return Err(format!("{path:?} isn't an absolute path"));
        }
        let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
        for component in Path::new(path).components() {
            match component {
                Component::Normal(part) => parts.push(part),
                Component::ParentDir => {
                    parts.pop().ok_or_else(outside)?;
                }
                _ => {}
            }
        }
        if parts.first().and_then(|first| first.to_str()) != Some(&SHARED[1..]) {
            return Err(outside());
        }
        let local: PathBuf = std::iter::once(self.root.as_os_str())
            .chain(parts[1..].iter().copied())
            .collect();

        let root = fs::canonicalize(&self.root)
            .map_err(|err| format!("the shared folder isn't there: {err}"))?;
        let checked = if follow { local.as_path() } else { local.parent().unwrap_or(&local) };
        // The part that exists, with its links followed.
        let mut existing = checked;
        let real = loop {
            match fs::canonicalize(existing) {
                Ok(real) => break real,
                // A link to nothing: writing through it would make its target.
                Err(_) if existing.is_symlink() => {
                    return Err(format!("{path} goes through a link to nothing"));
                }
                Err(_) => existing = existing.parent().ok_or_else(outside)?,
            }
        };
        if !real.starts_with(&root) {
            return Err(format!("{path} leads out of {SHARED} through a link"));
        }
        Ok(local)
    }

    /// How a path `resolve` gave is shown: from `/shared`, without `.`, `..` or doubled slashes.
    fn shown(&self, local: &Path) -> String {
        let rest = local.strip_prefix(&self.root).unwrap_or(Path::new(""));
        Path::new(SHARED).join(rest).to_string_lossy().into_owned()
    }

    /// A path that changes what it names, which mustn't be the shared folder itself.
    fn resolve_inner(&self, path: &str) -> Result<PathBuf, String> {
        let local = self.resolve(path, false)?;
        if local == self.root {
            return Err(format!("that's {SHARED} itself"));
        }
        Ok(local)
    }

    /// A text file's contents.
    pub fn read_text(&self, path: &str) -> Result<String, String> {
        text_file(&self.resolve(path, true)?, path)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.resolve(path, false)
            .is_ok_and(|local| fs::symlink_metadata(local).is_ok())
    }

    /// The directories in a directory, by name; none when it isn't there.
    pub fn dirs(&self, path: &str) -> Result<Vec<String>, String> {
        let dir = self.resolve(path, true)?;
        let mut dirs = Vec::new();
        match walk(&dir, Path::new(""), false, &mut |rel, meta| {
            if meta.is_dir() {
                dirs.push(rel.display().to_string());
            }
            true
        }) {
            Ok(_) => Ok(dirs),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(dirs),
            Err(err) => Err(failed(path, err)),
        }
    }

    /// The files under a directory, by their paths in it, up to [`MAX_ENTRIES`].
    pub fn files(&self, path: &str) -> Result<Vec<String>, String> {
        let dir = self.resolve(path, true)?;
        let mut files = Vec::new();
        walk(&dir, Path::new(""), true, &mut |rel, meta| {
            if !meta.is_dir() {
                files.push(rel.display().to_string());
            }
            files.len() < MAX_ENTRIES
        })
        .map_err(|err| failed(path, err))?;
        Ok(files)
    }

    fn list(&self, input: ListInput) -> Result<String, String> {
        let dir = self.resolve(&input.path, true)?;
        if !fs::metadata(&dir).map_err(|err| failed(&input.path, err))?.is_dir() {
            return Err(format!("{} isn't a directory", input.path));
        }
        let mut lines = Vec::new();
        let complete = walk(&dir, Path::new(""), input.recursive, &mut |rel, meta| {
            if lines.len() == MAX_ENTRIES {
                return false;
            }
            let name = rel.display();
            lines.push(if meta.is_dir() {
                format!("{name}/")
            } else if meta.is_symlink() {
                let target = fs::read_link(dir.join(rel)).unwrap_or_default();
                format!("{name} -> {}", target.display())
            } else {
                format!("{name} ({})", size(meta.len()))
            });
            true
        })
        .map_err(|err| failed(&input.path, err))?;
        if lines.is_empty() {
            return Ok(format!("{} is empty", input.path));
        }
        if !complete {
            lines.push(format!("[cut at {MAX_ENTRIES} entries]"));
        }
        Ok(lines.join("\n"))
    }

    /// A text file's lines, or an image file as an image.
    fn read_file(&self, input: ReadInput) -> Result<ToolOutput, String> {
        let contents = file_bytes(&self.resolve(&input.path, true)?, &input.path)?;
        if let Some(image) = images::file_output(&input.path, &contents) {
            return Ok(image);
        }
        let text = text_of(contents, &input.path)?;
        Ok(ToolOutput::text(numbered(
            &text,
            input.offset.unwrap_or(1),
            input.limit.unwrap_or(DEFAULT_LINES),
        )))
    }

    pub fn write_file(&self, input: WriteInput) -> Result<String, String> {
        let file = self.resolve(&input.path, true)?;
        if input.content.len() as u64 > MAX_FILE_BYTES {
            return Err(format!("that's more than {MAX_FILE_BYTES} bytes"));
        }
        if file.is_dir() {
            return Err(format!("{} is a directory", input.path));
        }
        make_parents(&file, &input.path)?;
        fs::write(&file, &input.content).map_err(|err| failed(&input.path, err))?;
        Ok(format!("wrote {}", input.path))
    }

    /// Edits a file, if `check` takes the edited text.
    pub fn edit_file(
        &self,
        input: EditInput,
        check: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<String, String> {
        if input.old_text.is_empty() {
            return Err("old_text is empty".into());
        }
        let file = self.resolve(&input.path, true)?;
        let text = text_file(&file, &input.path)?;
        let count = text.matches(&input.old_text).count();
        match (count, input.replace_all) {
            (0, _) => {
                return Err(format!(
                    "old_text isn't in {}: read the file and copy the text exactly",
                    input.path
                ));
            }
            (1, _) | (_, true) => {}
            (count, false) => {
                return Err(format!(
                    "old_text is in {} {count} times: give more of the surroundings, or set \
                     replace_all",
                    input.path
                ));
            }
        }
        let edited = text.replace(&input.old_text, &input.new_text);
        check(&edited)?;
        fs::write(&file, edited).map_err(|err| failed(&input.path, err))?;
        Ok(format!(
            "edited {}: {count} replacement{}",
            input.path,
            if count == 1 { "" } else { "s" }
        ))
    }

    fn search(&self, input: SearchInput) -> Result<String, String> {
        let pattern = RegexBuilder::new(&input.pattern)
            .case_insensitive(input.ignore_case)
            .build()
            .map_err(|err| format!("invalid pattern: {err}"))?;
        let files = input.files.as_deref().map(glob).transpose()?;
        let start = self.resolve(&input.path, true)?;
        let shown = input.path.trim_end_matches('/');
        let mut matches = Vec::new();
        let mut search_file = |file: &Path, shown: &str| {
            let Some(text) = searchable(file) else {
                return true;
            };
            for (index, line) in text.lines().enumerate() {
                if pattern.is_match(line) {
                    if matches.len() == MAX_MATCHES {
                        return false;
                    }
                    let line = match line.char_indices().nth(MAX_MATCH_CHARS) {
                        Some((cut, _)) => format!("{}[...]", &line[..cut]),
                        None => line.to_owned(),
                    };
                    matches.push(format!("{shown}:{}: {line}", index + 1));
                }
            }
            true
        };

        let meta = fs::metadata(&start).map_err(|err| failed(&input.path, err))?;
        let complete = if meta.is_dir() {
            walk(&start, Path::new(""), true, &mut |rel, meta| {
                let named = |files: &Regex| {
                    rel.file_name()
                        .is_some_and(|name| files.is_match(&name.to_string_lossy()))
                };
                if !meta.is_file() || !files.as_ref().is_none_or(named) {
                    return true;
                }
                search_file(&start.join(rel), &format!("{shown}/{}", rel.display()))
            })
            .map_err(|err| failed(&input.path, err))?
        } else {
            search_file(&start, shown)
        };
        if matches.is_empty() {
            return Ok("no matches".into());
        }
        if !complete {
            matches.push(format!("[stopped at {MAX_MATCHES} matches: narrow the search]"));
        }
        Ok(matches.join("\n"))
    }

    fn move_entry(&self, input: MoveInput) -> Result<String, String> {
        let from = self.resolve_inner(&input.from)?;
        let to = self.resolve_inner(&input.to)?;
        fs::symlink_metadata(&from).map_err(|err| failed(&input.from, err))?;
        if fs::symlink_metadata(&to).is_ok() {
            return Err(format!("{} is already there", input.to));
        }
        make_parents(&to, &input.to)?;
        fs::rename(&from, &to).map_err(|err| failed(&input.from, err))?;
        Ok(format!("moved {} to {}", input.from, input.to))
    }

    pub fn delete(&self, input: DeleteInput) -> Result<String, String> {
        let path = self.resolve_inner(&input.path)?;
        let meta = fs::symlink_metadata(&path).map_err(|err| failed(&input.path, err))?;
        let deleted = match (meta.is_dir(), input.recursive) {
            (true, true) => fs::remove_dir_all(&path),
            (true, false) => fs::remove_dir(&path),
            (false, _) => fs::remove_file(&path),
        };
        deleted.map_err(|err| match err.kind() {
            io::ErrorKind::DirectoryNotEmpty => format!(
                "{} isn't empty: set recursive to delete it with everything in it",
                input.path
            ),
            _ => failed(&input.path, err),
        })?;
        Ok(format!("deleted {}", input.path))
    }
}

/// A temporary file of `save_file`'s, removed when it's dropped unless taken (`None`): also when
/// the call is stopped midway.
struct TempFile(Option<PathBuf>);

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// A file's bytes as a stream of chunks, so an upload doesn't read it whole into memory. One that
/// grows over [`MAX_SHARE_BYTES`] while it's read breaks off with an error.
fn file_chunks(file: tokio::fs::File) -> impl Stream<Item = io::Result<Vec<u8>>> + Send + 'static {
    futures_util::stream::try_unfold((file, 0u64), |(mut file, sent)| async move {
        let mut chunk = vec![0; SHARE_CHUNK_BYTES];
        let read = file.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        let sent = sent + read as u64;
        if sent > MAX_SHARE_BYTES {
            return Err(io::Error::other("the file grew over the limit"));
        }
        chunk.truncate(read);
        Ok(Some((chunk, (file, sent))))
    })
}

/// Uploads a file to the system's `POST /api/files` as this package (from `path`, for the
/// answer), with the content type its name says, streaming it from the file. Its length is sent
/// too, so the system can refuse it at once, and a file that changes size meanwhile fails.
async fn upload(
    api: &SystemApi,
    path: &str,
    filename: &str,
    file: fs::File,
    len: u64,
) -> Result<ToolOutput, String> {
    let (system, token) = api.system()?;
    let mut url = Url::parse(&format!("{system}/api/files"))
        .map_err(|err| format!("invalid system URL: {err}"))?;
    url.query_pairs_mut().append_pair("filename", filename);
    let response = api
        .http
        .post(url)
        .timeout(SHARE_TIMEOUT)
        .bearer_auth(token)
        .header(CONTENT_TYPE, guess_content_type(filename))
        .header(CONTENT_LENGTH, len)
        .body(Body::wrap_stream(file_chunks(tokio::fs::File::from_std(file))))
        .send()
        .await
        .map_err(|err| format!("couldn't upload {path}: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        let body: Value = response.json().await.unwrap_or_default();
        let reason = body["error"]
            .as_str()
            .map_or_else(|| format!("the system answered {status}"), str::to_owned);
        return Err(format!("couldn't upload {path}: {reason}"));
    }
    let file: Uploaded = response
        .json()
        .await
        .map_err(|err| format!("the system answered something else: {err}"))?;
    Ok(ToolOutput::text(format!(
        "Uploaded it as file {} ({}, {}). To show it to the user, put this in your reply:\n\n{}",
        file.id,
        file.content_type,
        size(file.size),
        markdown(&file)
    )))
}

/// Runs file work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|err| format!("the tool failed: {err}"))?
}

fn already_there(path: &str) -> String {
    format!("{path} is already there: set overwrite to replace it")
}

/// The system's answer to `GET /api/files/<id>` as this package, for a file it says is at most
/// [`MAX_SHARE_BYTES`]; [`write_download`] takes its bytes.
async fn download(api: &SystemApi, id: &str) -> Result<reqwest::Response, String> {
    let (system, token) = api.system()?;
    let response = api
        .http
        .get(format!("{system}/api/files/{id}"))
        .timeout(SHARE_TIMEOUT)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|err| format!("couldn't download file {id}: {err}"))?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND || status == StatusCode::BAD_REQUEST {
        return Err(format!("there's no file {id} in the file store"));
    }
    if !status.is_success() {
        return Err(format!("couldn't download file {id}: the system answered {status}"));
    }
    if response.content_length().is_some_and(|len| len > MAX_SHARE_BYTES) {
        return Err(too_big_to_save(id));
    }
    Ok(response)
}

fn too_big_to_save(id: &str) -> String {
    format!(
        "file {id} is too big to save: at most {} MB",
        MAX_SHARE_BYTES / 1024 / 1024
    )
}

/// Writes a download's bytes to `file` as they come, up to [`MAX_SHARE_BYTES`], and says how many
/// there were. A download that stalls for [`SAVE_IDLE_TIMEOUT`] is given up.
async fn write_download(
    mut response: reqwest::Response,
    mut file: tokio::fs::File,
    id: &str,
    path: &str,
) -> Result<u64, String> {
    let mut len = 0u64;
    loop {
        let chunk = tokio::time::timeout(SAVE_IDLE_TIMEOUT, response.chunk())
            .await
            .map_err(|_| format!("couldn't download file {id}: it stalled"))?
            .map_err(|err| format!("couldn't download file {id}: {err}"))?;
        let Some(chunk) = chunk else { break };
        len += chunk.len() as u64;
        if len > MAX_SHARE_BYTES {
            return Err(too_big_to_save(id));
        }
        file.write_all(&chunk)
            .await
            .map_err(|err| failed(path, err))?;
    }
    file.flush().await.map_err(|err| failed(path, err))?;
    Ok(len)
}

/// An image for those the chat shows, a link for the rest, with the name as the text.
fn markdown(file: &Uploaded) -> String {
    let mut name = String::new();
    for c in file.filename.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '<' | '>' | '&') {
            name.push('\\');
        }
        name.push(c);
    }
    let essence = file
        .content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let image = if IMAGE_TYPES.contains(&essence.as_str()) { "!" } else { "" };
    format!("{image}[{name}]({})", file.url)
}

/// The content type a file's name says, as the system would guess it; the system guesses the
/// rest itself from the name when it's sent as bytes.
fn guess_content_type(filename: &str) -> &'static str {
    let extension = match filename.rsplit_once('.') {
        Some((_, extension)) => extension.to_ascii_lowercase(),
        None => return "application/octet-stream",
    };
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// What went wrong with a path, for the model.
fn failed(path: &str, err: io::Error) -> String {
    match err.kind() {
        io::ErrorKind::NotFound => format!("{path} doesn't exist"),
        io::ErrorKind::NotADirectory => format!("a part of {path} isn't a directory"),
        _ => format!("{path}: {err}"),
    }
}

/// Visits what's under `dir`, sorted by name, each with its path relative to where it started and
/// its metadata (a link's own, not followed). With `recursive`, goes into directories first (not
/// into links, nor [`SKIPPED_DIR`]), skipping those it can't read. Stops when `visit` says so, and
/// then returns false.
fn walk(
    dir: &Path,
    rel: &Path,
    recursive: bool,
    visit: &mut dyn FnMut(&Path, &fs::Metadata) -> bool,
) -> io::Result<bool> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let rel = rel.join(entry.file_name());
        if !visit(&rel, &meta) {
            return Ok(false);
        }
        if recursive
            && meta.is_dir()
            && entry.file_name() != SKIPPED_DIR
            && let Ok(false) = walk(&entry.path(), &rel, true, visit)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A file's text, for the file tools.
fn text_file(file: &Path, path: &str) -> Result<String, String> {
    text_of(file_bytes(file, path)?, path)
}

/// A file's bytes, for the file tools: not a directory's, nor over [`MAX_FILE_BYTES`].
fn file_bytes(file: &Path, path: &str) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(file).map_err(|err| failed(path, err))?;
    if meta.is_dir() {
        return Err(format!("{path} is a directory: use {NAME}_list"));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{path} is too big ({} bytes)", meta.len()));
    }
    fs::read(file).map_err(|err| failed(path, err))
}

/// The text of a file's bytes, unless it's a binary file or not UTF-8.
fn text_of(contents: Vec<u8>, path: &str) -> Result<String, String> {
    if is_binary(&contents) {
        return Err(format!("{path} is a binary file ({} bytes)", contents.len()));
    }
    // Not lossily: writing an edit back would change the bytes that aren't text.
    String::from_utf8(contents).map_err(|_| format!("{path} isn't UTF-8 text"))
}

/// A file's text if it's one to search: not too big, and not binary.
fn searchable(file: &Path) -> Option<String> {
    let meta = fs::metadata(file).ok()?;
    if meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let contents = fs::read(file).ok()?;
    (!is_binary(&contents)).then(|| String::from_utf8_lossy(&contents).into_owned())
}

fn is_binary(contents: &[u8]) -> bool {
    contents[..contents.len().min(8192)].contains(&0)
}

/// Makes the directories a new file or directory goes in.
fn make_parents(local: &Path, path: &str) -> Result<(), String> {
    match local.parent() {
        Some(parent) => fs::create_dir_all(parent).map_err(|err| failed(path, err)),
        None => Ok(()),
    }
}

/// A file-name pattern with `*` and `?`, as a regular expression.
fn glob(pattern: &str) -> Result<Regex, String> {
    let mut expression = String::from("^");
    for c in pattern.chars() {
        match c {
            '*' => expression.push_str(".*"),
            '?' => expression.push('.'),
            c => expression.push_str(&regex::escape(&c.to_string())),
        }
    }
    expression.push('$');
    Regex::new(&expression).map_err(|err| format!("invalid files pattern: {err}"))
}

/// Lines from `offset` (1-based), numbered, as many as fit.
fn numbered(text: &str, offset: usize, limit: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return "[the file is empty]".into();
    }
    let first = offset.max(1);
    if first > lines.len() {
        return format!("[the file has {} lines]", lines.len());
    }
    let mut out = String::new();
    let mut last = first - 1;
    for (index, line) in lines.iter().enumerate().skip(first - 1).take(limit) {
        let line = match line.char_indices().nth(MAX_LINE_CHARS) {
            Some((cut, _)) => format!("{}[... line cut]", &line[..cut]),
            None => (*line).to_owned(),
        };
        let entry = format!("{:>6}\t{line}\n", index + 1);
        if out.len() + entry.len() > MAX_READ_BYTES {
            break;
        }
        out.push_str(&entry);
        last = index + 1;
    }
    if last < lines.len() {
        out.push_str(&format!(
            "[lines {first}-{last} of {}: read on with offset {}]",
            lines.len(),
            last + 1
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use base64::{Engine, engine::general_purpose::STANDARD};
    use brxsys_provider_api::ContentBlock;
    use brxsys_tool_api::Content;

    use super::*;

    fn shared() -> (tempfile::TempDir, Shared) {
        let dir = tempfile::tempdir().unwrap();
        let shared = Shared::new(dir.path().join("shared"));
        fs::create_dir(&shared.root).unwrap();
        (dir, shared)
    }

    #[test]
    fn keeps_paths_in_the_shared_folder() {
        let (dir, shared) = shared();
        fs::write(dir.path().join("secret"), "x").unwrap();
        symlink(dir.path().join("secret"), shared.root.join("out")).unwrap();
        symlink(dir.path().join("missing"), shared.root.join("dangling")).unwrap();
        fs::create_dir(shared.root.join("a")).unwrap();
        symlink("a", shared.root.join("in")).unwrap();

        assert_eq!(shared.resolve("/shared/a/../b", true), Ok(shared.root.join("b")));
        assert_eq!(shared.resolve("/shared", true), Ok(shared.root.clone()));
        for path in ["shared/a", "/data/x", "/shared/../data", "/sharedx/a", "/"] {
            assert!(shared.resolve(path, true).is_err(), "{path}");
        }
        assert!(shared.resolve("/shared/out", true).is_err());
        assert!(shared.resolve("/shared/dangling", true).is_err());
        assert!(shared.resolve("/shared/in", true).is_ok());
        // A link itself can be moved or deleted.
        assert!(shared.run("delete", json!({"path": "/shared/out"})).is_ok());
        assert!(dir.path().join("secret").exists());
        assert!(shared.run("delete", json!({"path": "/shared"})).is_err());
    }

    #[tokio::test]
    async fn writes_edits_and_reads_files() {
        let (_dir, shared) = shared();
        let write = json!({"path": "/shared/a/b/notes.md", "content": "one\ntwo\none\n"});
        assert_eq!(shared.run("write_file", write), Ok("wrote /shared/a/b/notes.md".into()));

        let edit = |old: &str, all: bool| {
            shared.run(
                "edit_file",
                json!({"path": "/shared/a/b/notes.md", "old_text": old, "new_text": "1", "replace_all": all}),
            )
        };
        assert!(edit("one", false).unwrap_err().contains("2 times"));
        assert!(edit("three", false).unwrap_err().contains("isn't in"));
        assert_eq!(edit("one", true), Ok("edited /shared/a/b/notes.md: 2 replacements".into()));

        let read = shared.call("read_file", json!({"path": "/shared/a/b/notes.md", "offset": 2}));
        assert_eq!(read.await, ToolOutput::text("     2\ttwo\n     3\t1\n"));
        let dir = shared.call("read_file", json!({"path": "/shared/a"})).await;
        assert!(dir.is_error && text(&dir).contains("is a directory"));
    }

    #[tokio::test]
    async fn reads_images_as_images() {
        let (_dir, shared) = shared();
        let png = STANDARD.decode(images::tests::png_data(40, 30, false)).unwrap();
        // By its content, whatever its name says.
        fs::write(shared.root.join("shot.txt"), &png).unwrap();
        let output = shared.call("read_file", json!({"path": "/shared/shot.txt"})).await;
        assert!(!output.is_error);
        let line = format!("/shared/shot.txt: PNG image, 40x30 pixels, {}", size(png.len() as u64));
        assert_eq!(
            output.content,
            [Content::Text { text: line }, Content::image("image/png", STANDARD.encode(&png))]
        );

        // A big screenshot gets to the model scaled down, as any tool's image.
        let big = STANDARD.decode(images::tests::png_data(4000, 1000, false)).unwrap();
        fs::write(shared.root.join("big.png"), &big).unwrap();
        let output = shared.call("read_file", json!({"path": "/shared/big.png"})).await;
        let (api, _) = images::tests::fake_system().await;
        match &crate::tools::result_content(&api, &output).await[..] {
            [images::Block::Content(ContentBlock::Text { text }), images::Block::Image(image)] => {
                assert!(text.starts_with("/shared/big.png: PNG image, 4000x1000 pixels, "));
                assert_eq!((image.width, image.height), (images::MAX_EDGE, images::MAX_EDGE / 4));
            }
            content => panic!("{content:?}"),
        }

        // Other binary files, and broken images, read as before.
        fs::write(shared.root.join("a.png"), b"\x89PNG\r\n\x1a\n\0\0").unwrap();
        fs::write(shared.root.join("b.bin"), b"\0\x01").unwrap();
        for (path, error) in [
            ("/shared/a.png", "/shared/a.png is a binary file (10 bytes)"),
            ("/shared/b.bin", "/shared/b.bin is a binary file (2 bytes)"),
        ] {
            let output = shared.call("read_file", json!({"path": path})).await;
            assert!(output.is_error);
            assert_eq!(text(&output), error);
        }
    }

    #[test]
    fn lists_searches_moves_and_deletes() {
        let (_dir, shared) = shared();
        fs::create_dir_all(shared.root.join("p/.git")).unwrap();
        fs::write(shared.root.join("p/.git/HEAD"), "needle").unwrap();
        fs::write(shared.root.join("p/a.md"), "hay\nneedle here\n").unwrap();
        fs::write(shared.root.join("p/b.txt"), "Needle").unwrap();
        fs::write(shared.root.join("p/c.bin"), b"needle\0").unwrap();

        assert_eq!(shared.run("list", json!({})), Ok("p/".into()));
        let all = shared.run("list", json!({"path": "/shared/p/", "recursive": true}));
        assert_eq!(all, Ok(".git/\na.md (16 B)\nb.txt (6 B)\nc.bin (7 B)".into()));

        let search = |input: Value| shared.run("search", input);
        assert_eq!(
            search(json!({"pattern": "needle"})),
            Ok("/shared/p/a.md:2: needle here".into())
        );
        assert_eq!(
            search(json!({"pattern": "needle", "ignore_case": true, "files": "*.txt"})),
            Ok("/shared/p/b.txt:1: Needle".into())
        );
        assert_eq!(
            search(json!({"pattern": "hay", "path": "/shared/p/a.md"})),
            Ok("/shared/p/a.md:1: hay".into())
        );
        assert_eq!(search(json!({"pattern": "nothing"})), Ok("no matches".into()));

        let moved = shared.run("move", json!({"from": "/shared/p/a.md", "to": "/shared/q/a.md"}));
        assert_eq!(moved, Ok("moved /shared/p/a.md to /shared/q/a.md".into()));
        let taken = shared.run("move", json!({"from": "/shared/p/b.txt", "to": "/shared/q/a.md"}));
        assert!(taken.unwrap_err().contains("already there"));

        let not_empty = shared.run("delete", json!({"path": "/shared/p"}));
        assert!(not_empty.unwrap_err().contains("set recursive"));
        assert!(shared.run("delete", json!({"path": "/shared/p", "recursive": true})).is_ok());
        assert_eq!(shared.run("list", json!({})), Ok("q/".into()));
        assert!(shared.run("list", json!({"path": "/shared/p"})).unwrap_err().contains("doesn't exist"));
    }

    /// A file store that keeps what it got (query, content type, token, declared and counted
    /// size) and answers like the system's; `filename=full.png` gets its 413. It counts the body
    /// as it streams in, without keeping it.
    async fn file_store() -> (String, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
        use axum::{
            Json, Router,
            body::Body,
            extract::RawQuery,
            http::{HeaderMap, StatusCode},
            response::IntoResponse,
            routing::post,
        };
        use futures_util::StreamExt;
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = std::sync::Arc::clone(&seen);
        let app = Router::new().route(
            "/api/files",
            post(move |query: RawQuery, headers: HeaderMap, body: Body| {
                let log = std::sync::Arc::clone(&log);
                async move {
                    let header = |name: &str| headers[name].to_str().unwrap().to_owned();
                    let mut stream = body.into_data_stream();
                    let mut size = 0;
                    while let Some(chunk) = stream.next().await {
                        size += chunk.unwrap().len();
                    }
                    let query = query.0.unwrap_or_default();
                    let filename = Url::parse(&format!("http://x/?{query}"))
                        .unwrap()
                        .query_pairs()
                        .find(|(key, _)| key == "filename")
                        .map(|(_, value)| value.into_owned())
                        .unwrap_or_default();
                    log.lock().unwrap().push(json!({
                        "query": query,
                        "filename": filename,
                        "content_type": header("content-type"),
                        "auth": header("authorization"),
                        "length": header("content-length"),
                        "size": size,
                    }));
                    if filename == "full.png" {
                        let error = json!({"error": "files can be at most 200 MB"});
                        return (StatusCode::PAYLOAD_TOO_LARGE, Json(error)).into_response();
                    }
                    let id = "0123456789abcdef0123456789abcdef";
                    let file = json!({
                        "id": id, "filename": filename, "content_type": header("content-type"),
                        "size": size, "created_at": "2026-11-15T00:00:00Z",
                        "url": format!("/api/files/{id}"),
                    });
                    (StatusCode::CREATED, Json(file)).into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, seen)
    }

    fn text(output: &ToolOutput) -> &str {
        match &output.content[..] {
            [brxsys_tool_api::Content::Text { text }] => text,
            _ => panic!("no text in {output:?}"),
        }
    }

    #[tokio::test]
    async fn shares_files_through_the_file_store() {
        let (dir, shared) = shared();
        let (url, seen) = file_store().await;
        let api = SystemApi::at(&url, "secret");
        fs::create_dir(shared.root.join("shots")).unwrap();
        fs::write(shared.root.join("shots/page.PNG"), b"\x89PNG data").unwrap();
        fs::write(shared.root.join("report.pdf"), b"%PDF").unwrap();

        let output = shared
            .share_file(&api, json!({"path": "/shared/shots/page.PNG"}))
            .await;
        assert!(!output.is_error, "{output:?}");
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            text(&output),
            format!(
                "Uploaded it as file {id} (image/png, 9 B). To show it to the \
                 user, put this in your reply:\n\n![page.PNG](/api/files/{id})"
            )
        );
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["filename"], "page.PNG");
        assert_eq!(got["content_type"], "image/png");
        assert_eq!(got["auth"], "Bearer secret");
        assert_eq!(got["length"], "9");
        assert_eq!(got["size"], 9);

        // Another name, encoded in the query and escaped in the Markdown; not an image: a link.
        let input = json!({"path": "/shared/report.pdf", "filename": " a&lt;b [1].pdf "});
        let output = shared.share_file(&api, input).await;
        assert!(!output.is_error, "{output:?}");
        assert!(
            text(&output).ends_with(&format!("\n\n[a\\&lt;b \\[1\\].pdf](/api/files/{id})")),
            "{}",
            text(&output)
        );
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["query"], "filename=a%26lt%3Bb+%5B1%5D.pdf");
        assert_eq!(got["content_type"], "application/pdf");

        // The system's refusal is the tool's error.
        let input = json!({"path": "/shared/report.pdf", "filename": "full.png"});
        let output = shared.share_file(&api, input).await;
        assert!(output.is_error);
        assert_eq!(
            text(&output),
            "couldn't upload /shared/report.pdf: files can be at most 200 MB"
        );

        // A big one (sparse, so it takes no disk) is streamed whole.
        let video = fs::File::create(shared.root.join("video.mp4")).unwrap();
        video.set_len(150 * 1024 * 1024).unwrap();
        let output = shared
            .share_file(&api, json!({"path": "/shared/video.mp4"}))
            .await;
        assert!(!output.is_error, "{output:?}");
        assert!(text(&output).contains("(application/octet-stream, 150.0 MB)"), "{}", text(&output));
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["length"], (150 * 1024 * 1024).to_string());
        assert_eq!(got["size"], 150 * 1024 * 1024);

        // What never reaches the system.
        seen.lock().unwrap().clear();
        fs::write(dir.path().join("secret.png"), "x").unwrap();
        symlink(dir.path().join("secret.png"), shared.root.join("out.png")).unwrap();
        let big = fs::File::create(shared.root.join("big.bin")).unwrap();
        big.set_len(MAX_SHARE_BYTES + 1).unwrap();
        // Reading a FIFO would wait for a writer, a device might never end.
        let fifo = std::process::Command::new("mkfifo")
            .arg(shared.root.join("fifo"))
            .status()
            .unwrap();
        assert!(fifo.success());
        let _socket = std::os::unix::net::UnixListener::bind(shared.root.join("socket")).unwrap();
        let long = format!("{}.png", "a".repeat(MAX_SHARE_FILENAME_CHARS));
        for (input, error) in [
            (json!({"path": "/shared/missing.png"}), "doesn't exist"),
            (json!({"path": "/shared/shots"}), "is a directory"),
            (json!({"path": "/shared"}), "is a directory"),
            (json!({"path": "/shared/out.png"}), "leads out of /shared"),
            (json!({"path": "/etc/passwd"}), "isn't in /shared"),
            (json!({"path": "/shared/big.bin"}), "too big to share (200.0 MB)"),
            (json!({"path": "/shared/report.pdf", "name": "x"}), "unknown field `name`"),
            (json!({"path": "/shared/fifo"}), "isn't a regular file"),
            (json!({"path": "/shared/socket"}), "isn't a regular file"),
            (json!({"path": "/shared/report.pdf", "filename": long}), "filename is too long"),
        ] {
            let output = shared.share_file(&api, input.clone()).await;
            assert!(output.is_error, "{input}");
            assert!(text(&output).contains(error), "{input}: {}", text(&output));
        }
        assert!(seen.lock().unwrap().is_empty());

        // No system to upload to.
        let nowhere = SystemApi::at("http://127.0.0.1:9", "secret");
        let output = shared
            .share_file(&nowhere, json!({"path": "/shared/report.pdf"}))
            .await;
        assert!(output.is_error && text(&output).starts_with("couldn't upload /shared/report.pdf: "));
    }

    #[tokio::test]
    async fn saves_files_from_the_file_store() {
        let (dir, shared) = shared();
        let (api, store) = images::tests::fake_system().await;
        // Ids by their place in the store, from 1.
        store.lock().unwrap().push(("application/msword".into(), b"report v1".to_vec()));
        store.lock().unwrap().push(("text/plain".into(), b"v2".to_vec()));
        let (first, second) = (format!("{:032x}", 1), format!("{:032x}", 2));
        let save = |input: Value| shared.save_file(&api, input);

        // Directories are made.
        let output = save(json!({"id": first, "path": "/shared/in/a/report.doc"})).await;
        assert_eq!(text(&output), format!("saved file {first} to /shared/in/a/report.doc (9 B)"));
        assert!(!output.is_error);
        assert_eq!(fs::read(shared.root.join("in/a/report.doc")).unwrap(), b"report v1");

        // There already: kept unless overwrite is set.
        let again = json!({"id": second, "path": "/shared/in/a/report.doc"});
        let output = save(again.clone()).await;
        assert!(output.is_error);
        assert!(text(&output).contains("is already there: set overwrite"), "{}", text(&output));
        assert_eq!(fs::read(shared.root.join("in/a/report.doc")).unwrap(), b"report v1");
        let mut overwrite = again;
        overwrite["overwrite"] = json!(true);
        let output = save(overwrite).await;
        assert!(!output.is_error, "{output:?}");
        assert_eq!(fs::read(shared.root.join("in/a/report.doc")).unwrap(), b"v2");

        // Said back without doubled slashes or dots.
        let output = save(json!({"id": first, "path": "//shared/./in/../in/b.doc"})).await;
        assert_eq!(text(&output), format!("saved file {first} to /shared/in/b.doc (9 B)"));

        // What isn't saved.
        fs::write(dir.path().join("secret"), "x").unwrap();
        symlink(dir.path(), shared.root.join("out")).unwrap();
        symlink(dir.path().join("nothing"), shared.root.join("dangling")).unwrap();
        let missing = "f".repeat(32);
        for (input, error) in [
            (json!({"id": missing, "path": "/shared/x"}), "there's no file"),
            (json!({"id": "../x", "path": "/shared/x"}), "isn't a file id"),
            (json!({"id": "", "path": "/shared/x"}), "isn't a file id"),
            (json!({"id": first, "path": "/etc/x"}), "isn't in /shared"),
            (json!({"id": first, "path": "/shared/out/secret", "overwrite": true}), "leads out of /shared"),
            (json!({"id": first, "path": "/shared/in", "overwrite": true}), "is a directory"),
            (json!({"id": first, "path": "/shared/dangling"}), "link to nothing"),
            (json!({"id": first, "path": "/shared", "overwrite": true}), "is a directory"),
            (json!({"id": first, "path": "relative"}), "isn't an absolute path"),
            (json!({"id": first, "path": "/shared/newdir/"}), "names a directory"),
            (json!({"id": first, "path": "/shared/newdir/."}), "names a directory"),
            (json!({"id": first}), "missing field `path`"),
            (json!({"id": first, "path": "/shared/y", "name": "y"}), "unknown field `name`"),
        ] {
            let output = save(input.clone()).await;
            assert!(output.is_error, "{input}");
            assert!(text(&output).contains(error), "{input}: {}", text(&output));
        }
        assert_eq!(fs::read(dir.path().join("secret")).unwrap(), b"x");
        assert!(!dir.path().join("nothing").exists());
        assert!(!shared.root.join("x").exists());
        assert!(!shared.root.join("newdir").exists());

        // Nothing temporary is left behind.
        let names = |dir: &str| {
            let mut names: Vec<String> = fs::read_dir(shared.root.join(dir))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names("in"), ["a", "b.doc"]);
        assert_eq!(names("in/a"), ["report.doc"]);

        // Through a link in the shared folder, the file it leads to is replaced, the link stays.
        symlink(shared.root.join("in/b.doc"), shared.root.join("link.doc")).unwrap();
        let output = save(json!({"id": second, "path": "/shared/link.doc", "overwrite": true})).await;
        assert!(!output.is_error, "{output:?}");
        assert!(shared.root.join("link.doc").is_symlink());
        assert_eq!(fs::read(shared.root.join("in/b.doc")).unwrap(), b"v2");
        assert_eq!(names("in"), ["a", "b.doc"]);

        // No system to download from.
        let nowhere = SystemApi::at("http://127.0.0.1:9", "secret");
        let output = shared
            .save_file(&nowhere, json!({"id": first, "path": "/shared/z"}))
            .await;
        assert!(output.is_error && text(&output).starts_with(&format!("couldn't download file {first}: ")));
    }

    /// A file store whose files are zeros streamed in chunks, `<size>` bytes for the id
    /// `<size in hex>`: with their length (as the system sends it), or without it when the id
    /// ends in `0000` (so only counting can tell it's too big).
    async fn zeros_store() -> SystemApi {
        use axum::{
            Router,
            body::{Body, Bytes},
            extract::Path,
            http::header,
            response::IntoResponse,
            routing::get,
        };
        let app = Router::new().route(
            "/api/files/{id}",
            get(|Path(id): Path<String>| async move {
                let size = u64::from_str_radix(&id, 16).unwrap();
                let chunk = Bytes::from(vec![0; 1024 * 1024]);
                let chunks = (0..size.div_ceil(1024 * 1024)).map(move |n| {
                    let len = (size - n * 1024 * 1024).min(1024 * 1024) as usize;
                    Ok::<_, std::io::Error>(chunk.slice(..len))
                });
                let body = Body::from_stream(futures_util::stream::iter(chunks));
                if id.ends_with("0000") {
                    body.into_response()
                } else {
                    ([(header::CONTENT_LENGTH, size.to_string())], body).into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        SystemApi::at(&url, "bxp_test")
    }

    #[tokio::test]
    async fn saves_big_files_streamed_up_to_the_limit() {
        let (_dir, shared) = shared();
        let api = zeros_store().await;
        let names = || {
            let mut names: Vec<String> = fs::read_dir(&shared.root)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };

        let big = format!("{:x}", 150 * 1024 * 1024 + 1);
        let output = shared
            .save_file(&api, json!({"id": big, "path": "/shared/video.mp4"}))
            .await;
        assert!(!output.is_error, "{output:?}");
        assert_eq!(text(&output), format!("saved file {big} to /shared/video.mp4 (150.0 MB)"));
        let saved = fs::metadata(shared.root.join("video.mp4")).unwrap();
        assert_eq!(saved.len(), 150 * 1024 * 1024 + 1);
        assert_eq!(names(), ["video.mp4"]);

        // Over the limit: refused on its length, or once it's counted; nothing is left.
        let declared = format!("{:x}", MAX_SHARE_BYTES + 1);
        let undeclared = format!("{:x}", MAX_SHARE_BYTES + 0x10000);
        assert!(undeclared.ends_with("0000"));
        for id in [declared, undeclared] {
            let output = shared
                .save_file(&api, json!({"id": id, "path": "/shared/big.bin"}))
                .await;
            assert!(output.is_error, "{id}");
            assert_eq!(text(&output), format!("file {id} is too big to save: at most 200 MB"));
            assert_eq!(names(), ["video.mp4"]);
        }
    }

    #[test]
    fn numbers_lines() {
        assert_eq!(numbered("a\nb\nc\n", 2, 1), "     2\tb\n[lines 2-2 of 3: read on with offset 3]");
        assert_eq!(numbered("", 1, 10), "[the file is empty]");
    }
}
