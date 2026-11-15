//! What runs the containers: Docker ([`docker::Docker`]), behind a trait so the tests can use a
//! fake.

pub mod docker;

use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;

use crate::scripts::Script;

/// The output a run keeps: its last 1 MB.
pub const MAX_OUTPUT: usize = 1024 * 1024;

/// A run's container, as the runner wants it.
pub struct Launch {
    pub run_id: i64,
    pub script: String,
    /// The image to run, as [`Engine::prepare`] gave it.
    pub image: String,
    pub command: Vec<String>,
    /// The working dir in the container.
    pub workdir: String,
    /// `KEY=value` pairs.
    pub env: Vec<String>,
    /// Written to the container's stdin, which is then closed.
    pub stdin: Vec<u8>,
}

pub trait Engine: Send + Sync {
    /// Makes sure the script's image is on the host, pulling or building it; what that prints
    /// goes into `output`. Answers the image to run, or why it couldn't.
    fn prepare<'a>(
        &'a self,
        script: &'a Script,
        output: &'a Output,
    ) -> BoxFuture<'a, Result<String, String>>;

    /// Runs the container to its end, its stdout and stderr into `output`, and removes it.
    /// When `stop` resolves, the container is killed. Answers its exit code, or why it couldn't
    /// run.
    fn run<'a>(
        &'a self,
        launch: Launch,
        output: &'a Output,
        stop: BoxFuture<'a, ()>,
    ) -> BoxFuture<'a, Result<i64, String>>;

    /// Removes run containers left over from before the package restarted.
    fn clean_up(&self) -> BoxFuture<'_, ()>;
}

/// No Docker: every run fails, saying why.
pub struct Unavailable(pub String);

impl Engine for Unavailable {
    fn prepare<'a>(
        &'a self,
        _: &'a Script,
        _: &'a Output,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async { Err(self.0.clone()) })
    }

    fn run<'a>(
        &'a self,
        _: Launch,
        _: &'a Output,
        _: BoxFuture<'a, ()>,
    ) -> BoxFuture<'a, Result<i64, String>> {
        Box::pin(async { Err(self.0.clone()) })
    }

    fn clean_up(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// A run's output as it comes: stdout and stderr together, in order. Only the end is kept.
#[derive(Clone, Default)]
pub struct Output(Arc<Mutex<Buffer>>);

#[derive(Default)]
struct Buffer {
    /// The kept output, possibly with up to [`MAX_OUTPUT`] more at its start, which is dropped
    /// in one go rather than on every write.
    bytes: Vec<u8>,
    /// Whether anything was dropped from the start.
    cut: bool,
    /// Bumped on every write, so the runner saves only when something came.
    version: u64,
}

impl Output {
    pub fn write(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut buffer = self.0.lock().unwrap();
        buffer.bytes.extend_from_slice(bytes);
        if buffer.bytes.len() > 2 * MAX_OUTPUT {
            let excess = buffer.bytes.len() - MAX_OUTPUT;
            buffer.bytes.drain(..excess);
            buffer.cut = true;
        }
        buffer.version += 1;
    }

    /// A line of the runner's own, e.g. that an image is being pulled.
    pub fn line(&self, text: &str) {
        self.write(format!("{text}\n").as_bytes());
    }

    /// The last [`MAX_OUTPUT`] bytes, whether the start was cut, and the version.
    pub fn snapshot(&self) -> (Vec<u8>, bool, u64) {
        let buffer = self.0.lock().unwrap();
        let start = buffer.bytes.len().saturating_sub(MAX_OUTPUT);
        (
            buffer.bytes[start..].to_vec(),
            buffer.cut || start > 0,
            buffer.version,
        )
    }
}

#[cfg(test)]
pub mod fake {
    //! A stand-in for Docker. A script's command says what its "container" does, one step per
    //! word: `print:<text>` (a line of output), `env:<NAME>` (prints `NAME=value`), `stdin`
    //! (prints what came on stdin), `sleep:<ms>`, `bytes:<n>` (prints n bytes), `exit:<code>`.
    //! The image `missing` can't be pulled, and a build whose Dockerfile says `FAIL` fails.

    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    use super::*;
    use crate::scripts::Image;

    #[derive(Default)]
    pub struct Fake {
        /// Images built so far.
        pub builds: AtomicUsize,
        /// Containers running now, and the most there were at once.
        pub running: AtomicUsize,
        pub most_running: AtomicUsize,
        pub cleaned_up: AtomicUsize,
    }

    impl Engine for Fake {
        fn prepare<'a>(
            &'a self,
            script: &'a Script,
            output: &'a Output,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                match &script.image {
                    Image::Pull(image) if image == "missing" => {
                        output.line("pull access denied for missing");
                        Err("couldn't pull missing: pull access denied".into())
                    }
                    Image::Pull(image) => Ok(image.clone()),
                    Image::Build(dockerfile) => {
                        let text = std::fs::read_to_string(script.dir.join(dockerfile))
                            .map_err(|err| err.to_string())?;
                        self.builds.fetch_add(1, Ordering::SeqCst);
                        output.line("Step 1/1");
                        if text.contains("FAIL") {
                            output.line("The command returned a non-zero code: 1");
                            return Err("the build failed".into());
                        }
                        Ok(format!("built/{}", script.name))
                    }
                }
            })
        }

        fn run<'a>(
            &'a self,
            launch: Launch,
            output: &'a Output,
            stop: BoxFuture<'a, ()>,
        ) -> BoxFuture<'a, Result<i64, String>> {
            Box::pin(async move {
                let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
                self.most_running.fetch_max(now, Ordering::SeqCst);
                let steps = async {
                    for step in launch.command.iter().flat_map(|word| word.split(' ')) {
                        let (what, arg) = step.split_once(':').unwrap_or((step, ""));
                        match what {
                            "print" => output.line(arg),
                            "env" => {
                                let prefix = format!("{arg}=");
                                let value = launch
                                    .env
                                    .iter()
                                    .rev()
                                    .find(|pair| pair.starts_with(&prefix));
                                output.line(value.map_or("unset", String::as_str));
                            }
                            "stdin" => output.write(&launch.stdin),
                            "sleep" => {
                                tokio::time::sleep(Duration::from_millis(arg.parse().unwrap()))
                                    .await
                            }
                            "bytes" => output.write(&vec![b'x'; arg.parse().unwrap()]),
                            "exit" => return arg.parse().unwrap(),
                            _ => {}
                        }
                    }
                    0
                };
                let code = tokio::select! {
                    code = steps => code,
                    () = stop => 137,
                };
                self.running.fetch_sub(1, Ordering::SeqCst);
                Ok(code)
            })
        }

        fn clean_up(&self) -> BoxFuture<'_, ()> {
            self.cleaned_up.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_keeps_its_last_megabyte() {
        let output = Output::default();
        output.write(b"start\n");
        let (bytes, cut, version) = output.snapshot();
        assert_eq!(
            (bytes.as_slice(), cut, version),
            (&b"start\n"[..], false, 1)
        );

        for _ in 0..5 {
            output.write(&vec![b'x'; MAX_OUTPUT / 2]);
        }
        output.write(b"end");
        let (bytes, cut, _) = output.snapshot();
        assert_eq!(bytes.len(), MAX_OUTPUT);
        assert!(cut);
        assert!(bytes.ends_with(b"xend"));
    }
}
