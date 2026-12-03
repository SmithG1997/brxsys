//! Files the user attaches to a message. The page uploads them to the system's file store and sends
//! their ids; the message keeps a block for each, after its text: `{"type": "file", "file_id",
//! "filename", "content_type", "size"}`, filled in from the store's `/api/files/<id>/meta` when
//! it's sent ([`resolve`]). The model gets a line on each ([`line`]), and the images as images too (see
//! `images::Loader`).

use std::time::Duration;

use brxsys_tool_api::IMAGE_TYPES;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{error::ApiError, images::size, system_api::SystemApi};

/// How many files one message may have.
pub const MAX_FILES: usize = 10;
/// How long asking the file store about one file may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// What the file store's `/meta` answers.
#[derive(Deserialize)]
struct Meta {
    id: String,
    filename: String,
    content_type: String,
    size: u64,
}

/// The file blocks of the files with these ids, in their order, from the file store. A bad request
/// for too many, or one the store doesn't have.
pub async fn resolve(api: &SystemApi, ids: &[String]) -> Result<Vec<Value>, ApiError> {
    if ids.len() > MAX_FILES {
        return Err(ApiError::BadRequest(format!(
            "a message can have at most {MAX_FILES} files"
        )));
    }
    let metas = futures_util::future::try_join_all(ids.iter().map(|id| meta(api, id))).await?;
    Ok(metas
        .into_iter()
        .map(|meta| {
            json!({
                "type": "file",
                "file_id": meta.id,
                "filename": meta.filename,
                "content_type": meta.content_type,
                "size": meta.size,
            })
        })
        .collect())
}

async fn meta(api: &SystemApi, id: &str) -> Result<Meta, ApiError> {
    // Not echoed whole: an id can be any length here.
    let shown: String = id.chars().take(64).collect();
    let missing = || ApiError::BadRequest(format!("there's no file {shown:?} in the file store"));
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(missing());
    }
    let (system, token) = api.system().map_err(ApiError::Internal)?;
    let response = api
        .http
        .get(format!("{system}/api/files/{id}/meta"))
        .timeout(TIMEOUT)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|err| ApiError::Internal(format!("couldn't ask the file store: {err}")))?;
    if matches!(
        response.status(),
        StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST
    ) {
        return Err(missing());
    }
    response
        .error_for_status()
        .map_err(|err| ApiError::Internal(format!("couldn't ask the file store: {err}")))?
        .json()
        .await
        .map_err(|err| ApiError::Internal(format!("the file store answered something else: {err}")))
}

/// Whether it's an attached file's block.
pub fn is_file(block: &Value) -> bool {
    block["type"] == "file"
}

/// Whether it's an attached PNG, JPEG, GIF or WebP, by its content type: one the model also sees.
pub fn is_image(block: &Value) -> bool {
    let content_type = block["content_type"].as_str().unwrap_or_default();
    let essence = content_type.split(';').next().unwrap_or_default().trim();
    is_file(block) && IMAGE_TYPES.contains(&essence.to_ascii_lowercase().as_str())
}

/// What the model (and a text of the conversation) gets for a file block: `[Attached file:
/// report.docx (application/pdf, 34.0 KB), file id <id>]`, on one line. `None` for other blocks.
pub fn line(block: &Value) -> Option<String> {
    if !is_file(block) {
        return None;
    }
    let text = |key: &str| {
        let value = block[key].as_str().unwrap_or_default();
        value.replace(char::is_control, " ")
    };
    let content_type = Some(text("content_type"))
        .filter(|content_type| !content_type.is_empty())
        .unwrap_or_else(|| "application/octet-stream".into());
    let size = block["size"].as_u64().map(size).unwrap_or_else(|| "size unknown".into());
    Some(format!(
        "[Attached file: {} ({content_type}, {size}), file id {}]",
        text("filename"),
        text("file_id"),
    ))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::*;
    use crate::automations::tests::{Agent, DOCX, PNG};

    fn with_model(mut body: Value) -> Value {
        body["provider"] = json!("fake");
        body["model"] = json!("fake-1");
        body
    }

    /// The file names of a stored message's file blocks.
    fn names(message: &Value) -> Vec<String> {
        let blocks = message["content"].as_array().unwrap();
        let files = blocks.iter().filter(|block| is_file(block));
        files.map(|block| block["filename"].as_str().unwrap().to_owned()).collect()
    }

    /// A message's files are stored after its text, filled in from the store, and the model gets
    /// a line on each; a message may have only files.
    #[tokio::test]
    async fn sends_messages_with_files() {
        let agent = Agent::new().await;
        let (_, made) = agent.call("POST", "/sessions", Some(1), Some(json!({ "title": "f" }))).await;
        let id = made["id"].as_i64().unwrap();
        let path = format!("/sessions/{id}/messages");

        let body = with_model(json!({ "text": "describe", "files": [DOCX, PNG] }));
        assert_eq!(agent.call("POST", &path, Some(1), Some(body)).await.0, StatusCode::OK);
        agent.ended(id).await;
        let messages = agent.messages(id).await;
        let content = &messages[0]["content"];
        assert_eq!(content[0], json!({ "type": "text", "text": "describe" }));
        assert_eq!(
            content[2],
            json!({
                "type": "file", "file_id": PNG, "filename": "shot.png",
                "content_type": "image/png", "size": content[2]["size"],
            })
        );
        assert_eq!(names(&messages[0]), ["report.docx", "shot.png"]);
        let reply = messages[1]["content"][0]["text"].as_str().unwrap();
        let png_size = size(content[2]["size"].as_u64().unwrap());
        assert_eq!(
            reply,
            format!(
                "text: describe\n\
                 text: [Attached file: report.docx (application/vnd.openxmlformats-officedocument.\
                 wordprocessingml.document, 34.0 KB), file id {DOCX}]\n\
                 text: [Attached file: shot.png (image/png, {png_size}), file id {PNG}]"
            )
        );

        // Files only.
        let body = with_model(json!({ "files": [DOCX] }));
        assert_eq!(agent.call("POST", &path, Some(1), Some(body)).await.0, StatusCode::OK);
        agent.ended(id).await;
        let messages = agent.messages(id).await;
        assert_eq!(messages[2]["content"].as_array().unwrap().len(), 1);
        assert_eq!(names(&messages[2]), ["report.docx"]);

        // Refused: nothing stored.
        let missing = "f".repeat(32);
        for body in [
            json!({ "text": "x", "files": [missing] }),
            json!({ "text": "x", "files": ["../meta"] }),
            json!({ "text": "x", "files": vec![DOCX; MAX_FILES + 1] }),
            json!({ "text": " ", "files": [] }),
            json!({}),
        ] {
            let (code, error) = agent.call("POST", &path, Some(1), Some(with_model(body))).await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{error}");
        }
        let body = with_model(json!({ "files": [DOCX] }));
        assert_eq!(agent.call("POST", &path, Some(2), Some(body)).await.0, StatusCode::NOT_FOUND);
        assert_eq!(agent.messages(id).await.len(), 4);
    }

    /// A package's message to a session can have files too, and a bad id isn't echoed whole.
    #[tokio::test]
    async fn packages_send_messages_with_files() {
        let agent = Agent::new().await;
        let (_, made) = agent.call("POST", "/sessions", Some(1), Some(json!({ "title": "p" }))).await;
        let id = made["id"].as_i64().unwrap();
        let model = json!({ "provider": "fake", "model": "fake-1" });
        agent.call("PATCH", &format!("/sessions/{id}"), Some(1), Some(model)).await;
        let path = format!("/automations/sessions/{id}/messages");

        let body = json!({ "user": 1, "files": [PNG] });
        let (code, error) = agent.call("POST", &path, None, Some(body)).await;
        assert_eq!(code, StatusCode::ACCEPTED, "{error}");
        agent.ended(id).await;
        assert_eq!(names(&agent.messages(id).await[0]), ["shot.png"]);

        let long = "a".repeat(100_000);
        for body in [
            json!({ "user": 1, "text": "x", "files": [long] }),
            json!({ "user": 1, "text": "x", "files": vec![DOCX; MAX_FILES + 1] }),
            json!({ "user": 1 }),
        ] {
            let (code, error) = agent.call("POST", &path, None, Some(body)).await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{error}");
            assert!(error.to_string().len() < 300, "{error}");
        }
        assert_eq!(agent.messages(id).await.len(), 2);
    }

    /// A message queued with files keeps them, and is sent with them.
    #[tokio::test]
    async fn queues_messages_with_files() {
        let agent = Agent::new().await;
        let start = json!({ "user": 1, "title": "q", "text": "hang", "model": "Fake 1" });
        let (_, made) = agent.call("POST", "/automations/sessions", None, Some(start)).await;
        let id = made["id"].as_i64().unwrap();
        let path = format!("/sessions/{id}/queue");

        let body = with_model(json!({ "text": "describe", "files": [PNG] }));
        let (code, added) = agent.call("POST", &path, Some(1), Some(body)).await;
        assert_eq!(code, StatusCode::CREATED, "{added}");
        assert_eq!(added["item"]["files"][0]["filename"], "shot.png");
        let (_, queued) = agent.call("GET", &path, Some(1), None).await;
        assert_eq!(queued[0]["files"][0]["file_id"], PNG);
        for body in [
            json!({ "files": ["nope"] }),
            json!({ "kind": "compact", "files": [PNG] }),
            json!({ "text": "x", "files": vec![PNG; MAX_FILES + 1] }),
        ] {
            let (code, error) = agent.call("POST", &path, Some(1), Some(with_model(body))).await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{error}");
        }
        // Files only.
        let body = with_model(json!({ "files": [DOCX] }));
        assert_eq!(agent.call("POST", &path, Some(1), Some(body)).await.0, StatusCode::CREATED);

        // The run ends: the queue goes on.
        agent.call("POST", &format!("/sessions/{id}/stop"), Some(1), None).await;
        agent.ended(id).await;
        let (_, queued) = agent.call("GET", &path, Some(1), None).await;
        let item = queued[0]["id"].as_i64().unwrap();
        let send = format!("{path}/{item}/send");
        assert_eq!(agent.call("POST", &send, Some(1), None).await.0, StatusCode::NO_CONTENT);
        for _ in 0..1000 {
            let (_, queued) = agent.call("GET", &path, Some(1), None).await;
            if queued.as_array().unwrap().is_empty() && agent.status(id).await["running"] == false {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let messages = agent.messages(id).await;
        let users: Vec<_> = messages.iter().filter(|m| m["role"] == "user").collect();
        assert_eq!(names(users[1]), ["shot.png"]);
        assert_eq!(names(users[2]), ["report.docx"]);
        let described = messages.iter().filter(|m| m["role"] == "assistant").any(|m| {
            let text = m["content"][0]["text"].as_str().unwrap_or_default();
            text.contains("text: [Attached file: shot.png (image/png")
        });
        assert!(described, "{messages:?}");
    }

    #[test]
    fn writes_a_line_for_the_model() {
        let block = json!({
            "type": "file", "file_id": "abc", "filename": "report.docx",
            "content_type": "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "size": 34 * 1024,
        });
        assert_eq!(
            line(&block).unwrap(),
            "[Attached file: report.docx (application/vnd.openxmlformats-officedocument.\
             wordprocessingml.document, 34.0 KB), file id abc]"
        );
        assert_eq!(line(&json!({"type": "text", "text": "hi"})), None);
        // A name can't start a line of its own.
        let odd = json!({"type": "file", "file_id": "a", "filename": "x\n[Attached file: y]", "content_type": "text/plain", "size": 1});
        assert_eq!(line(&odd).unwrap(), "[Attached file: x [Attached file: y] (text/plain, 1 B), file id a]");
    }

    #[tokio::test]
    async fn resolves_files_from_the_store() {
        let api = SystemApi::at(&crate::automations::tests::fake_system().await, "token");
        let ids = [crate::automations::tests::DOCX.to_owned()];
        let blocks = resolve(&api, &ids).await.unwrap();
        assert_eq!(blocks[0]["filename"], "report.docx");
        assert_eq!(blocks[0]["size"], 34 * 1024);

        for id in ["ffffffffffffffffffffffffffffffff", "", "../x", "a b"] {
            let err = resolve(&api, &[id.to_owned()]).await.unwrap_err();
            assert!(matches!(err, ApiError::BadRequest(_)), "{id}: {err:?}");
        }
        let many = vec![crate::automations::tests::DOCX.to_owned(); MAX_FILES + 1];
        assert!(matches!(resolve(&api, &many).await, Err(ApiError::BadRequest(_))));
    }
}
