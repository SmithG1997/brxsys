//! Images in tool results. A tool's image (see `brxsys-tool-api`) is checked, scaled down and
//! re-encoded ([`prepare`]), then uploaded to the system's file store: the stored message keeps a
//! reference to it ([`StoredImage`]), never its bytes. Before each request to the model, the
//! references are turned back into image blocks with the bytes from the store ([`Loader`]), or
//! into a text note for a model that can't see images, or when the file is gone.

use std::{collections::HashMap, io::Cursor, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use brxsys_provider_api::ContentBlock;
use brxsys_tool_api::{Content, IMAGE_TYPES, ToolOutput, image_info};
use image::{
    DynamicImage, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use reqwest::{StatusCode, Url, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{attachments, system_api::SystemApi};

/// How many images of one tool result the model gets; the rest are left out with a note.
pub const MAX_IMAGES: usize = 5;
/// How many of the images the user attached the model gets in a request: the newest ones; the
/// older ones are left out with a note.
pub const MAX_ATTACHED_IMAGES: usize = 20;
/// The largest image file taken from a tool, before it's decoded.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// The longest edge an image keeps, in pixels: bigger ones are scaled down to it, which is about
/// what models see anyway.
pub const MAX_EDGE: u32 = 1568;
const JPEG_QUALITY: u8 = 85;
/// How long uploading or downloading one image may take.
const TIMEOUT: Duration = Duration::from_secs(60);

/// An image as a stored message holds it, in a tool result's content: `{"type": "image",
/// "file_id": "...", "media_type": "image/png", "width": 800, "height": 600}`. The provider API's
/// image block has `data` instead of `file_id`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename = "image")]
pub struct StoredImage {
    /// In the system's file store.
    pub file_id: String,
    pub media_type: String,
    pub width: u32,
    pub height: u32,
}

/// A block of a tool result as the agent keeps it: the provider API's, or an image in the file
/// store.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Block {
    Image(StoredImage),
    Content(ContentBlock),
}

impl Block {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Content(ContentBlock::Text { text: text.into() })
    }
}

/// What stands for an image block in a text of the conversation (a compaction's, a transcript):
/// `[image: <file id>]`, or `[image]` for one without a file. `None` for other blocks.
pub fn placeholder(block: &Value) -> Option<String> {
    if block["type"] != "image" {
        return None;
    }
    Some(match block["file_id"].as_str() {
        Some(id) => format!("[image: {id}]"),
        None => "[image]".into(),
    })
}

/// An image ready for the model: what's stored and sent.
#[derive(Debug)]
pub struct Prepared {
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Checks a tool's image and makes it fit: scaled down so its long edge is at most [`MAX_EDGE`]
/// (keeping its aspect ratio, never up), and re-encoded as PNG or JPEG when that's smaller than
/// what it was. Says why when it isn't an image the model can take: not one of the types, over
/// [`MAX_BYTES`] (checked before decoding), or not readable.
pub fn prepare(mime_type: &str, data: &str) -> Result<Prepared, String> {
    if !IMAGE_TYPES.contains(&mime_type) {
        return Err(format!(
            "its type {mime_type:?} isn't PNG, JPEG, GIF or WebP"
        ));
    }
    let too_big = || format!("it's over {} MB", MAX_BYTES / 1024 / 1024);
    // Four characters of base64 for three bytes.
    if data.len() / 4 * 3 > MAX_BYTES + 2 {
        return Err(too_big());
    }
    let bytes = STANDARD
        .decode(data.trim())
        .map_err(|_| "its data isn't valid base64".to_owned())?;
    prepare_bytes(bytes)
}

/// [`prepare`] for an image's bytes, whatever type it said it was.
pub fn prepare_bytes(bytes: Vec<u8>) -> Result<Prepared, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("it's over {} MB", MAX_BYTES / 1024 / 1024));
    }
    // What the bytes are, whatever the tool said: the model refuses a mismatch.
    let (format, media_type) = match image::guess_format(&bytes) {
        Ok(ImageFormat::Png) => (ImageFormat::Png, "image/png"),
        Ok(ImageFormat::Jpeg) => (ImageFormat::Jpeg, "image/jpeg"),
        Ok(ImageFormat::Gif) => (ImageFormat::Gif, "image/gif"),
        Ok(ImageFormat::WebP) => (ImageFormat::WebP, "image/webp"),
        _ => return Err("it isn't a PNG, JPEG, GIF or WebP file".into()),
    };
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    // A small file may claim huge dimensions: decoding stops at the default memory limit.
    reader.limits(Limits::default());
    let image = reader
        .decode()
        .map_err(|err| format!("it couldn't be read: {err}"))?;
    let scaled = image.width().max(image.height()) > MAX_EDGE;
    let image = match scaled {
        true => image.resize(MAX_EDGE, MAX_EDGE, FilterType::CatmullRom),
        false => image,
    };
    // The original only when it's still the same picture.
    let mut best = (!scaled).then_some((media_type, bytes));
    for (media_type, encoded) in [("image/png", png(&image)), ("image/jpeg", jpeg(&image))] {
        let Some(encoded) = encoded else {
            continue;
        };
        if best
            .as_ref()
            .is_none_or(|(_, bytes)| encoded.len() < bytes.len())
        {
            best = Some((media_type, encoded));
        }
    }
    let (media_type, bytes) = best.ok_or("it couldn't be re-encoded")?;
    Ok(Prepared {
        media_type,
        bytes,
        width: image.width(),
        height: image.height(),
    })
}

fn png(image: &DynamicImage) -> Option<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// JPEG for an opaque image only: it has no transparency.
fn jpeg(image: &DynamicImage) -> Option<Vec<u8>> {
    if image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel[3] != u8::MAX) {
        return None;
    }
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&image.to_rgb8())
        .ok()?;
    Some(out)
}

/// Prepares a tool's image and uploads it to the file store. Says why when it can't.
pub async fn store(api: &SystemApi, mime_type: &str, data: &str) -> Result<StoredImage, String> {
    let (mime_type, data) = (mime_type.to_owned(), data.to_owned());
    let prepared = tokio::task::spawn_blocking(move || prepare(&mime_type, &data))
        .await
        .map_err(|err| format!("it couldn't be read: {err}"))??;
    let file_id = upload(api, &prepared).await?;
    Ok(StoredImage {
        file_id,
        media_type: prepared.media_type.to_owned(),
        width: prepared.width,
        height: prepared.height,
    })
}

/// Uploads to the system's `POST /api/files` as this package; the file's id.
async fn upload(api: &SystemApi, image: &Prepared) -> Result<String, String> {
    let (system, token) = api.system()?;
    let extension = image.media_type.trim_start_matches("image/");
    let mut url = Url::parse(&format!("{system}/api/files"))
        .map_err(|err| format!("invalid system URL: {err}"))?;
    url.query_pairs_mut()
        .append_pair("filename", &format!("tool-result.{extension}"));
    let response = api
        .http
        .post(url)
        .timeout(TIMEOUT)
        .bearer_auth(token)
        .header(CONTENT_TYPE, image.media_type)
        .body(image.bytes.clone())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|err| format!("it couldn't be stored: {err}"))?;
    #[derive(Deserialize)]
    struct Uploaded {
        id: String,
    }
    let file: Uploaded = response
        .json()
        .await
        .map_err(|err| format!("it couldn't be stored: {err}"))?;
    Ok(file.id)
}

/// Turns the stored images of messages into what the model gets, for the requests of one run: the
/// images from the file store, loaded once each, for a model with vision; text otherwise.
pub struct Loader<'a> {
    api: &'a SystemApi,
    vision: bool,
    /// Base64 data by file id, `None` for a file the store doesn't have.
    loaded: HashMap<String, Option<String>>,
    /// What attached images became, by file id: prepared once each.
    attached: HashMap<String, Value>,
    /// How many attached images, from the oldest, are left out (see [`Self::count_attached`]).
    skipped: usize,
}

impl<'a> Loader<'a> {
    pub fn new(api: &'a SystemApi, vision: bool) -> Self {
        Self {
            api,
            vision,
            loaded: HashMap::new(),
            attached: HashMap::new(),
            skipped: 0,
        }
    }

    /// Takes the number of images attached to the messages about to be resolved, oldest first:
    /// all but the newest [`MAX_ATTACHED_IMAGES`] are left out.
    pub fn count_attached(&mut self, images: usize) {
        self.skipped = images.saturating_sub(MAX_ATTACHED_IMAGES);
    }

    /// Replaces the stored images in a stored message's content, and in its tool results'.
    /// Image blocks of the provider API's shape (with `data`) stay as they are. An attached file
    /// becomes a line on it, followed by the image for a PNG, JPEG, GIF or WebP (see
    /// [`Self::attached_image`]).
    pub async fn resolve(&mut self, content: &mut Value) {
        if let Some(blocks) = content.as_array_mut()
            && blocks.iter().any(attachments::is_file)
        {
            let mut resolved = Vec::with_capacity(blocks.len());
            for block in blocks.drain(..) {
                let Some(line) = attachments::line(&block) else {
                    resolved.push(block);
                    continue;
                };
                resolved.push(json!({ "type": "text", "text": line }));
                if let Some(image) = self.attached_image(&block).await {
                    resolved.push(image);
                }
            }
            *blocks = resolved;
        }
        for block in content.as_array_mut().into_iter().flatten() {
            if block["type"] != "tool_result" {
                self.resolve_block(block).await;
                continue;
            }
            let inner = block.get_mut("content").and_then(Value::as_array_mut);
            for block in inner.into_iter().flatten() {
                self.resolve_block(block).await;
            }
        }
    }

    async fn resolve_block(&mut self, block: &mut Value) {
        if block["type"] != "image" || block.get("file_id").is_none() {
            return;
        }
        let note = |text: String| json!({ "type": "text", "text": text });
        let Ok(image) = serde_json::from_value::<StoredImage>(block.clone()) else {
            *block = note("[image: its stored reference couldn't be read]".into());
            return;
        };
        if !self.vision {
            *block = note(format!(
                "[image: {}, {}x{}; this model can't see images]",
                image.media_type, image.width, image.height
            ));
            return;
        }
        *block = match self.data(&image.file_id).await {
            Ok(Some(data)) => {
                json!({ "type": "image", "media_type": image.media_type, "data": data })
            }
            Ok(None) => note(format!(
                "[image: {}; its file is gone from the file store]",
                image.file_id
            )),
            Err(err) => note(format!(
                "[image: {}; it couldn't be loaded from the file store: {err}]",
                image.file_id
            )),
        };
    }

    /// What the model gets after an attached file's line when it's an image (by its content type):
    /// the image from the file store, made to fit as a tool's would be ([`prepare_bytes`]), or a
    /// note on why it can't have it. `None` for other files, and for a model that can't see images.
    async fn attached_image(&mut self, block: &Value) -> Option<Value> {
        if !self.vision || !attachments::is_image(block) {
            return None;
        }
        let id = block["file_id"].as_str().unwrap_or_default().to_owned();
        let note = |why: String| {
            json!({ "type": "text", "text": format!("[image of file {id}: {why}]") })
        };
        if self.skipped > 0 {
            self.skipped -= 1;
            return Some(note(format!(
                "not shown, as only the newest {MAX_ATTACHED_IMAGES} attached images are; \
                 files_view shows it"
            )));
        }
        if block["size"].as_u64().is_some_and(|size| size > MAX_BYTES as u64) {
            return Some(note(format!(
                "not shown, as it's over {} MB",
                MAX_BYTES / 1024 / 1024
            )));
        }
        if let Some(prepared) = self.attached.get(&id) {
            return Some(prepared.clone());
        }
        let image = {
            match download(self.api, &id).await {
                Ok(Some(bytes)) => {
                    match tokio::task::spawn_blocking(move || prepare_bytes(bytes)).await {
                        Ok(Ok(image)) => json!({
                            "type": "image",
                            "media_type": image.media_type,
                            "data": STANDARD.encode(&image.bytes),
                        }),
                        Ok(Err(why)) => note(format!("not shown, as {why}")),
                        Err(err) => note(format!("not shown, as it couldn't be read: {err}")),
                    }
                }
                Ok(None) => note("its file is gone from the file store".into()),
                Err(err) => note(format!("it couldn't be loaded from the file store: {err}")),
            }
        };
        self.attached.insert(id, image.clone());
        Some(image)
    }

    /// The file's bytes, base64-encoded; `None` when the store doesn't have it.
    async fn data(&mut self, id: &str) -> Result<Option<String>, String> {
        if let Some(data) = self.loaded.get(id) {
            return Ok(data.clone());
        }
        let data = download(self.api, id)
            .await?
            .map(|bytes| STANDARD.encode(bytes));
        self.loaded.insert(id.to_owned(), data.clone());
        Ok(data)
    }
}

/// What an agent's tool answers for a file that's a PNG, JPEG, GIF or WebP image (by its content):
/// a line on what it is (`<what>: PNG image, 800x600 pixels, 12.3 KB`), then the image, which
/// [`store`] scales down like any tool's. `None` for other files.
pub fn file_output(what: &str, bytes: &[u8]) -> Option<ToolOutput> {
    let info = image_info(bytes)?;
    let kind = info.mime_type.trim_start_matches("image/").to_ascii_uppercase();
    let text = format!(
        "{what}: {kind} image, {}x{} pixels, {}",
        info.width,
        info.height,
        size(bytes.len() as u64)
    );
    Some(ToolOutput {
        content: vec![
            Content::Text { text },
            Content::image(info.mime_type, STANDARD.encode(bytes)),
        ],
        is_error: false,
    })
}

/// A size in bytes, for people.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// A file's bytes from the system's `GET /api/files/<id>`, as this package; `None` when it isn't
/// there.
pub async fn download(api: &SystemApi, id: &str) -> Result<Option<Vec<u8>>, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Ok(None);
    }
    let (system, token) = api.system()?;
    let response = api
        .http
        .get(format!("{system}/api/files/{id}"))
        .timeout(TIMEOUT)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|err| err.to_string())?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response.error_for_status().map_err(|err| err.to_string())?;
    let bytes = response.bytes().await.map_err(|err| err.to_string())?;
    Ok(Some(bytes.to_vec()))
}

#[cfg(test)]
pub mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{
        Json, Router,
        body::Bytes,
        extract::{Path, State},
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::{get, post},
    };
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    use super::*;

    /// A system with only a file store, in memory: files by id, with their content type.
    pub type Store = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    pub async fn fake_system() -> (SystemApi, Store) {
        let store: Store = Arc::default();
        let app = Router::new()
            .route(
                "/api/files",
                post(
                    |State(store): State<Store>, headers: HeaderMap, body: Bytes| async move {
                        let mut store = store.lock().unwrap();
                        let id = format!("{:032x}", store.len() + 1);
                        let content_type = headers["content-type"].to_str().unwrap().to_owned();
                        store.push((content_type, body.to_vec()));
                        Json(json!({ "id": id }))
                    },
                ),
            )
            .route(
                "/api/files/{id}",
                get(
                    |State(store): State<Store>, Path(id): Path<String>| async move {
                        let store = store.lock().unwrap();
                        let index = usize::from_str_radix(&id, 16).unwrap_or(0);
                        match index.checked_sub(1).and_then(|index| store.get(index)) {
                            Some((_, bytes)) => bytes.clone().into_response(),
                            None => StatusCode::NOT_FOUND.into_response(),
                        }
                    },
                ),
            )
            .with_state(Arc::clone(&store));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (SystemApi::at(&url, "bxp_test"), store)
    }

    /// A PNG of that size, opaque or not, base64-encoded: a gradient, so it doesn't compress to
    /// nothing.
    pub fn png_data(width: u32, height: u32, opaque: bool) -> String {
        let image = RgbaImage::from_fn(width, height, |x, y| {
            let alpha = if opaque { 255 } else { (x % 256) as u8 };
            Rgba([
                (x % 256) as u8,
                (y % 256) as u8,
                ((x + y) % 256) as u8,
                alpha,
            ])
        });
        let mut out = Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        STANDARD.encode(out.into_inner())
    }

    fn decode(prepared: &Prepared) -> DynamicImage {
        image::load_from_memory(&prepared.bytes).unwrap()
    }

    #[test]
    fn scales_big_images_down_keeping_the_aspect_ratio() {
        let prepared = prepare("image/png", &png_data(4000, 1000, false)).unwrap();
        assert_eq!((prepared.width, prepared.height), (MAX_EDGE, MAX_EDGE / 4));
        let image = decode(&prepared);
        assert_eq!((image.width(), image.height()), (MAX_EDGE, MAX_EDGE / 4));
        // It has transparency, so it stays PNG.
        assert_eq!(prepared.media_type, "image/png");

        let tall = prepare("image/png", &png_data(500, 3136, true)).unwrap();
        assert_eq!((tall.width, tall.height), (250, MAX_EDGE));
    }

    #[test]
    fn never_scales_up_and_keeps_the_smallest_encoding() {
        let data = png_data(300, 200, true);
        let original = STANDARD.decode(&data).unwrap();
        let prepared = prepare("image/png", &data).unwrap();
        assert_eq!((prepared.width, prepared.height), (300, 200));
        assert!(prepared.bytes.len() <= original.len());
        // A noisy opaque gradient is smaller as JPEG.
        assert_eq!(prepared.media_type, "image/jpeg");

        // A tiny one stays as it was: nothing beats it.
        let tiny = RgbImage::from_pixel(1, 1, Rgb([255, 0, 0]));
        let mut out = Cursor::new(Vec::new());
        tiny.write_to(&mut out, ImageFormat::Png).unwrap();
        let bytes = out.into_inner();
        let prepared = prepare("image/png", &STANDARD.encode(&bytes)).unwrap();
        assert_eq!(prepared.media_type, "image/png");
        assert!(prepared.bytes.len() <= bytes.len());
    }

    #[test]
    fn takes_the_type_from_the_bytes() {
        // Said to be JPEG, but it's a PNG.
        let prepared = prepare("image/jpeg", &png_data(2, 2, false)).unwrap();
        assert_eq!(prepared.media_type, "image/png");
    }

    #[test]
    fn refuses_what_isnt_an_image_it_takes() {
        let err = |mime: &str, data: &str| prepare(mime, data).unwrap_err();
        assert!(err("image/svg+xml", "PHN2Zz4=").contains("isn't PNG"));
        assert!(err("image/png", "not base64!").contains("base64"));
        assert!(err("image/png", "").contains("isn't a PNG"));
        assert!(err("image/png", &STANDARD.encode("hello, world")).contains("isn't a PNG"));
        let huge = "A".repeat(MAX_BYTES / 3 * 4 + 8);
        assert!(err("image/png", &huge).contains("over 10 MB"));
        // A PNG cut short.
        let png = STANDARD.decode(png_data(64, 64, true)).unwrap();
        assert!(
            err("image/png", &STANDARD.encode(&png[..png.len() / 2])).contains("couldn't be read")
        );
    }

    #[tokio::test]
    async fn stores_images_and_loads_them_back() {
        let (api, store) = fake_system().await;
        let image = store_image(&api, &png_data(40, 30, false)).await;
        assert_eq!(image.media_type, "image/png");
        assert_eq!((image.width, image.height), (40, 30));
        assert_eq!(store.lock().unwrap()[0].0, "image/png");
        let stored = serde_json::to_value(&image).unwrap();
        assert_eq!(stored["type"], "image");
        assert!(stored.get("data").is_none());
        assert_eq!(
            serde_json::from_value::<StoredImage>(stored.clone()).unwrap(),
            image
        );

        let gone = json!({"type": "image", "file_id": "ffff", "media_type": "image/png", "width": 1, "height": 1});
        let given = json!({"type": "image", "media_type": "image/gif", "data": "R0lG"});
        let content = json!([
            {"type": "tool_result", "tool_use_id": "t", "content": [
                {"type": "text", "text": "shot"}, stored.clone(), gone.clone(),
            ]},
            stored.clone(),
            given.clone(),
        ]);

        let mut seen = content.clone();
        Loader::new(&api, true).resolve(&mut seen).await;
        let data = STANDARD.encode(&store.lock().unwrap()[0].1);
        let image_block = json!({"type": "image", "media_type": "image/png", "data": data});
        assert_eq!(seen[0]["content"][0]["text"], "shot");
        assert_eq!(seen[0]["content"][1], image_block);
        assert_eq!(
            seen[0]["content"][2]["text"],
            "[image: ffff; its file is gone from the file store]"
        );
        assert_eq!(seen[1], image_block);
        assert_eq!(seen[2], given);
        // It reads as the provider API's.
        let blocks: Vec<ContentBlock> = serde_json::from_value(seen).unwrap();
        assert!(
            matches!(&blocks[1], ContentBlock::Image { media_type, .. } if media_type == "image/png")
        );

        let mut blind = content.clone();
        Loader::new(&api, false).resolve(&mut blind).await;
        assert_eq!(
            blind[0]["content"][1],
            json!({"type": "text", "text": "[image: image/png, 40x30; this model can't see images]"})
        );
        assert_eq!(blind[2], given);
    }

    async fn store_image(api: &SystemApi, data: &str) -> StoredImage {
        store(api, "image/png", data).await.unwrap()
    }
}
