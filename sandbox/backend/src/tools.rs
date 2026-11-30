//! The agent's tools (see `brxsys-tool-api`): the VMs, shells in them, and their files. The model
//! picks the VM each time; a caller's session keeps its shells (see `shells.rs`).

use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use brxsys_tool_api::{Content, TOOLS_PATH, ToolCall, ToolDefinition, ToolOutput, image_info};
use bytes::Bytes;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    AppState,
    error::ApiError,
    incus::{self, Entry, Owner},
    shells::{Key, Report},
    user::Caller,
    vms::{self, VmView},
};

const DEFAULT_TIMEOUT: u64 = 120;
const DEFAULT_WAIT: u64 = 60;
const DEFAULT_SEND_WAIT: u64 = 5;
const MAX_TIMEOUT: u64 = 600;
/// Lines `read_file` returns unless asked for fewer, and how long one may be.
const DEFAULT_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 2000;
/// What `read_file` returns at most.
const MAX_READ_BYTES: usize = 256 * 1024;
/// What the file tools handle at most.
const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(TOOLS_PATH, get(list))
        .route(&format!("{TOOLS_PATH}/{{name}}"), post(call))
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

fn definitions() -> Vec<ToolDefinition> {
    let vm = json!({ "type": "string", "description": "The VM's name, from vm_list." });
    let shell = json!({
        "type": "string",
        "description": "Which of the session's shells in the VM: each name is its own terminal.",
        "default": "main",
    });
    let timeout = |default: u64| {
        json!({
            "type": "integer",
            "minimum": 1,
            "maximum": MAX_TIMEOUT,
            "default": default,
            "description": "Seconds to wait for the command to finish.",
        })
    };
    let path = json!({ "type": "string", "description": "An absolute path in the VM." });
    vec![
        tool(
            "vm_list",
            "List the sandbox's virtual machines: name, status, image, resources, IP addresses, \
             whether commands can run in it yet, and this session's shells in it. Shell and file \
             tools take a VM's name. The user creates VMs in the sandbox's settings.",
            json!({}),
            &[],
        ),
        tool(
            "shell",
            "Run a command in a persistent bash shell in a VM, as root. The shell keeps its state \
             between calls like a terminal (working directory, variables, background jobs); each \
             shell name is its own terminal, so use another one (e.g. \"server\") for something \
             long-running such as a dev server. Returns the output (stdout and stderr together) \
             and the exit code. A command that doesn't finish within the timeout keeps running: \
             then shell_wait gets more of its output, and shell_send gives it input or interrupts \
             it. There is no pager and apt doesn't ask; avoid commands that wait for input, or \
             answer them with shell_send. Shells close after 30 minutes without use, and when the \
             VM restarts. BRX_URL and BRX_API_KEY in the environment reach the brxsys system and \
             its packages, e.g. curl -H \"Authorization: Bearer $BRX_API_KEY\" \
             \"$BRX_URL/pkg/<package>/...\"; don't print the key.",
            json!({
                "vm": vm,
                "command": { "type": "string", "description": "Bash, any number of lines." },
                "shell": shell,
                "timeout": timeout(DEFAULT_TIMEOUT),
            }),
            &["vm", "command"],
        ),
        tool(
            "shell_wait",
            "Wait for the command running in a shell to finish, up to the timeout. Returns the \
             output it wrote since the last call, and whether it's done.",
            json!({ "vm": vm, "shell": shell, "timeout": timeout(DEFAULT_WAIT) }),
            &["vm"],
        ),
        tool(
            "shell_send",
            "Send input to the command running in a shell (as typed: end the text with \\n to \
             press Enter), or interrupt it with Ctrl-C. Then waits up to the timeout, and returns \
             its new output.",
            json!({
                "vm": vm,
                "shell": shell,
                "text": { "type": "string" },
                "interrupt": { "type": "boolean", "description": "Press Ctrl-C (after the text)." },
                "timeout": timeout(DEFAULT_SEND_WAIT),
            }),
            &["vm"],
        ),
        tool(
            "shell_close",
            "Close one of the session's shells, ending whatever runs in it.",
            json!({ "vm": vm, "shell": shell }),
            &["vm"],
        ),
        tool(
            "read_file",
            "Read a text file in a VM. Returns its lines numbered, like `cat -n`; a long file is \
             read in parts with offset and limit. For a directory, returns its entries. A PNG, \
             JPEG, GIF or WebP image comes back as an image you can see (e.g. a screenshot, to \
             check how a page looks), with its size.",
            json!({
                "vm": vm,
                "path": path,
                "offset": { "type": "integer", "minimum": 1, "description": "The first line to read (1 is the first)." },
                "limit": { "type": "integer", "minimum": 1, "description": format!("How many lines; {DEFAULT_LINES} by default.") },
            }),
            &["vm", "path"],
        ),
        tool(
            "write_file",
            "Write a file in a VM, replacing it if it's there (its owner and mode stay), or \
             creating it and its directories (owned by root). For changing part of a file, use \
             edit_file.",
            json!({ "vm": vm, "path": path, "content": { "type": "string" } }),
            &["vm", "path", "content"],
        ),
        tool(
            "edit_file",
            "Replace text in a file in a VM. old_text must be in the file exactly once (give \
             enough of the surroundings to make it unique), unless replace_all is set, which \
             replaces every one. Read the file first: the text must match exactly, whitespace \
             included.",
            json!({
                "vm": vm,
                "path": path,
                "old_text": { "type": "string" },
                "new_text": { "type": "string" },
                "replace_all": { "type": "boolean", "default": false },
            }),
            &["vm", "path", "old_text", "new_text"],
        ),
    ]
}

async fn list(_caller: Caller) -> Json<Vec<ToolDefinition>> {
    Json(definitions())
}

#[derive(Deserialize)]
struct ShellInput {
    vm: String,
    command: String,
    #[serde(default = "main")]
    shell: String,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
struct ShellWaitInput {
    vm: String,
    #[serde(default = "main")]
    shell: String,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
struct ShellSendInput {
    vm: String,
    #[serde(default = "main")]
    shell: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    interrupt: bool,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
struct ShellCloseInput {
    vm: String,
    #[serde(default = "main")]
    shell: String,
}

#[derive(Deserialize)]
struct ReadInput {
    vm: String,
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct WriteInput {
    vm: String,
    path: String,
    content: String,
}

#[derive(Deserialize)]
struct EditInput {
    vm: String,
    path: String,
    old_text: String,
    new_text: String,
    #[serde(default)]
    replace_all: bool,
}

fn main() -> String {
    "main".into()
}

/// Runs a tool. What the model got wrong, or what went wrong in the VM, is the tool's error; HTTP
/// errors are for calls that aren't calls (unknown tool, no caller).
async fn call(
    Caller(caller): Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(call): Json<ToolCall>,
) -> Result<Json<ToolOutput>, ApiError> {
    if !definitions().iter().any(|tool| tool.name == name) {
        return Err(ApiError::NotFound);
    }
    let session = format!("{caller}/{}", call.session);
    state.shells.touch(&session);
    let output = match name.as_str() {
        "read_file" => read(&state, call.input).await,
        _ => run(&state, &session, &name, call.input)
            .await
            .map(ToolOutput::text),
    };
    Ok(Json(output.unwrap_or_else(ToolOutput::error)))
}

/// `read_file`, which may answer with an image.
async fn read(state: &AppState, value: Value) -> Result<ToolOutput, String> {
    let input: ReadInput = input(value)?;
    usable(state, &input.vm).await?;
    read_file(state, &input).await
}

fn input<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T, String> {
    serde_json::from_value(input).map_err(|err| format!("invalid input: {err}"))
}

async fn run(state: &AppState, session: &str, name: &str, value: Value) -> Result<String, String> {
    let key = |vm: String, shell: String| Key {
        session: session.to_owned(),
        vm,
        name: shell,
    };
    match name {
        "vm_list" => vm_list(state, session).await,
        "shell" => {
            let input: ShellInput = input(value)?;
            let timeout = seconds(input.timeout, DEFAULT_TIMEOUT);
            usable(state, &input.vm).await?;
            check_shell_name(&input.shell)?;
            let key = key(input.vm, input.shell);
            let report = state
                .shells
                .run(&state.incus, &key, &input.command, timeout)
                .await?;
            Ok(report.text(timeout))
        }
        "shell_wait" => {
            let input: ShellWaitInput = input(value)?;
            let timeout = seconds(input.timeout, DEFAULT_WAIT);
            let report = state
                .shells
                .wait(&key(input.vm, input.shell), timeout)
                .await?;
            Ok(report.text(timeout))
        }
        "shell_send" => {
            let input: ShellSendInput = input(value)?;
            if input.text.is_empty() && !input.interrupt {
                return Err("give text to send, or interrupt".into());
            }
            let timeout = seconds(input.timeout, DEFAULT_SEND_WAIT);
            let report: Report = state
                .shells
                .send(
                    &key(input.vm, input.shell),
                    &input.text,
                    input.interrupt,
                    timeout,
                )
                .await?;
            Ok(report.text(timeout))
        }
        "shell_close" => {
            let input: ShellCloseInput = input(value)?;
            let name = input.shell.clone();
            state.shells.close(&key(input.vm, input.shell)).await?;
            Ok(format!("closed the shell {name:?}"))
        }
        "write_file" => {
            let input: WriteInput = input(value)?;
            usable(state, &input.vm).await?;
            write_file(state, &input.vm, &input.path, input.content.into_bytes()).await?;
            Ok(format!("wrote {}", input.path))
        }
        "edit_file" => {
            let input: EditInput = input(value)?;
            usable(state, &input.vm).await?;
            edit_file(state, &input).await
        }
        _ => Err(format!("there's no tool {name}")),
    }
}

fn seconds(timeout: Option<u64>, default: u64) -> Duration {
    Duration::from_secs(timeout.unwrap_or(default).clamp(1, MAX_TIMEOUT))
}

fn check_shell_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if valid {
        Ok(())
    } else {
        Err("a shell's name is up to 32 letters, digits, - and _".into())
    }
}

async fn vm_list(state: &AppState, session: &str) -> Result<String, String> {
    let vms = vms::all(state).await.map_err(describe)?;
    if vms.is_empty() {
        return Ok("There are no VMs. The user can create one in the sandbox's settings.".into());
    }
    let lines: Vec<_> = vms
        .iter()
        .map(|vm| {
            let mut parts = vec![vm.status.clone()];
            parts.extend(vm.image.clone());
            parts.extend(vm.cpus.map(|cpus| format!("{cpus} CPUs")));
            parts.extend(vm.memory.map(|memory| format!("{} memory", size(memory))));
            parts.extend(vm.disk.map(|disk| format!("{} disk", size(disk))));
            if !vm.addresses.is_empty() {
                parts.push(vm.addresses.join(" "));
            }
            parts.push(
                if vm.agent {
                    "commands can run"
                } else if vm.status == "running" {
                    "booting: commands can't run yet"
                } else {
                    "commands can't run"
                }
                .into(),
            );
            let shells = state.shells.list(session, &vm.name);
            if !shells.is_empty() {
                let shells: Vec<_> = shells
                    .iter()
                    .map(|(name, running)| {
                        format!("{name} ({})", if *running { "running" } else { "idle" })
                    })
                    .collect();
                parts.push(format!("shells: {}", shells.join(", ")));
            }
            format!("- {}: {}", vm.name, parts.join(", "))
        })
        .collect();
    Ok(lines.join("\n"))
}

fn size(bytes: u64) -> String {
    format!("{} GiB", bytes / (1 << 30))
}

/// The VM is there and can run commands.
async fn usable(state: &AppState, vm: &str) -> Result<VmView, String> {
    if !vms::valid_name(vm) {
        return Err(format!("there's no VM called {vm:?}; vm_list has them"));
    }
    let view = vms::find(state, vm).await.map_err(|err| match err {
        ApiError::NotFound => format!("there's no VM called {vm:?}; vm_list has them"),
        err => describe(err),
    })?;
    match (view.status.as_str(), view.agent) {
        (_, true) => Ok(view),
        ("running", false) => Err(format!(
            "{vm} is still booting: its agent isn't up yet, so try again in a few seconds"
        )),
        (status, false) => Err(format!("{vm} isn't running ({status})")),
    }
}

fn describe(err: ApiError) -> String {
    match err {
        ApiError::Incus(err) => err.message,
        ApiError::BadRequest(message) | ApiError::Conflict(message) => message,
        ApiError::NotFound => "not found".into(),
        ApiError::Unauthorized | ApiError::MadeForUser => "not allowed".into(),
    }
}

fn absolute(path: &str) -> Result<&str, String> {
    if path.starts_with('/') && !path.contains('\0') {
        Ok(path)
    } else {
        Err(format!("{path:?} isn't an absolute path"))
    }
}

/// A file's text, for the file tools.
async fn text_file(state: &AppState, vm: &str, path: &str) -> Result<(String, Owner), String> {
    text_of(state.incus.read_file(vm, absolute(path)?).await, path)
}

/// The text of what was read at a path, if it's a text file.
fn text_of(read: Result<Entry, incus::Error>, path: &str) -> Result<(String, Owner), String> {
    match read {
        Ok(Entry::File { contents, owner }) => {
            if contents.len() > MAX_FILE_BYTES {
                return Err(format!(
                    "{path} is too big ({} bytes); use the shell",
                    contents.len()
                ));
            }
            if contents[..contents.len().min(8192)].contains(&0) {
                return Err(format!(
                    "{path} is a binary file ({} bytes)",
                    contents.len()
                ));
            }
            Ok((String::from_utf8_lossy(&contents).into_owned(), owner))
        }
        Ok(Entry::Directory(_)) => Err(format!("{path} is a directory")),
        Ok(Entry::Symlink(target)) => Err(format!("{path} is a link to {target}")),
        Err(err) if err.status == 404 => Err(format!("{path} doesn't exist")),
        Err(err) => Err(err.message),
    }
}

async fn read_file(state: &AppState, input: &ReadInput) -> Result<ToolOutput, String> {
    let read = state.incus.read_file(&input.vm, absolute(&input.path)?).await;
    match &read {
        Ok(Entry::Directory(entries)) => {
            let mut entries = entries.clone();
            entries.sort();
            return Ok(ToolOutput::text(format!(
                "{} is a directory: {}",
                input.path,
                if entries.is_empty() {
                    "empty".into()
                } else {
                    entries.join(", ")
                }
            )));
        }
        Ok(Entry::File { contents, .. }) if contents.len() <= MAX_FILE_BYTES => {
            if let Some(image) = image(&input.path, contents) {
                return Ok(image);
            }
        }
        _ => {}
    }
    let (text, _) = text_of(read, &input.path)?;
    Ok(ToolOutput::text(numbered(
        &text,
        input.offset.unwrap_or(1),
        input.limit.unwrap_or(DEFAULT_LINES),
    )))
}

/// A PNG, JPEG, GIF or WebP file (by its content) as an image for the model, after a line on
/// what it is; `None` for other files.
fn image(path: &str, contents: &[u8]) -> Option<ToolOutput> {
    let info = image_info(contents)?;
    let kind = info.mime_type.trim_start_matches("image/").to_ascii_uppercase();
    let text = format!(
        "{path}: {kind} image, {}x{} pixels, {}",
        info.width,
        info.height,
        file_size(contents.len())
    );
    Some(ToolOutput {
        content: vec![
            Content::Text { text },
            Content::image(info.mime_type, STANDARD.encode(contents)),
        ],
        is_error: false,
    })
}

fn file_size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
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

async fn write_file(state: &AppState, vm: &str, path: &str, content: Vec<u8>) -> Result<(), String> {
    let path = absolute(path)?;
    if content.len() > MAX_FILE_BYTES {
        return Err(format!("that's more than {MAX_FILE_BYTES} bytes"));
    }
    let owner = match state.incus.read_file(vm, path).await {
        Ok(Entry::File { owner, .. }) => owner,
        Ok(Entry::Directory(_)) => return Err(format!("{path} is a directory")),
        // Written through: the link's target gets it.
        Ok(Entry::Symlink(_)) => Owner::ROOT,
        Err(err) if err.status == 404 => {
            make_parents(state, vm, path).await?;
            Owner::ROOT
        }
        Err(err) => return Err(err.message),
    };
    state
        .incus
        .write_file(vm, path, Bytes::from(content), owner)
        .await
        .map_err(|err| format!("couldn't write {path}: {}", err.message))
}

/// Makes the directories a new file goes in that aren't there yet.
async fn make_parents(state: &AppState, vm: &str, path: &str) -> Result<(), String> {
    let parent = std::path::Path::new(path).parent();
    let mut missing: Vec<&str> = Vec::new();
    for dir in parent.into_iter().flat_map(std::path::Path::ancestors) {
        let Some(dir) = dir.to_str().filter(|dir| *dir != "/") else {
            break;
        };
        match state.incus.read_file(vm, dir).await {
            Ok(Entry::Directory(_)) => break,
            Ok(_) => return Err(format!("{dir} isn't a directory")),
            Err(err) if err.status == 404 => missing.push(dir),
            Err(err) => return Err(err.message),
        }
    }
    for dir in missing.into_iter().rev() {
        state
            .incus
            .make_dir(vm, dir)
            .await
            .map_err(|err| format!("couldn't make the directory {dir}: {}", err.message))?;
    }
    Ok(())
}

async fn edit_file(state: &AppState, input: &EditInput) -> Result<String, String> {
    if input.old_text.is_empty() {
        return Err("old_text is empty".into());
    }
    let (text, owner) = text_file(state, &input.vm, &input.path).await?;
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
    state
        .incus
        .write_file(&input.vm, &input.path, Bytes::from(edited), owner)
        .await
        .map_err(|err| err.message)?;
    Ok(format!(
        "edited {}: {count} replacement{}",
        input.path,
        if count == 1 { "" } else { "s" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lines() {
        assert_eq!(numbered("a\nb\nc\n", 2, 1), "     2\tb\n[lines 2-2 of 3: read on with offset 3]");
        assert_eq!(numbered("a\nb", 1, 10), "     1\ta\n     2\tb\n");
        assert_eq!(numbered("a", 5, 10), "[the file has 1 lines]");
        assert_eq!(numbered("", 1, 10), "[the file is empty]");
    }

    #[test]
    fn reads_images_as_images() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x03\x20\0\0\x02\x58\x08\x06\0\0\0";
        let output = image("/root/shot.png", png).unwrap();
        assert!(!output.is_error);
        assert_eq!(
            output.content,
            [
                Content::Text {
                    text: "/root/shot.png: PNG image, 800x600 pixels, 29 B".into()
                },
                Content::image("image/png", STANDARD.encode(png)),
            ]
        );
        // By its content, not its name.
        let gif = image("/root/a.txt", b"GIF89a\x10\0\x20\0\xf7\0\0").unwrap();
        assert!(matches!(&gif.content[1], Content::Image { mime_type, .. } if mime_type == "image/gif"));
        assert_eq!(image("/root/shot.png", b"not a png"), None);
        assert_eq!(image("/root/a.bin", b"\0\x01\x02"), None);

        // Text and other binary files read as before.
        let file = |contents: &[u8]| {
            Ok(Entry::File {
                contents: Bytes::copy_from_slice(contents),
                owner: Owner::ROOT,
            })
        };
        assert_eq!(text_of(file(b"a\nb"), "/a").unwrap().0, "a\nb");
        let binary = text_of(file(b"\0\x01\x02"), "/a.bin").unwrap_err();
        assert_eq!(binary, "/a.bin is a binary file (3 bytes)");
    }

    #[test]
    fn defines_tools_with_plain_names() {
        for tool in definitions() {
            assert!(tool.name.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
            assert_eq!(tool.input_schema["type"], "object");
        }
    }
}
