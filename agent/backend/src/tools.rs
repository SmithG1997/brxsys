//! Tools from packages: packages (or dev tunnels) with the `brxsys.ai-tools` label, called through
//! the system's proxy (see `brxsys-tool-api`). They're looked up at the start of each run, so a run
//! has the same tools throughout, and a package that doesn't answer is left out of it.

use std::{collections::HashSet, time::Duration};

use brxsys_provider_api::{ContentBlock, Tool};
use brxsys_tool_api::{Content, LABEL, TOOLS_PATH, ToolCall, ToolDefinition, ToolOutput, VERSION};
use futures_util::future::join_all;
use serde_json::Value;

use crate::system_api::SystemApi;

/// How long a package gets to list its tools.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// A call that takes longer is given up. Tools that wait (a shell command) wait less.
const CALL_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// What a tool's answer is cut to, for the model.
const MAX_OUTPUT_BYTES: usize = 100_000;
/// What the model takes as a tool's name.
const MAX_NAME_LEN: usize = 64;

#[derive(Clone)]
pub struct Tools {
    api: SystemApi,
}

/// The tools a run has.
#[derive(Default)]
pub struct Toolset {
    tools: Vec<Entry>,
}

struct Entry {
    /// As the model knows it: `<package>_<name>`.
    name: String,
    package: String,
    definition: ToolDefinition,
}

impl Tools {
    pub fn new(api: SystemApi) -> Self {
        Self { api }
    }

    /// The tools the packages have now.
    pub async fn discover(&self) -> Toolset {
        let Ok((url, token)) = self.api.system() else {
            return Toolset::default();
        };
        let packages = match self.api.packages(LABEL, VERSION).await {
            Ok(packages) => packages,
            Err(err) => {
                tracing::warn!(%err, "couldn't list the tool packages");
                return Toolset::default();
            }
        };
        let lists = join_all(packages.into_iter().map(|package| async move {
            let list = self
                .api
                .http
                .get(format!("{url}/pkg/{}{TOOLS_PATH}", package.name))
                .timeout(LIST_TIMEOUT)
                .bearer_auth(token)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            let list = match list {
                Ok(response) => response.json::<Vec<ToolDefinition>>().await,
                Err(err) => Err(err),
            };
            match list {
                Ok(list) => Some((package.name, list)),
                Err(err) => {
                    tracing::warn!(package = package.name, %err, "a tool package didn't answer");
                    None
                }
            }
        }))
        .await;
        Toolset::new(lists.into_iter().flatten().collect())
    }

    /// Runs one of the set's tools. Whatever goes wrong is the tool's error, for the model.
    pub async fn call(
        &self,
        toolset: &Toolset,
        name: &str,
        input: &Value,
        session: i64,
        user: i64,
    ) -> ToolOutput {
        let Some(entry) = toolset.tools.iter().find(|entry| entry.name == name) else {
            return ToolOutput::error(format!("there's no tool called {name}"));
        };
        if entry.definition.requires_approval {
            return ToolOutput::error(
                "this tool needs the user's approval for each call, which the agent can't ask \
                 for yet",
            );
        }
        let output = self.send(entry, input, session, user).await;
        output.unwrap_or_else(|err| {
            tracing::info!(tool = name, %err, "a tool call failed");
            ToolOutput::error(err)
        })
    }

    async fn send(
        &self,
        entry: &Entry,
        input: &Value,
        session: i64,
        user: i64,
    ) -> Result<ToolOutput, String> {
        let (url, token) = self.api.system()?;
        let call = ToolCall {
            input: input.clone(),
            session: session.to_string(),
            user: Some(user),
        };
        let response = self
            .api
            .http
            .post(format!(
                "{url}/pkg/{}{TOOLS_PATH}/{}",
                entry.package, entry.definition.name
            ))
            .timeout(CALL_TIMEOUT)
            .bearer_auth(token)
            .json(&call)
            .send()
            .await
            .map_err(|err| format!("couldn't reach {}: {err}", entry.package))?;
        let status = response.status();
        if !status.is_success() {
            let body: Value = response.json().await.unwrap_or_default();
            return Err(body["error"]
                .as_str()
                .map_or_else(|| format!("{} answered {status}", entry.package), str::to_owned));
        }
        response
            .json()
            .await
            .map_err(|err| format!("{} answered something else: {err}", entry.package))
    }
}

impl Toolset {
    /// Each package's tools under `<package>_<name>`; the first of two with the same name wins.
    fn new(packages: Vec<(String, Vec<ToolDefinition>)>) -> Self {
        let mut names = HashSet::new();
        let mut tools = Vec::new();
        for (package, definitions) in packages {
            for definition in definitions {
                let name = exposed_name(&package, &definition.name);
                if definition.name.is_empty() || !names.insert(name.clone()) {
                    tracing::warn!(package, tool = definition.name, "skipping a tool");
                    continue;
                }
                tools.push(Entry {
                    name,
                    package: package.clone(),
                    definition,
                });
            }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        Self { tools }
    }

    /// For the provider.
    pub fn definitions(&self) -> Vec<Tool> {
        self.tools
            .iter()
            .map(|entry| Tool {
                name: entry.name.clone(),
                description: entry.definition.description.clone(),
                input_schema: entry.definition.input_schema.clone(),
            })
            .collect()
    }
}

/// `<package>_<name>`, in what models take as a tool's name: letters, digits, `_` and `-`, at most
/// 64 characters.
fn exposed_name(package: &str, name: &str) -> String {
    format!("{package}_{name}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(MAX_NAME_LEN)
        .collect()
}

/// A tool's answer as a tool result's content, cut to size.
pub fn result_content(output: &ToolOutput) -> Vec<ContentBlock> {
    let mut text: String = output
        .content
        .iter()
        .filter_map(|content| match content {
            Content::Text { text } => Some(text.as_str()),
            Content::Unknown => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.len() > MAX_OUTPUT_BYTES {
        let cut = text.floor_char_boundary(MAX_OUTPUT_BYTES);
        text.truncate(cut);
        text.push_str("\n\n[cut: the output was too long]");
    }
    if text.is_empty() {
        text = if output.is_error { "failed" } else { "done" }.into();
    }
    vec![ContentBlock::Text { text }]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition {
            name: name.into(),
            description: String::new(),
            input_schema: json!({"type": "object"}),
            requires_approval: false,
        }
    }

    #[test]
    fn names_tools_by_package() {
        let toolset = Toolset::new(vec![
            ("dev_sandbox".into(), vec![tool("shell"), tool("read.file"), tool("")]),
            ("sandbox".into(), vec![tool("shell")]),
            ("dev".into(), vec![tool("sandbox_shell")]),
        ]);
        let names: Vec<_> = toolset.definitions().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            ["dev_sandbox_read_file", "dev_sandbox_shell", "sandbox_shell"]
        );
        assert_eq!(exposed_name(&"p".repeat(70), "x").len(), MAX_NAME_LEN);
    }

    #[test]
    fn cuts_long_output() {
        let output = ToolOutput::text("é".repeat(MAX_OUTPUT_BYTES));
        let content = result_content(&output);
        let [ContentBlock::Text { text }] = content.as_slice() else {
            panic!()
        };
        assert!(text.len() < MAX_OUTPUT_BYTES + 100 && text.ends_with("too long]"));
        let empty = ToolOutput {
            content: vec![],
            is_error: true,
        };
        assert_eq!(
            result_content(&empty),
            [ContentBlock::Text {
                text: "failed".into()
            }]
        );
    }
}
