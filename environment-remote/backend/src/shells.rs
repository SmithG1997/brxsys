//! Shells for the provider API (the agent's `environment_shell` tools, through the core):
//! long-lived bash sessions on the machines, as root, so the working directory, variables and
//! background jobs carry over from one command to the next. Each is an SSH channel with a
//! terminal, kept open here per calling package's session, environment and name, as
//! environment-incus keeps its Incus execs (this follows its `shells.rs`).
//!
//! The shell's prompt is a marker with the last exit code, so the output of a command ends where
//! the marker comes. A command is written to a script on the machine and sourced, so it can be any
//! length and span lines, and bash sees it as one command. The script goes in through the shell
//! itself (base64 in a here-document), not a channel of its own: a call never needs a second
//! channel while its shell holds one, so shells that use up every channel the machine allows can't
//! wedge each other. Commands may outlast a call: the output
//! is kept until the next call takes it. When the connection drops, the shells on it end, and say
//! so on their next call.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use russh::{ChannelMsg, ChannelWriteHalf, client::Msg};
use tokio::{sync::watch, task::JoinHandle};

use brxsys_environment_provider_api::{MAX_SHELLS_PER_SESSION, SHELL_IDLE_SECS, ShellStatus};

use crate::{
    machines::{Lease, Machine, quote},
    ssh,
};

/// A session's shells close after this long without a call in it.
const IDLE_LIMIT: Duration = Duration::from_secs(SHELL_IDLE_SECS);
/// Where commands are put on the machine, as `<token>.sh`.
const SCRIPT_DIR: &str = "/run/brxsys-shells";
/// How much unread output is kept: the start and the end, the middle is dropped.
const KEEP_HEAD: usize = 16 * 1024;
const KEEP_TAIL: usize = 256 * 1024;
/// What a call returns of the output, at most: the start and the end.
const SHOW_HEAD: usize = 8 * 1024;
const SHOW_TAIL: usize = 24 * 1024;
/// How long a new shell gets to come up.
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// Who a shell is for: the calling package's session, the environment (a machine) and the shell's
/// name.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub session: String,
    pub environment: String,
    pub name: String,
}

pub struct Shells {
    shells: Mutex<HashMap<Key, Arc<Shell>>>,
    /// The last call in each session.
    activity: Mutex<HashMap<String, Instant>>,
    /// Where commands are put on the machines.
    script_dir: String,
}

impl Default for Shells {
    fn default() -> Self {
        Self::new(SCRIPT_DIR)
    }
}

struct Shell {
    input: tokio::sync::Mutex<ChannelWriteHalf<Msg>>,
    /// Keeps the channel counted on its connection.
    _lease: Lease,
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

/// How a call left the shell, as the provider API answers it.
pub struct Report {
    pub output: String,
    pub status: ShellStatus,
    /// The shell is new: the one with this name before it ended, with why.
    pub replaced: Option<String>,
}

impl From<Report> for brxsys_environment_provider_api::ShellReport {
    fn from(report: Report) -> Self {
        Self {
            output: report.output,
            status: report.status,
            replaced: report.replaced,
        }
    }
}

impl Shells {
    pub fn new(script_dir: &str) -> Self {
        Self {
            shells: Mutex::default(),
            activity: Mutex::default(),
            script_dir: script_dir.to_owned(),
        }
    }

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

    /// The session's shells in an environment, with whether each runs something.
    pub fn list(&self, session: &str, environment: &str) -> Vec<(String, bool)> {
        let mut shells: Vec<_> = self
            .shells
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| key.session == session && key.environment == environment)
            .filter_map(|(key, shell)| {
                // One that ended is gone: its next call says so, and opens a new one.
                let state = shell.state.lock().unwrap();
                state
                    .ended
                    .is_none()
                    .then(|| (key.name.clone(), state.running))
            })
            .collect();
        shells.sort();
        shells
    }

    /// Whether the shell is open (or ended, and not replaced yet).
    pub fn has(&self, key: &Key) -> bool {
        self.shells.lock().unwrap().contains_key(key)
    }

    fn get(&self, key: &Key) -> Option<Arc<Shell>> {
        self.shells.lock().unwrap().get(key).cloned()
    }

    /// Runs a command in the shell, opening it if needed, and waits for it up to the timeout.
    pub async fn run(
        &self,
        machine: &Machine,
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
                // Shells that ended (their machine dropped or was removed) don't count.
                let open = self
                    .shells
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(other, shell)| {
                        other.session == key.session && shell.ended().is_none()
                    })
                    .count();
                if open >= MAX_SHELLS_PER_SESSION {
                    return Err(format!(
                        "there are {open} shells open already; close one with \
                         environment_shell_close"
                    ));
                }
                let shell = Arc::new(Shell::open(machine, &self.script_dir).await?);
                self.shells
                    .lock()
                    .unwrap()
                    .insert(key.clone(), Arc::clone(&shell));
                shell
            }
        };

        if shell.state.lock().unwrap().running {
            return Err(format!(
                "the shell {:?} is still running a command: wait for it with \
                 environment_shell_wait, give it input or interrupt it with \
                 environment_shell_send, or use another shell",
                key.name
            ));
        }
        {
            let mut state = shell.state.lock().unwrap();
            state.output.clear();
            state.dropped = 0;
            state.running = true;
            state.exit = None;
        }
        shell
            .write(hand_over(&shell.script, &shell.marker, command))
            .await?;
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

    /// Closes every session's shells in an environment, which is gone.
    pub async fn forget(&self, environment: &str) {
        let closing: Vec<_> = {
            let mut all = self.shells.lock().unwrap();
            let keys: Vec<_> = all
                .keys()
                .filter(|key| key.environment == environment)
                .cloned()
                .collect();
            keys.iter().filter_map(|key| all.remove(key)).collect()
        };
        for shell in closing {
            shell.close().await;
        }
    }

    pub async fn close(&self, key: &Key) -> Result<(), String> {
        let shell = self.shells.lock().unwrap().remove(key);
        match shell {
            Some(shell) => {
                shell.close().await;
                Ok(())
            }
            None => Err(format!(
                "there's no shell {:?} in {}",
                key.name, key.environment
            )),
        }
    }

    fn existing(&self, key: &Key) -> Result<Arc<Shell>, String> {
        self.get(key).ok_or_else(|| {
            format!(
                "there's no shell {:?} in {}: start one by running a command in it",
                key.name, key.environment
            )
        })
    }
}

impl Shell {
    async fn open(machine: &Machine, script_dir: &str) -> Result<Self, String> {
        let token = uuid::Uuid::new_v4().simple().to_string();
        let marker = format!("BRX-{token}");
        let script = format!("{script_dir}/{token}.sh");
        let command = machine.shell_command(false)?;
        let (mut channel, lease) = machine.channel().await?;
        // A login shell for root, without line editing so the terminal's echo can be turned off.
        // Programs see a plain terminal: no colours, pagers or prompts.
        channel
            .request_pty(true, "dumb", 200, 50, 0, 0, &[])
            .await
            .map_err(|err| format!("couldn't start a shell: {err}"))?;
        ssh::confirmed(&mut channel, "a terminal").await?;
        channel
            .exec(true, command)
            .await
            .map_err(|err| format!("couldn't start a shell: {err}"))?;
        ssh::confirmed(&mut channel, "a shell").await?;
        let (mut output, input) = channel.split();

        let changed = watch::Sender::new(());
        let state = Arc::new(Mutex::new(State::default()));
        let reader = {
            let state = Arc::clone(&state);
            let changed = changed.clone();
            let marker = marker.clone();
            tokio::spawn(async move {
                let mut exited = false;
                let why = loop {
                    match output.wait().await {
                        Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                            take_output(&mut state.lock().unwrap(), &data, &marker);
                        }
                        Some(ChannelMsg::ExitStatus { .. } | ChannelMsg::ExitSignal { .. }) => {
                            exited = true;
                            continue;
                        }
                        Some(ChannelMsg::Eof) => continue,
                        Some(ChannelMsg::Close) | None if exited => break "it exited",
                        Some(ChannelMsg::Close) | None => {
                            break "the connection to the machine dropped";
                        }
                        Some(_) => continue,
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
            _lease: lease,
            state,
            changed,
            marker,
            script,
            reader,
        };

        // Quiet, with the marker as its prompt; the first marker says it's ready.
        let setup = format!(
            "stty -echo; set +o history; unset PROMPT_COMMAND; PS1=''; PS2=''; \
             export TERM=dumb LANG=C.UTF-8 NO_COLOR=1 PAGER=cat GIT_PAGER=cat SYSTEMD_PAGER= \
             DEBIAN_FRONTEND=noninteractive; \
             PROMPT_COMMAND='printf \"\\036{}:%d\\036\" $?'; \
             mkdir -p -m 700 {}; cd ~\n",
            shell.marker,
            quote(script_dir),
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
            .data_bytes(Bytes::from(text))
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
            (Some(why), _, _) => ShellStatus::Ended {
                reason: why.clone(),
            },
            (None, true, _) => ShellStatus::Running,
            (None, false, Some(code)) => ShellStatus::Exited { code },
            (None, false, None) => ShellStatus::Idle,
        };
        Report {
            output,
            status,
            replaced: None,
        }
    }

    async fn close(&self) {
        // Closing the channel hangs up its terminal: bash ends, and its jobs with it.
        let _ = self.input.lock().await.close().await;
        self.reader.abort();
    }
}

/// What the shell is sent to run a command: it writes the command to its script and sources it,
/// as one line plus a here-document. The command goes as base64, in short lines, so the terminal
/// takes it whatever it holds (control characters, long lines, a line like the delimiter).
fn hand_over(script: &str, marker: &str, command: &str) -> String {
    let script = quote(script);
    let end = format!("{marker}-END");
    let mut text = format!("(umask 077; base64 -d > {script}) <<'{end}' && . {script}\n");
    let encoded = base64(command.as_bytes());
    for line in encoded.as_bytes().chunks(76) {
        text.push_str(std::str::from_utf8(line).unwrap_or_default());
        text.push('\n');
    }
    text.push_str(&end);
    text.push('\n');
    text
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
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
    fn hands_commands_over_as_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"\x03\xff\n"), "A/8K");
        let text = hand_over("/run/s/t.sh", "BRX-t", &"x".repeat(100));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "(umask 077; base64 -d > '/run/s/t.sh') <<'BRX-t-END' && . '/run/s/t.sh'"
        );
        assert_eq!(lines.last(), Some(&"BRX-t-END"));
        assert!(
            lines
                .iter()
                .all(|line| line.len() <= 76 || line.starts_with('('))
        );
    }

    #[test]
    fn cleans_terminal_output() {
        assert_eq!(clean("\x1b[1;31mred\x1b[0m\r\nok"), "red\nok");
        assert_eq!(clean("10%\r50%\r100%\ndone"), "100%\ndone");
        assert_eq!(clean("\x1b]0;title\x07abc\x08\x08X"), "aXc");
    }
}
