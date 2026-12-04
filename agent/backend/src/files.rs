//! The agent's tool for looking at a file in the system's file store (`/api/files/<id>`), e.g. an
//! image the user uploaded or one shared in the chat: `files_view`. Images come back as images
//! (see `images.rs`), text files as their text; the file is read as this package, as anyone
//! authenticated can read the store's files.

use std::time::Duration;

use brxsys_tool_api::{ToolDefinition, ToolOutput};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    images::{self, size},
    system_api::SystemApi,
};

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "files";
/// The largest file it reads: as big as an image the agent takes.
const MAX_BYTES: u64 = images::MAX_BYTES as u64;
/// How long reading a file's metadata may take; its bytes take as long as an image's.
const META_TIMEOUT: Duration = Duration::from_secs(10);

pub fn definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "view".into(),
        description: format!(
            "Look at a file in the system's file store by its id, as in /api/files/<id> (e.g. an \
             image the user uploaded or shared in the chat). A PNG, JPEG, GIF or WebP image comes \
             back as an image you can see, a text file as its text; other files (video, audio, \
             …) only say what they are. At most {} MB.",
            MAX_BYTES / 1024 / 1024
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "The file's id: the hex after /api/files/." },
            },
            "required": ["id"],
            "additionalProperties": false,
        }),
        requires_approval: false,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewInput {
    id: String,
}

/// What the file store says of a file at `/api/files/<id>/meta`.
#[derive(Deserialize)]
struct Meta {
    filename: String,
    content_type: String,
    size: u64,
}

/// Runs one of the tools, by its name without the prefix. Whatever goes wrong is its error.
pub async fn call(api: &SystemApi, name: &str, input: Value) -> ToolOutput {
    let result = match name {
        "view" => match serde_json::from_value(input) {
            Ok(input) => view(api, input).await,
            Err(err) => Err(format!("invalid input: {err}")),
        },
        _ => Err(format!("there's no tool {NAME}_{name}")),
    };
    result.unwrap_or_else(ToolOutput::error)
}

async fn view(api: &SystemApi, input: ViewInput) -> Result<ToolOutput, String> {
    // A pasted URL or path works too.
    let id = input.id.trim().trim_end_matches('/');
    let id = id.rsplit('/').next().unwrap_or(id);
    let missing = || format!("there's no file {id} in the file store");
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(missing());
    }
    let meta = meta(api, id).await?.ok_or_else(missing)?;
    let what = format!(
        "file {id} ({}, {}, {})",
        meta.filename,
        meta.content_type,
        size(meta.size)
    );
    // Their bytes are no use to the model: not downloaded, whatever their size.
    let essence = meta.content_type.split(';').next().unwrap_or_default().trim();
    let kind = essence.split('/').next().unwrap_or_default().to_ascii_lowercase();
    if kind == "video" || kind == "audio" {
        let article = if kind == "audio" { "an" } else { "a" };
        return Ok(ToolOutput::text(format!(
            "{what}: {article} {kind} file, which can't be shown here; the user can play it in \
             the chat"
        )));
    }
    if meta.size > MAX_BYTES {
        return Err(format!(
            "{what} is too big: at most {} MB",
            MAX_BYTES / 1024 / 1024
        ));
    }
    let bytes = images::download(api, id)
        .await
        .map_err(|err| format!("couldn't read file {id}: {err}"))?
        .ok_or_else(missing)?;
    if let Some(image) = images::file_output(&what, &bytes) {
        return Ok(image);
    }
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return Err(format!(
            "{what} isn't an image or text: only those can be viewed"
        ));
    }
    match String::from_utf8(bytes) {
        Ok(text) => Ok(ToolOutput::text(format!("{what}:\n\n{text}"))),
        Err(_) => Err(format!(
            "{what} isn't an image or UTF-8 text: only those can be viewed"
        )),
    }
}

/// A file's metadata from the store; `None` when it isn't there.
async fn meta(api: &SystemApi, id: &str) -> Result<Option<Meta>, String> {
    let (system, token) = api.system()?;
    let failed = |err: reqwest::Error| format!("couldn't read file {id}: {err}");
    let response = api
        .http
        .get(format!("{system}/api/files/{id}/meta"))
        .timeout(META_TIMEOUT)
        .bearer_auth(token)
        .send()
        .await
        .map_err(failed)?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response.error_for_status().map_err(failed)?;
    response.json().await.map(Some).map_err(failed)
}

#[cfg(test)]
mod tests {
    use axum::{
        Json, Router, extract::Path, http::StatusCode, response::IntoResponse, routing::get,
    };
    use base64::{Engine, engine::general_purpose::STANDARD};
    use brxsys_tool_api::Content;

    use super::*;
    use crate::images::tests::png_data;

    /// A file store with a PNG (`…01`), a text file (`…02`), a binary file (`…03`), one said to
    /// be too big (`…04`), a big video (`…05`) and a song (`…06`), whose bytes it never serves.
    async fn store() -> (SystemApi, Vec<u8>) {
        let png = STANDARD.decode(png_data(40, 30, true)).unwrap();
        let files: Vec<(&str, &str, Vec<u8>)> = vec![
            ("shot.png", "image/png", png.clone()),
            ("notes.md", "text/markdown", b"# Notes\nhello".to_vec()),
            (
                "data.bin",
                "application/octet-stream",
                b"\0\x01\x02".to_vec(),
            ),
            ("huge.png", "image/png", b"x".to_vec()),
            ("clip.mp4", "video/mp4", b"video".to_vec()),
            ("song.mp3", "Audio/MPEG; x=y", b"audio".to_vec()),
        ];
        let find = move |id: &str| {
            let index = usize::from_str_radix(id, 16).ok()?.checked_sub(1)?;
            files.get(index).cloned()
        };
        let meta_find = find.clone();
        let app = Router::new()
            .route(
                "/api/files/{id}/meta",
                get(move |Path(id): Path<String>| async move {
                    let Some((filename, content_type, bytes)) = meta_find(&id) else {
                        return StatusCode::NOT_FOUND.into_response();
                    };
                    let size = match filename {
                        "huge.png" => MAX_BYTES + 1,
                        "clip.mp4" => 150 * 1024 * 1024,
                        _ => bytes.len() as u64,
                    };
                    let meta = json!({"id": id, "filename": filename, "content_type": content_type, "size": size});
                    Json(meta).into_response()
                }),
            )
            .route(
                "/api/files/{id}",
                get(move |Path(id): Path<String>| async move {
                    match find(&id) {
                        Some((_, content_type, _)) if content_type.starts_with("video/") || content_type.starts_with("Audio/") => {
                            panic!("{id} was downloaded")
                        }
                        Some((_, _, bytes)) => bytes.into_response(),
                        None => StatusCode::NOT_FOUND.into_response(),
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (SystemApi::at(&url, "bxp_test"), png)
    }

    fn id(n: u32) -> String {
        format!("{n:032x}")
    }

    fn text(output: &ToolOutput) -> &str {
        match &output.content[0] {
            Content::Text { text } => text,
            _ => panic!("no text in {output:?}"),
        }
    }

    #[tokio::test]
    async fn views_images_and_text_files() {
        let (api, png) = store().await;
        let output = call(&api, "view", json!({"id": id(1)})).await;
        assert!(!output.is_error, "{output:?}");
        let what = format!(
            "file {} (shot.png, image/png, {})",
            id(1),
            size(png.len() as u64)
        );
        assert_eq!(
            output.content,
            [
                Content::Text {
                    text: format!(
                        "{what}: PNG image, 40x30 pixels, {}",
                        size(png.len() as u64)
                    )
                },
                Content::image("image/png", STANDARD.encode(&png)),
            ]
        );
        // As a URL from the chat, too.
        let url = format!("/api/files/{}", id(1));
        assert_eq!(call(&api, "view", json!({"id": url})).await, output);

        let output = call(&api, "view", json!({"id": id(2)})).await;
        assert_eq!(
            output,
            ToolOutput::text(format!(
                "file {} (notes.md, text/markdown, 13 B):\n\n# Notes\nhello",
                id(2)
            ))
        );
    }

    #[tokio::test]
    async fn tells_what_video_and_audio_files_are_without_downloading_them() {
        let (api, _) = store().await;
        let output = call(&api, "view", json!({"id": id(5)})).await;
        assert_eq!(
            output,
            ToolOutput::text(format!(
                "file {} (clip.mp4, video/mp4, 150.0 MB): a video file, which can't be shown \
                 here; the user can play it in the chat",
                id(5)
            ))
        );
        let output = call(&api, "view", json!({"id": id(6)})).await;
        assert!(!output.is_error);
        assert!(text(&output).ends_with(": an audio file, which can't be shown here; the user can play it in the chat"), "{}", text(&output));
    }

    #[tokio::test]
    async fn says_why_it_cant_view_a_file() {
        let (api, _) = store().await;
        for (input, error) in [
            (json!({"id": id(3)}), "isn't an image or text"),
            (json!({"id": id(4)}), "is too big: at most 10 MB"),
            (json!({"id": id(9)}), "there's no file"),
            (json!({"id": "../users"}), "there's no file"),
            (json!({"id": ""}), "there's no file"),
            (json!({"file": "x"}), "invalid input"),
        ] {
            let output = call(&api, "view", input.clone()).await;
            assert!(output.is_error, "{input}");
            assert!(text(&output).contains(error), "{input}: {}", text(&output));
        }
        let nowhere = SystemApi::at("http://127.0.0.1:9", "bxp_test");
        let output = call(&nowhere, "view", json!({"id": id(1)})).await;
        assert!(output.is_error && text(&output).starts_with("couldn't read file "));
    }
}
