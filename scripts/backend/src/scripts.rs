//! Scripts: folders `<scripts dir>/<name>/` in the shared folder, each with a `script.yml` and
//! whatever files the script needs. Nothing about them is stored here: the folder is read every
//! time, so edits made with the shared-folder tools apply at once.
//!
//! ```yaml
//! description: What it does        # optional
//! image: python:3.12-slim          # an image to pull, or:
//! # build: Dockerfile              # a Dockerfile in the folder, built with the folder as context
//! command: ["python", "main.py"]   # a list (exec form), or a string (run with sh -c)
//! parameters: {type: object}       # optional: JSON Schema of the params object
//! timeout_s: 300                   # optional, default 300, max 3600
//! env: {LOG_LEVEL: info}           # optional, extra env vars
//! ```

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_NAME: usize = 64;
pub const DEFAULT_TIMEOUT_S: u64 = 300;
pub const MAX_TIMEOUT_S: u64 = 3600;
pub const FILE: &str = "script.yml";

/// Env vars the runner sets itself; a script's `env` can't override them.
pub const RESERVED_ENV: &[&str] = &[
    "BRX_URL",
    "BRX_API_KEY",
    "BRX_USER_ID",
    "BRX_USERNAME",
    "SCRIPT_NAME",
    "SCRIPT_RUN_ID",
    "SCRIPT_PARAMS",
];

/// A script's name, which is its folder's: lowercase `a-z0-9-`, at most 64 characters.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// `script.yml` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    description: Option<String>,
    image: Option<String>,
    build: Option<String>,
    command: Option<Command>,
    parameters: Option<Value>,
    timeout_s: Option<u64>,
    env: Option<BTreeMap<String, Value>>,
}

/// The command, as `script.yml` gives it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(
    untagged,
    expecting = "`command` must be a string or a list of strings"
)]
pub enum Command {
    /// Exec form: the program and its arguments.
    List(Vec<String>),
    /// Run with `sh -c`.
    Shell(String),
}

impl Command {
    /// The program and its arguments.
    pub fn argv(&self) -> Vec<String> {
        match self {
            Self::List(argv) => argv.clone(),
            Self::Shell(line) => vec!["sh".into(), "-c".into(), line.clone()],
        }
    }
}

/// Where a script's image comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Image {
    /// An image to pull when the host doesn't have it.
    Pull(String),
    /// A Dockerfile in the script's folder (its path there), built with the folder as context.
    Build(String),
}

/// A valid script.
#[derive(Clone, Debug)]
pub struct Script {
    pub name: String,
    /// Its folder, as the package sees it.
    pub dir: PathBuf,
    pub description: Option<String>,
    pub image: Image,
    pub command: Command,
    /// JSON Schema of the params object.
    pub parameters: Option<Value>,
    pub timeout_s: u64,
    pub env: Vec<(String, String)>,
}

/// Parses and checks a `script.yml`. The error says what's wrong, for the user to fix.
pub fn parse(name: &str, dir: &Path, text: &str) -> Result<Script, String> {
    // YAML 1.2 booleans only: `n`, `y`, `on` and `off` stay strings, as in JSON Schemas.
    let options = serde_saphyr::options! { strict_booleans: true };
    let file: File =
        serde_saphyr::from_str_with_options(text, options).map_err(|err| err.to_string())?;

    let image = match (file.image, file.build) {
        (Some(_), Some(_)) => return Err("`image` and `build` can't both be set".into()),
        (None, None) => return Err("`image` or `build` is required".into()),
        (Some(image), None) => {
            let image = image.trim();
            if image.is_empty() || image.chars().any(char::is_whitespace) {
                return Err("`image` must be an image name, e.g. python:3.12-slim".into());
            }
            Image::Pull(image.to_owned())
        }
        (None, Some(build)) => {
            let path = Path::new(&build);
            let inside = !build.is_empty()
                && path
                    .components()
                    .all(|component| matches!(component, Component::Normal(_) | Component::CurDir));
            if !inside {
                return Err(
                    "`build` must be the path of a Dockerfile inside the script's folder".into(),
                );
            }
            Image::Build(build)
        }
    };

    let command = match file.command {
        None => return Err("`command` is required".into()),
        Some(Command::List(argv)) if argv.is_empty() => {
            return Err("`command` can't be an empty list".into());
        }
        Some(Command::Shell(line)) if line.trim().is_empty() => {
            return Err("`command` can't be empty".into());
        }
        Some(command) => command,
    };

    if let Some(schema) = &file.parameters {
        if !schema.is_object() {
            return Err("`parameters` must be a JSON Schema object".into());
        }
        jsonschema::validator_for(schema)
            .map_err(|err| format!("`parameters` isn't a valid JSON Schema: {err}"))?;
    }

    let timeout_s = file.timeout_s.unwrap_or(DEFAULT_TIMEOUT_S);
    if !(1..=MAX_TIMEOUT_S).contains(&timeout_s) {
        return Err(format!("`timeout_s` must be 1 to {MAX_TIMEOUT_S}"));
    }

    let mut env = Vec::new();
    for (key, value) in file.env.unwrap_or_default() {
        if !valid_env_name(&key) {
            return Err(format!("`env`: {key:?} isn't a valid variable name"));
        }
        let value = match value {
            Value::String(value) => value,
            Value::Number(number) => number.to_string(),
            Value::Bool(value) => value.to_string(),
            _ => return Err(format!("`env`: {key} must be a string, number or boolean")),
        };
        env.push((key, value));
    }

    Ok(Script {
        name: name.to_owned(),
        dir: dir.to_owned(),
        description: file.description,
        image,
        command,
        parameters: file.parameters,
        timeout_s,
        env,
    })
}

pub fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

impl Script {
    /// Checks a run's params: an object, valid against `parameters` when there is a schema.
    pub fn check_params(&self, params: &Value) -> Result<(), String> {
        if !params.is_object() {
            return Err("params must be an object".into());
        }
        let Some(schema) = &self.parameters else {
            return Ok(());
        };
        let validator = jsonschema::validator_for(schema).map_err(|err| err.to_string())?;
        let errors: Vec<String> = validator
            .iter_errors(params)
            .map(|err| {
                let path = err.instance_path().to_string();
                if path.is_empty() {
                    err.to_string()
                } else {
                    format!("{path}: {err}")
                }
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!("invalid params: {}", errors.join("; ")))
        }
    }
}

/// Reads the script `name` from `root`: `None` when it has no folder, an error when its
/// `script.yml` is missing or invalid.
pub async fn load(root: &Path, name: &str) -> Option<Result<Script, String>> {
    if !valid_name(name) {
        return None;
    }
    let dir = root.join(name);
    if !tokio::fs::metadata(&dir)
        .await
        .is_ok_and(|meta| meta.is_dir())
    {
        return None;
    }
    Some(load_dir(name, dir).await)
}

async fn load_dir(name: &str, dir: PathBuf) -> Result<Script, String> {
    let text = match tokio::fs::read_to_string(dir.join(FILE)).await {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("the folder has no {FILE}"));
        }
        Err(err) => return Err(format!("{FILE} can't be read: {err}")),
    };
    let script = parse(name, &dir, &text)?;
    if let Image::Build(dockerfile) = &script.image
        && !tokio::fs::metadata(dir.join(dockerfile))
            .await
            .is_ok_and(|meta| meta.is_file())
    {
        return Err(format!(
            "`build`: there's no file {dockerfile} in the folder"
        ));
    }
    Ok(script)
}

/// A script as listed: valid, or with what's wrong with it.
pub struct Listed {
    pub name: String,
    pub script: Result<Script, String>,
}

/// Every folder in `root`, by name. Hidden ones are skipped; the others with a name a script
/// can't have are listed with that error.
pub async fn list(root: &Path) -> std::io::Result<Vec<Listed>> {
    let mut entries = match tokio::fs::read_dir(root).await {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut listed = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        if !entry.file_type().await?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let script = if valid_name(&name) {
            load_dir(&name, entry.path()).await
        } else {
            Err(format!(
                "a script's folder name must be lowercase a-z, 0-9 and -, at most {MAX_NAME} characters"
            ))
        };
        listed.push(Listed { name, script });
    }
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parsed(text: &str) -> Result<Script, String> {
        parse("demo", Path::new("/shared/scripts/demo"), text)
    }

    #[test]
    fn names() {
        assert!(valid_name("rebase-task-2"));
        assert!(valid_name(&"a".repeat(64)));
        for bad in ["", "Rebase", "a_b", "a.b", "../x", "a b", &"a".repeat(65)] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_full_script_yml() {
        let script = parsed(
            r#"
description: Rebase a task's branch
image: python:3.12-slim
command: ["python", "main.py"]
parameters:
  type: object
  properties: {task_id: {type: integer}}
  required: [task_id]
timeout_s: 60
env: {LOG_LEVEL: info, RETRIES: 3, DRY: true}
"#,
        )
        .unwrap();
        assert_eq!(
            script.description.as_deref(),
            Some("Rebase a task's branch")
        );
        assert_eq!(script.image, Image::Pull("python:3.12-slim".into()));
        assert_eq!(script.command.argv(), ["python", "main.py"]);
        assert_eq!(script.timeout_s, 60);
        assert_eq!(
            script.env,
            [
                ("DRY".to_owned(), "true".to_owned()),
                ("LOG_LEVEL".into(), "info".into()),
                ("RETRIES".into(), "3".into()),
            ]
        );
        assert!(script.check_params(&json!({"task_id": 4})).is_ok());
        let err = script.check_params(&json!({"task_id": "x"})).unwrap_err();
        assert!(err.contains("/task_id"), "{err}");
        let err = script.check_params(&json!({})).unwrap_err();
        assert!(err.contains("task_id"), "{err}");
        assert!(script.check_params(&json!([1])).is_err());
    }

    #[test]
    fn a_minimal_one_with_a_shell_command_or_a_build() {
        let script = parsed("image: alpine\ncommand: echo hi && date\n").unwrap();
        assert_eq!(script.command.argv(), ["sh", "-c", "echo hi && date"]);
        assert_eq!(script.timeout_s, DEFAULT_TIMEOUT_S);
        assert!(script.parameters.is_none());
        assert!(script.check_params(&json!({"anything": 1})).is_ok());

        let script = parsed("build: docker/Dockerfile\ncommand: [./run]\n").unwrap();
        assert_eq!(script.image, Image::Build("docker/Dockerfile".into()));
    }

    #[test]
    fn only_yaml_1_2_spellings_are_booleans() {
        let script = parsed(
            "image: alpine\ncommand: x\nenv: {MODE: on}\n\
             parameters: {type: object, properties: {n: {type: integer}}, required: [n]}\n",
        )
        .unwrap();
        assert_eq!(script.env, [("MODE".to_string(), "on".to_string())]);
        assert_eq!(script.parameters.unwrap()["required"], json!(["n"]));
    }

    #[test]
    fn mistakes_are_named() {
        let cases = [
            ("command: [x]\n", "`image` or `build` is required"),
            (
                "image: alpine\nbuild: Dockerfile\ncommand: [x]\n",
                "can't both be set",
            ),
            ("image: alpine\n", "`command` is required"),
            ("image: alpine\ncommand: []\n", "empty list"),
            (
                "image: alpine\ncommand: true\n",
                "a string or a list of strings",
            ),
            ("image: alpine\ncommand: \"  \"\n", "can't be empty"),
            ("image: two words\ncommand: x\n", "`image` must be"),
            (
                "build: ../Dockerfile\ncommand: x\n",
                "inside the script's folder",
            ),
            (
                "build: /etc/Dockerfile\ncommand: x\n",
                "inside the script's folder",
            ),
            ("image: alpine\ncommand: x\ntimeout_s: 0\n", "`timeout_s`"),
            (
                "image: alpine\ncommand: x\ntimeout_s: 3601\n",
                "`timeout_s`",
            ),
            (
                "image: alpine\ncommand: x\nenv: {1X: a}\n",
                "valid variable name",
            ),
            (
                "image: alpine\ncommand: x\nenv: {X: [1]}\n",
                "string, number or boolean",
            ),
            (
                "image: alpine\ncommand: x\nparameters: 3\n",
                "JSON Schema object",
            ),
            (
                "image: alpine\ncommand: x\nparameters: {type: nope}\n",
                "valid JSON Schema",
            ),
            ("image: alpine\ncommand: x\nimgae: y\n", "imgae"),
            ("image: [alpine\n", ""),
        ];
        for (text, expected) in cases {
            let err = parsed(text).map(|_| ()).unwrap_err();
            assert!(err.contains(expected), "{text:?}: {err}");
        }
    }

    #[tokio::test]
    async fn listing_reads_the_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in ["good", "broken", "empty", "Bad_Name", ".hidden", "built"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        std::fs::write(root.join("good/script.yml"), "image: alpine\ncommand: x\n").unwrap();
        std::fs::write(root.join("broken/script.yml"), "image: [\n").unwrap();
        std::fs::write(
            root.join("built/script.yml"),
            "build: Dockerfile\ncommand: x\n",
        )
        .unwrap();
        std::fs::write(root.join("a-file"), "").unwrap();

        let listed = list(root).await.unwrap();
        let names: Vec<_> = listed.iter().map(|listed| listed.name.as_str()).collect();
        assert_eq!(names, ["Bad_Name", "broken", "built", "empty", "good"]);
        let error = |name: &str| {
            listed
                .iter()
                .find(|listed| listed.name == name)
                .unwrap()
                .script
                .as_ref()
                .err()
                .cloned()
        };
        assert!(error("Bad_Name").unwrap().contains("folder name"));
        assert!(error("broken").is_some());
        assert!(error("built").unwrap().contains("no file Dockerfile"));
        assert!(error("empty").unwrap().contains("no script.yml"));
        assert_eq!(error("good"), None);

        assert!(load(root, "good").await.unwrap().is_ok());
        assert!(load(root, "empty").await.unwrap().is_err());
        assert!(load(root, "missing").await.is_none());
        assert!(load(root, "Bad_Name").await.is_none());
        assert!(load(root, "a-file").await.is_none());
        assert!(list(&root.join("nothing")).await.unwrap().is_empty());
    }
}
