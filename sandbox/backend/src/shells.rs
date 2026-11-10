//! Shells for the agent: long-lived bash sessions in VMs, so the working directory, variables and
//! background jobs carry over from one command to the next. They're Incus execs with a terminal,
//! kept open here, per caller's session, VM and name.
//!
//! The shell's prompt is a marker with the last exit code, so the output of a command ends where
//! the marker comes. A command is written to a script in the VM and sourced, so it can be any
//! length and span lines, and bash sees it as one command. Commands may outlast a call: the output
//! is kept until the next call takes it.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use hyper::Method;
use serde_json::json;
use tokio::{net::UnixStream, sync::watch, task::JoinHandle};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

use crate::incus::{Answer, Incus, Owner};

/// A session's shells close after this long without a call in it.
const IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);
const MAX_SHELLS_PER_SESSION: usize = 10;
/// Where commands are put in the VM, as `<token>.sh`.
const SCRIPT_DIR: &str = "/run/brxsys-shells";
/// How much unread output is kept: the start and the end, the middle is dropped.
const KEEP_HEAD: usize = 16 * 1024;
const KEEP_TAIL: usize = 256 * 1024;
/// What a call returns of the output, at most: the start and the end.
const SHOW_HEAD: usize = 8 * 1024;
const SHOW_TAIL: usize = 24 * 1024;
/// How long a new shell gets to come up.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// Who a shell is for: the calling package, its session, the VM and the shell's name.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub session: String,
    pub vm: String,
    pub name: String,
}

#[derive(Default)]
pub struct Shells {
    shells: Mutex<HashMap<Key, Arc<Shell>>>,
    /// The last call in each session.
    activity: Mutex<HashMap<String, Instant>>,
}

struct Shell {
    input: tokio::sync::Mutex<SplitSink<WebSocketStream<UnixStream>, Message>>,
    control: tokio::sync::Mutex<SplitSink<WebSocketStream<UnixStream>, Message>>,
    /// Shared with the task that reads the output.
    state: Arc<Mutex<State>>,
    changed: watch::Sender<()>,
    /// Its prompt, between two `\x1e`: `BRX-<token>:<exit code>`.
    marker: String,
    script: String,
    reader: JoinHandle<()>,
}

#[derive(Default)]
struct State {
    /// Output not returned yet.
    output: Vec<u8>,
    /// What was dropped from its middle.
    dropped: usize,
    /// Whether the first prompt came: before it, the output is the shell starting.
    ready: bool,
    running: bool,
    exit: Option<i64>,
    /// Why it's gone, once it is.
    ended: Option<String>,
}

/// How a call left the shell.
pub enum Status {
    Exited(i64),
    Running,
    /// Not running anything.
    Idle,
    Ended(String),
}

pub struct Report {
    pub output: String,
    pub status: Status,
    /// The shell is new: the one with this name before it ended, with why.
    pub replaced: Option<String>,
}

impl Report {
    pub fn text(&self, timeout: Duration) -> String {
        let mut text = String::new();
        if let Some(why) = &self.replaced {
            text.push_str(&format!(
                "[a new shell: the last one with this name ended ({why})]\n"
            ));
        }
        text.push_str(&self.output);
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&match &self.status {
            Status::Exited(code) => format!("[exit code {code}]"),
            Status::Running => format!(
                "[still running after {} s: shell_wait waits for more, shell_send gives it input \
                 or interrupts it]",
                timeout.as_secs()
            ),
            Status::Idle => "[nothing is running in this shell]".into(),
            Status::Ended(why) => format!("[the shell ended: {why}]"),
        });
        text
    }
}

impl Shells {
    /// Closes the shells of sessions that went quiet, every minute.
    pub fn sweep(self: &Arc<Self>) {
        let shells = Arc::clone(self);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(60));
            loop {
                every.tick().await;
                let quiet: Vec<String> = {
                    let mut activity = shells.activity.lock().unwrap();
                    let quiet = activity
                        .iter()
                        .filter(|(_, last)| last.elapsed() > IDLE_LIMIT)
                        .map(|(session, _)| session.clone())
                        .collect::<Vec<_>>();
                    for session in &quiet {
                        activity.remove(session);
                    }
                    quiet
                };
                for session in quiet {
                    let closing: Vec<_> = {
                        let mut all = shells.shells.lock().unwrap();
                        let keys: Vec<_> = all
                            .keys()
                            .filter(|key| key.session == session)
                            .cloned()
                            .collect();
                        keys.iter().filter_map(|key| all.remove(key)).collect()
                    };
                    for shell in closing {
                        shell.close().await;
                    }
                }
            }
        });
    }

    /// Marks a call in the session.
    pub fn touch(&self, session: &str) {
        self.activity
            .lock()
            .unwrap()
            .insert(session.to_owned(), Instant::now());
    }

    /// The session's shells in a VM, with whether each runs something.
    pub fn list(&self, session: &str, vm: &str) -> Vec<(String, bool)> {
        let mut shells: Vec<_> = self
            .shells
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| key.session == session && key.vm == vm)
            .map(|(key, shell)| {
                let state = shell.state.lock().unwrap();
                (key.name.clone(), state.running && state.ended.is_none())
            })
            .collect();
        shells.sort();
        shells
    }

    fn get(&self, key: &Key) -> Option<Arc<Shell>> {
        self.shells.lock().unwrap().get(key).cloned()
    }

    /// Runs a command in the shell, opening it if needed, and waits for it up to the timeout.
    pub async fn run(
        &self,
        incus: &Incus,
        key: &Key,
        command: &str,
        timeout: Duration,
    ) -> Result<Report, String> {
        let mut replaced = None;
        let shell = match self.get(key) {
            Some(shell) => match shell.ended() {
                Some(why) => {
                    self.shells.lock().unwrap().remove(key);
                    replaced = Some(why);
                    None
                }
                None => Some(shell),
            },
            None => None,
        };
        let shell = match shell {
            Some(shell) => shell,
            None => {
                let open = self
                    .shells
                    .lock()
                    .unwrap()
                    .keys()
                    .filter(|other| other.session == key.session)
                    .count();
                if open >= MAX_SHELLS_PER_SESSION {
                    return Err(format!(
                        "there are {open} shells open already; close one with shell_close"
                    ));
                }
                let shell = Arc::new(Shell::open(incus, &key.vm).await?);
                self.shells
                    .lock()
                    .unwrap()
                    .insert(key.clone(), Arc::clone(&shell));
                shell
            }
        };

        if shell.state.lock().unwrap().running {
            return Err(format!(
                "the shell {:?} is still running a command: wait for it with shell_wait, give it \
                 input or interrupt it with shell_send, or use another shell",
                key.name
            ));
        }
        incus
            .write_file(
                &key.vm,
                &shell.script,
                Bytes::copy_from_slice(command.as_bytes()),
                Owner {
                    mode: 0o600,
                    ..Owner::ROOT
                },
            )
            .await
            .map_err(|err| format!("couldn't hand the command to the shell: {err}"))?;
        {
            let mut state = shell.state.lock().unwrap();
            state.output.clear();
            state.dropped = 0;
            state.running = true;
            state.exit = None;
        }
        shell.write(format!(". {}\n", shell.script)).await?;
        let mut report = shell.wait(timeout).await;
        report.replaced = replaced;
        Ok(report)
    }

    /// Waits for the shell's command up to the timeout; the output since the last call.
    pub async fn wait(&self, key: &Key, timeout: Duration) -> Result<Report, String> {
        let shell = self.existing(key)?;
        Ok(shell.wait(timeout).await)
    }

    /// Types into the shell, or interrupts it (Ctrl-C), then waits up to the timeout.
    pub async fn send(
        &self,
        key: &Key,
        text: &str,
        interrupt: bool,
        timeout: Duration,
    ) -> Result<Report, String> {
        let shell = self.existing(key)?;
        if !text.is_empty() {
            shell.write(text.to_owned()).await?;
        }
        if interrupt {
            shell.write("\x03".to_owned()).await?;
        }
        Ok(shell.wait(timeout).await)
    }

    pub async fn close(&self, key: &Key) -> Result<(), String> {
        let shell = self.shells.lock().unwrap().remove(key);
        match shell {
            Some(shell) => {
                shell.close().await;
                Ok(())
            }
            None => Err(format!("there's no shell {:?} in {}", key.name, key.vm)),
        }
    }

    fn existing(&self, key: &Key) -> Result<Arc<Shell>, String> {
        self.get(key).ok_or_else(|| {
            format!(
                "there's no shell {:?} in {}: start one by running a command in it",
                key.name, key.vm
            )
        })
    }
}

impl Shell {
    async fn open(incus: &Incus, vm: &str) -> Result<Self, String> {
        let token = uuid::Uuid::new_v4().simple().to_string();
        let marker = format!("BRX-{token}");
        // A login shell for root, as the terminal has, without line editing so the terminal's echo
        // can be turned off. Programs see a plain terminal: no colours, pagers or prompts.
        let body = json!({
            "command": ["bash", "--noediting", "--login", "-i"],
            "environment": {
                "TERM": "dumb",
                "HOME": "/root",
                "USER": "root",
                "LANG": "C.UTF-8",
                "NO_COLOR": "1",
                "PAGER": "cat",
                "GIT_PAGER": "cat",
                "SYSTEMD_PAGER": "",
                "DEBIAN_FRONTEND": "noninteractive",
            },
            "cwd": "/root",
            "interactive": true,
            "wait-for-websocket": true,
            "width": 200,
            "height": 50,
        });
        let path = format!("/1.0/instances/{vm}/exec");
        let Answer::Async {
            operation,
            metadata,
        } = incus
            .request(Method::POST, &path, Some(&body))
            .await
            .map_err(|err| format!("couldn't start a shell: {err}"))?
        else {
            return Err("Incus didn't start a shell".into());
        };
        let fds = &metadata["metadata"]["fds"];
        let secret = |fd: &str| fds[fd].as_str().unwrap_or_default().to_owned();
        let connect = |fd: &'static str| {
            let operation = operation.clone();
            let secret = secret(fd);
            async move {
                incus
                    .websocket(&operation, &secret)
                    .await
                    .map_err(|err| format!("couldn't connect to the shell: {err}"))
            }
        };
        let (control, _) = connect("control").await?.split();
        let (input, mut output) = connect("0").await?.split();

        let changed = watch::Sender::new(());
        let state = Arc::new(Mutex::new(State::default()));
        let reader = {
            let state = Arc::clone(&state);
            let changed = changed.clone();
            let marker = marker.clone();
            tokio::spawn(async move {
                let why = loop {
                    match output.next().await {
                        // Incus marks the end of the output (the shell exited) with an empty
                        // message.
                        Some(Ok(Message::Binary(bytes))) if bytes.is_empty() => {
                            break "it exited";
                        }
                        Some(Ok(Message::Text(text))) if text.is_empty() => break "it exited",
                        Some(Ok(Message::Binary(bytes))) => {
                            take_output(&mut state.lock().unwrap(), &bytes, &marker);
                        }
                        Some(Ok(Message::Text(text))) => {
                            take_output(&mut state.lock().unwrap(), text.as_bytes(), &marker);
                        }
                        Some(Ok(Message::Close(_)) | Err(_)) | None => {
                            break "the VM stopped, or its agent went away";
                        }
                        Some(Ok(_)) => continue,
                    }
                    changed.send_replace(());
                };
                let mut state = state.lock().unwrap();
                state.ended = Some(why.into());
                state.running = false;
                drop(state);
                changed.send_replace(());
            })
        };
        let shell = Self {
            input: tokio::sync::Mutex::new(input),
            control: tokio::sync::Mutex::new(control),
            state,
            changed,
            marker,
            script: format!("{SCRIPT_DIR}/{token}.sh"),
            reader,
        };

        // Quiet, with the marker as its prompt; the first marker says it's ready.
        let setup = format!(
            "stty -echo; unset PROMPT_COMMAND; PS1=''; PS2=''; \
             PROMPT_COMMAND='printf \"\\036{}:%d\\036\" $?'; \
             mkdir -p -m 700 {SCRIPT_DIR}; cd /root\n",
            shell.marker
        );
        shell.write(setup).await?;
        let mut changed = shell.changed.subscribe();
        let started = tokio::time::timeout(START_TIMEOUT, async {
            loop {
                {
                    let state = shell.state.lock().unwrap();
                    if let Some(why) = &state.ended {
                        return Err(format!("the shell ended as it started: {why}"));
                    }
                    if state.ready {
                        return Ok(());
                    }
                }
                if changed.changed().await.is_err() {
                    return Err("the shell went away".to_owned());
                }
            }
        })
        .await;
        match started {
            Ok(Ok(())) => Ok(shell),
            Ok(Err(err)) => Err(err),
            Err(_) => {
                shell.close().await;
                Err("the shell didn't come up in time".into())
            }
        }
    }

    fn ended(&self) -> Option<String> {
        self.state.lock().unwrap().ended.clone()
    }

    async fn write(&self, text: String) -> Result<(), String> {
        self.input
            .lock()
            .await
            .send(Message::Binary(Bytes::from(text)))
            .await
            .map_err(|_| "the shell is gone".to_owned())
    }

    /// Waits until the command ends, the shell does, or the timeout; takes the output so far.
    async fn wait(&self, timeout: Duration) -> Report {
        let mut changed = self.changed.subscribe();
        let _ = tokio::time::timeout(timeout, async {
            loop {
                {
                    let state = self.state.lock().unwrap();
                    if !state.running || state.ended.is_some() {
                        return;
                    }
                }
                if changed.changed().await.is_err() {
                    return;
                }
            }
        })
        .await;
        let mut state = self.state.lock().unwrap();
        let output = show(&std::mem::take(&mut state.output), state.dropped);
        state.dropped = 0;
        let exit = state.exit.take();
        let status = match (&state.ended, state.running, exit) {
            (Some(why), _, _) => Status::Ended(why.clone()),
            (None, true, _) => Status::Running,
            (None, false, Some(code)) => Status::Exited(code),
            (None, false, None) => Status::Idle,
        };
        Report {
            output,
            status,
            replaced: None,
        }
    }

    async fn close(&self) {
        // A hang-up, as when a terminal closes: bash ends, and its jobs with it.
        let hangup = json!({ "command": "signal", "signal": 1 }).to_string();
        let _ = self
            .control
            .lock()
            .await
            .send(Message::Text(hangup.into()))
            .await;
        let _ = self.input.lock().await.close().await;
        self.reader.abort();
    }
}

/// Takes output from the shell: finds the markers, which end commands.
fn take_output(state: &mut State, bytes: &[u8], marker: &str) {
    // A marker may have started in the last chunk.
    let mut from = state.output.len().saturating_sub(marker.len() + 24);
    state.output.extend_from_slice(bytes);
    while let Some((start, end, code)) = find_marker(&state.output, from, marker) {
        if state.ready {
            state.output.drain(start..end);
            state.running = false;
            state.exit = Some(code);
            from = start;
        } else {
            // What came before the first prompt is the shell starting.
            state.output.drain(..end);
            state.ready = true;
            from = 0;
        }
    }
    if state.output.len() > KEEP_HEAD + KEEP_TAIL {
        let cut = state.output.len() - KEEP_TAIL;
        state.dropped += cut - KEEP_HEAD;
        state.output.drain(KEEP_HEAD..cut);
    }
}

/// `\x1e<marker>:<code>\x1e` at or after `from`: where it starts and ends, and the code.
fn find_marker(output: &[u8], from: usize, marker: &str) -> Option<(usize, usize, i64)> {
    let head = format!("\x1e{marker}:");
    let head = head.as_bytes();
    let start = output[from..]
        .windows(head.len())
        .position(|window| window == head)?
        + from;
    let digits = start + head.len();
    let length = output[digits..].iter().position(|&byte| byte == 0x1e)?;
    let code = std::str::from_utf8(&output[digits..digits + length])
        .ok()?
        .parse()
        .ok()?;
    Some((start, digits + length + 1, code))
}

/// Output as the model gets it: the terminal's escapes and carriage returns resolved, and cut to
/// its start and end when it's long.
fn show(output: &[u8], dropped: usize) -> String {
    let text = clean(&String::from_utf8_lossy(output));
    let left_out = dropped + text.len().saturating_sub(SHOW_HEAD + SHOW_TAIL);
    if text.len() <= SHOW_HEAD + SHOW_TAIL && dropped == 0 {
        return text;
    }
    let head = text.floor_char_boundary(SHOW_HEAD.min(text.len()));
    let tail = text.ceil_char_boundary(text.len().saturating_sub(SHOW_TAIL).max(head));
    format!(
        "{}\n[... {left_out} bytes left out ...]\n{}",
        &text[..head],
        &text[tail..]
    )
}

/// Resolves what a terminal would: drops escape sequences, and a carriage return starts its line
/// over (progress bars), keeping what's written last.
fn clean(text: &str) -> String {
    let mut lines = Vec::new();
    let mut line: Vec<char> = Vec::new();
    let mut column: usize = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                // CSI: parameters, then a final byte.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    continue;
                }
                column = 0;
            }
            '\n' => {
                lines.push(line.drain(..).collect::<String>());
                column = 0;
            }
            '\x08' => column = column.saturating_sub(1),
            c if c.is_control() && c != '\t' => {}
            c => {
                if column < line.len() {
                    line[column] = c;
                } else {
                    line.push(c);
                }
                column += 1;
            }
        }
    }
    if !line.is_empty() {
        lines.push(line.into_iter().collect());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_where_commands_end() {
        let marker = "BRX-abc";
        let mut state = State::default();
        take_output(&mut state, b"motd\r\n\x1eBRX-a", marker);
        assert!(!state.ready);
        take_output(&mut state, b"bc:0\x1e", marker);
        assert!(state.ready && state.output.is_empty());

        state.running = true;
        take_output(&mut state, b"hello\r\nworld\r\n\x1eBRX-abc:12", marker);
        assert!(state.running);
        take_output(&mut state, b"7\x1e", marker);
        assert!(!state.running);
        assert_eq!(state.exit, Some(127));
        assert_eq!(state.output, b"hello\r\nworld\r\n");
        // Something that only looks like it.
        assert_eq!(find_marker(b"\x1eBRX-abc:x\x1e", 0, marker), None);
    }

    #[test]
    fn keeps_the_start_and_end_of_long_output() {
        let mut state = State {
            ready: true,
            running: true,
            ..State::default()
        };
        take_output(&mut state, &vec![b'a'; KEEP_HEAD + KEEP_TAIL + 10], "BRX-x");
        assert_eq!(state.dropped, 10);
        let shown = show(&state.output, state.dropped);
        assert!(shown.contains("bytes left out"));
        assert!(shown.len() < SHOW_HEAD + SHOW_TAIL + 100);
    }

    #[test]
    fn cleans_terminal_output() {
        assert_eq!(clean("\x1b[1;31mred\x1b[0m\r\nok"), "red\nok");
        assert_eq!(clean("10%\r50%\r100%\ndone"), "100%\ndone");
        assert_eq!(clean("\x1b]0;title\x07abc\x08\x08X"), "aXc");
    }
}
