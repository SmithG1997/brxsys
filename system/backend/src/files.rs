//! The system file store: any authenticated caller (a user, an API token, a package, a package
//! page) uploads a file with `POST /api/files?filename=<name>` and gets an id; anyone
//! authenticated downloads it from `/api/files/<id>`. Mostly for images that agents show users.
//! The bytes are in `$DATA_DIR/files/<id>`, the metadata in the `files` table. Files are kept
//! forever: there's no delete and no list.

use std::{
    io,
    path::{Path as FsPath, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{
            CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_SECURITY_POLICY,
            CONTENT_TYPE, VARY, X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use sea_query::{Expr, ExprTrait, Iden, Query as Sql};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

use crate::{
    auth::{AuthState, Caller, Jwt},
    db::{BuildSqlite, utc},
    error::ApiError,
};

/// The largest file the store takes.
pub const MAX_SIZE: u64 = 25 * 1024 * 1024;
const MAX_FILENAME_LEN: usize = 255;
const MAX_CONTENT_TYPE_LEN: usize = 255;
/// Random bytes in an id; hex-encoded, an id is twice as long.
const ID_BYTES: usize = 16;
/// Uploads in progress are written to temp files with this prefix in the files dir, and renamed
/// to their id when complete.
const TEMP_PREFIX: &str = ".upload-";
/// An upload whose client sends nothing for this long is dropped, with its temp file.
const IDLE_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });
/// Shown inline; anything else (SVG, HTML, ...) is a download, so it can't run on our origin.
const INLINE_TYPES: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
];

/// The file store's router state.
#[derive(Clone)]
pub struct Files {
    db: SqlitePool,
    jwt: Arc<Jwt>,
    dir: PathBuf,
}

impl Files {
    /// The store in `<data_dir>/files`, created if missing. Temp files of uploads interrupted by a
    /// restart are removed.
    pub async fn new(db: SqlitePool, jwt: Arc<Jwt>, data_dir: &FsPath) -> io::Result<Self> {
        let dir = data_dir.join("files");
        tokio::fs::create_dir_all(&dir).await?;
        let mut entries = tokio::fs::read_dir(&dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            if !entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
                continue;
            }
            if let Err(err) = tokio::fs::remove_file(entry.path()).await {
                tracing::warn!(%err, path = %entry.path().display(), "couldn't remove an old upload");
            }
        }
        Ok(Self { db, jwt, dir })
    }
}

impl AuthState for Files {
    fn db(&self) -> &SqlitePool {
        &self.db
    }

    fn jwt(&self) -> &Jwt {
        &self.jwt
    }
}

pub fn router() -> Router<Files> {
    Router::new()
        // The body is read as a stream with its own limit, so axum's default limit doesn't apply.
        .route("/", post(upload))
        .route("/{id}", get(download))
        .route("/{id}/meta", get(meta))
}

#[derive(Iden)]
enum FilesTable {
    #[iden = "files"]
    Table,
    Id,
    Filename,
    ContentType,
    Size,
    CreatedAt,
    CreatedByUser,
    CreatedByPackage,
}

#[derive(FromRow)]
struct FileRow {
    id: String,
    filename: String,
    content_type: String,
    size: i64,
    created_at: String,
}

/// A file's metadata, as the upload answers it and `/meta` shows it.
#[derive(Debug, Serialize)]
struct FileView {
    id: String,
    filename: String,
    content_type: String,
    size: i64,
    created_at: String,
    /// Where to download it, relative to the system's origin.
    url: String,
}

impl From<FileRow> for FileView {
    fn from(row: FileRow) -> Self {
        Self {
            url: format!("/api/files/{}", row.id),
            id: row.id,
            filename: row.filename,
            content_type: row.content_type,
            size: row.size,
            created_at: utc(&row.created_at),
        }
    }
}

#[derive(Deserialize)]
struct UploadQuery {
    filename: Option<String>,
}

/// Takes the raw bytes as the body, like kanban attachments.
async fn upload(
    caller: Caller,
    State(files): State<Files>,
    query: Result<Query<UploadQuery>, QueryRejection>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<FileView>), ApiError> {
    // e.g. `filename` twice: a JSON error like the others, not axum's plain-text one.
    let Query(query) = query.map_err(|err| ApiError::BadRequest(err.body_text()))?;
    let filename = clean_filename(query.filename.as_deref().unwrap_or_default())?;
    let content_type = content_type(&headers, &filename)?;
    // Refused early when the client says it's too large; the stream is counted anyway.
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|size| size > MAX_SIZE) {
        return Err(too_large());
    }

    // Dropping the temp file removes it, so an upload that fails anywhere before the rename
    // leaves nothing behind.
    let temp = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempfile_in(&files.dir)?;
    let mut file = tokio::fs::File::from_std(temp.reopen()?);
    let mut size: u64 = 0;
    let mut stream = body.into_data_stream();
    loop {
        let next = tokio::time::timeout(IDLE_TIMEOUT, stream.next())
            .await
            .map_err(|_| ApiError::BadRequest("upload stalled".into()))?;
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(|err| ApiError::BadRequest(format!("upload failed: {err}")))?;
        size += chunk.len() as u64;
        if size > MAX_SIZE {
            return Err(too_large());
        }
        file.write_all(&chunk).await?;
    }
    file.sync_all().await?;
    drop(file);

    let row = FileRow {
        id: generate_id(),
        filename,
        content_type,
        size: size as i64,
        created_at: String::new(),
    };
    let user = caller.user().map(|user| user.username.clone());
    let package = caller.package().map(str::to_owned);
    // In a task of its own, so a client that goes away can't stop it between the rename and the
    // insert, which would leave bytes without a row.
    let row = tokio::spawn(store(files, temp, row, user, package))
        .await
        .map_err(ApiError::internal)??;
    tracing::info!(
        id = row.id,
        filename = row.filename,
        content_type = row.content_type,
        size,
        by = %caller,
        "stored a file"
    );
    Ok((StatusCode::CREATED, Json(row.into())))
}

/// Moves the complete upload to its id and records it; `created_at` comes from the database.
async fn store(
    files: Files,
    temp: NamedTempFile,
    mut row: FileRow,
    user: Option<String>,
    package: Option<String>,
) -> Result<FileRow, ApiError> {
    let path = files.dir.join(&row.id);
    tokio::task::spawn_blocking(move || temp.persist_noclobber(path))
        .await
        .map_err(ApiError::internal)?
        .map_err(|err| ApiError::internal(err.error))?;

    let (sql, values) = Sql::insert()
        .into_table(FilesTable::Table)
        .columns([
            FilesTable::Id,
            FilesTable::Filename,
            FilesTable::ContentType,
            FilesTable::Size,
            FilesTable::CreatedByUser,
            FilesTable::CreatedByPackage,
        ])
        .values_panic([
            row.id.as_str().into(),
            row.filename.as_str().into(),
            row.content_type.as_str().into(),
            row.size.into(),
            user.into(),
            package.into(),
        ])
        .returning_col(FilesTable::CreatedAt)
        .build_sqlite();
    match sqlx::query_scalar_with::<_, String, _>(sql, values)
        .fetch_one(&files.db)
        .await
    {
        Ok(created_at) => {
            row.created_at = created_at;
            Ok(row)
        }
        Err(err) => {
            // Without its row the file could never be found again.
            let _ = tokio::fs::remove_file(files.dir.join(&row.id)).await;
            Err(err.into())
        }
    }
}

async fn meta(
    _caller: Caller,
    State(files): State<Files>,
    Path(id): Path<String>,
) -> Result<Json<FileView>, ApiError> {
    let row = find_valid(&files.db, &id).await?;
    Ok(Json(row.into()))
}

async fn download(
    _caller: Caller,
    State(files): State<Files>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let row = find_valid(&files.db, &id).await?;
    let file = match tokio::fs::File::open(files.dir.join(&row.id)).await {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            tracing::warn!(id = row.id, "a file's bytes are missing");
            return Err(ApiError::NotFound);
        }
        Err(err) => return Err(err.into()),
    };
    let size = file.metadata().await?.len();

    let disposition = if is_inline(&row.content_type) {
        "inline".to_owned()
    } else {
        attachment_disposition(&row.filename)
    };
    let content_type = HeaderValue::from_str(&row.content_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    let headers = [
        (CONTENT_TYPE, content_type),
        (CONTENT_LENGTH, HeaderValue::from(size)),
        (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        (
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        ),
        (
            CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=31536000, immutable"),
        ),
        // The cache is keyed on the URL alone otherwise: a browser would answer a later request
        // without a token (a tab, an <img>, after signing out) from it.
        (VARY, HeaderValue::from_static("Authorization")),
        (
            CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposition).map_err(ApiError::internal)?,
        ),
    ];
    Ok((headers, Body::from_stream(ReaderStream::new(file))).into_response())
}

/// The file's row; a malformed id is just not found, and never reaches the disk.
async fn find_valid(db: &SqlitePool, id: &str) -> Result<FileRow, ApiError> {
    if !is_valid_id(id) {
        return Err(ApiError::NotFound);
    }
    find(db, id).await?.ok_or(ApiError::NotFound)
}

async fn find(db: &SqlitePool, id: &str) -> Result<Option<FileRow>, sqlx::Error> {
    let (sql, values) = Sql::select()
        .columns([
            FilesTable::Id,
            FilesTable::Filename,
            FilesTable::ContentType,
            FilesTable::Size,
            FilesTable::CreatedAt,
        ])
        .from(FilesTable::Table)
        .and_where(Expr::col(FilesTable::Id).eq(id))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

fn too_large() -> ApiError {
    ApiError::TooLarge(format!(
        "files can be at most {} MB",
        MAX_SIZE / 1024 / 1024
    ))
}

/// 128 random bits as 32 lowercase hex characters.
fn generate_id() -> String {
    let mut bytes = [0u8; ID_BYTES];
    getrandom::fill(&mut bytes).expect("failed to read OS randomness");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_valid_id(id: &str) -> bool {
    id.len() == ID_BYTES * 2
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The name's last path segment, without control characters, invisible ones (bidi controls,
/// which can make `evil\u{202e}gnp.exe` look like `evilexe.png`, zero-width and tag characters)
/// and surrounding whitespace.
fn clean_filename(name: &str) -> Result<String, ApiError> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base.chars().filter(|&c| !is_invisible(c)).collect();
    let clean = clean.trim();
    if clean.is_empty() || clean == "." || clean == ".." {
        return Err(ApiError::BadRequest("filename is required".into()));
    }
    if clean.chars().count() > MAX_FILENAME_LEN {
        return Err(ApiError::BadRequest(format!(
            "filename can be at most {MAX_FILENAME_LEN} characters"
        )));
    }
    Ok(clean.to_owned())
}

fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// The `Content-Type` header, or a guess from the filename when it's missing or just says
/// "bytes" (`application/octet-stream`). `application/x-www-form-urlencoded` is a guess too:
/// it's what `curl --data-binary` sends without `-H 'Content-Type: ...'`, never a raw file.
fn content_type(headers: &HeaderMap, filename: &str) -> Result<String, ApiError> {
    let given = match headers.get(CONTENT_TYPE) {
        Some(value) => value
            .to_str()
            .map_err(|_| ApiError::BadRequest("invalid Content-Type".into()))?
            .trim(),
        None => "",
    };
    if given.len() > MAX_CONTENT_TYPE_LEN {
        return Err(ApiError::BadRequest("Content-Type is too long".into()));
    }
    if given.is_empty()
        || matches!(
            essence(given).as_str(),
            "application/octet-stream" | "application/x-www-form-urlencoded"
        )
    {
        return Ok(guess_content_type(filename).to_owned());
    }
    Ok(given.to_owned())
}

/// The media type without its parameters, lowercase: `Image/PNG; x=y` → `image/png`.
fn essence(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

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
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

fn is_inline(content_type: &str) -> bool {
    INLINE_TYPES.contains(&essence(content_type).as_str())
}

/// `attachment` with the name twice: an ASCII fallback in `filename` and the UTF-8 name in
/// `filename*` (RFC 6266), so no name can break out of the header.
fn attachment_disposition(filename: &str) -> String {
    let fallback: String = filename
        .chars()
        .map(|c| match c {
            // `%` too: some clients percent-decode the fallback.
            ' '..='~' if !matches!(c, '"' | '\\' | '%') => c,
            _ => '_',
        })
        .collect();
    let encoded: String = filename
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => (byte as char).to_string(),
            b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use axum::http::{Request, header::AUTHORIZATION};
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::{auth::package_tokens, db, users};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really an image";

    struct Setup {
        app: Router,
        db: SqlitePool,
        dir: PathBuf,
        user: String,
        package: String,
        scoped: String,
        _temp: tempfile::TempDir,
    }

    async fn setup() -> Setup {
        let temp = tempfile::tempdir().unwrap();
        let pool = db::connect(&temp.path().join("db.sqlite")).await.unwrap();
        db::migrate(&pool).await.unwrap();
        users::upsert(&pool, "alice", "hash").await.unwrap();
        let alice = users::find_by_username(&pool, "alice")
            .await
            .unwrap()
            .unwrap();
        let jwt = Arc::new(Jwt::new(b"test secret"));
        let user = jwt.issue(&alice).unwrap();
        let scoped = jwt.issue_scoped(alice.id, "alice", "agent").unwrap();
        let package = package_tokens::issue(&pool, "demo").await.unwrap();
        // A leftover of an interrupted upload, removed at start.
        tokio::fs::create_dir_all(temp.path().join("files"))
            .await
            .unwrap();
        tokio::fs::write(temp.path().join("files/.upload-old"), b"x")
            .await
            .unwrap();
        let files = Files::new(pool.clone(), jwt, temp.path()).await.unwrap();
        Setup {
            app: Router::new().nest("/api/files", router().with_state(files)),
            db: pool,
            dir: temp.path().join("files"),
            user,
            package,
            scoped,
            _temp: temp,
        }
    }

    async fn send(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, headers, body.to_vec())
    }

    async fn upload_as(
        app: &Router,
        token: Option<&str>,
        filename: &str,
        content_type: Option<&str>,
        body: impl Into<Body>,
    ) -> (StatusCode, Value) {
        let mut request = Request::post(format!("/api/files?filename={filename}"));
        if let Some(token) = token {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(content_type) = content_type {
            request = request.header(CONTENT_TYPE, content_type);
        }
        let (status, _, body) = send(app, request.body(body.into()).unwrap()).await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn get_as(
        app: &Router,
        token: Option<&str>,
        path: &str,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::get(path);
        if let Some(token) = token {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        send(app, request.body(Body::empty()).unwrap()).await
    }

    /// The names in the files dir.
    fn stored(dir: &FsPath) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[tokio::test]
    async fn uploads_and_downloads_as_user_and_package() {
        let s = setup().await;
        assert!(stored(&s.dir).is_empty(), "leftover temp file removed");

        let (status, file) =
            upload_as(&s.app, Some(&s.package), "shot.png", Some("image/png"), PNG).await;
        assert_eq!(status, StatusCode::CREATED);
        let id = file["id"].as_str().unwrap().to_owned();
        assert!(is_valid_id(&id), "{id}");
        assert_eq!(file["filename"], "shot.png");
        assert_eq!(file["content_type"], "image/png");
        assert_eq!(file["size"], PNG.len());
        assert_eq!(file["url"], format!("/api/files/{id}"));
        assert!(file["created_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(stored(&s.dir), [id]);

        // Any authenticated caller can download it: the user, the package, a package page.
        for token in [&s.user, &s.package, &s.scoped] {
            let (status, headers, body) =
                get_as(&s.app, Some(token), file["url"].as_str().unwrap()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, PNG);
            assert_eq!(headers[CONTENT_TYPE], "image/png");
            assert_eq!(headers[CONTENT_LENGTH], PNG.len().to_string().as_str());
        }

        // The user uploads too; its meta is the same JSON as the upload's answer.
        let (status, file) = upload_as(
            &s.app,
            Some(&s.user),
            "notes.txt",
            Some("text/plain"),
            "hello",
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let (status, _, body) = get_as(
            &s.app,
            Some(&s.package),
            &format!("{}/meta", file["url"].as_str().unwrap()),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), file);
        let (status, file) =
            upload_as(&s.app, Some(&s.scoped), "page.png", Some("image/png"), PNG).await;
        assert_eq!(status, StatusCode::CREATED, "{file}");
        assert_eq!(stored(&s.dir).len(), 3);
    }

    #[tokio::test]
    async fn anonymous_callers_are_refused() {
        let s = setup().await;
        let (status, _) = upload_as(&s.app, None, "shot.png", Some("image/png"), PNG).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = upload_as(
            &s.app,
            Some("bxu_invalid"),
            "shot.png",
            Some("image/png"),
            PNG,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(stored(&s.dir).is_empty());

        let (_, file) = upload_as(&s.app, Some(&s.user), "shot.png", Some("image/png"), PNG).await;
        let url = file["url"].as_str().unwrap();
        assert_eq!(get_as(&s.app, None, url).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            get_as(&s.app, None, &format!("{url}/meta")).await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn refuses_files_over_the_limit_and_keeps_nothing() {
        let s = setup().await;
        let big = vec![0u8; MAX_SIZE as usize + 1];
        // Refused on its Content-Length, before reading.
        let request = Request::post("/api/files?filename=big.bin")
            .header(AUTHORIZATION, format!("Bearer {}", s.user))
            .header(CONTENT_LENGTH, (MAX_SIZE + 1).to_string())
            .body(Body::from("small"))
            .unwrap();
        assert_eq!(send(&s.app, request).await.0, StatusCode::PAYLOAD_TOO_LARGE);
        let (status, body) = upload_as(&s.app, Some(&s.user), "big.bin", None, big.clone()).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
        // Streamed without one, refused once the bytes are counted.
        let chunks = big
            .chunks(1024 * 1024)
            .map(|chunk| Ok::<_, io::Error>(bytes::Bytes::copy_from_slice(chunk)))
            .collect::<Vec<_>>();
        let (status, _) = upload_as(
            &s.app,
            Some(&s.user),
            "big.bin",
            None,
            Body::from_stream(futures_util::stream::iter(chunks)),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert!(stored(&s.dir).is_empty(), "{:?}", stored(&s.dir));

        // Exactly the limit is fine.
        let (status, file) = upload_as(
            &s.app,
            Some(&s.user),
            "max.bin",
            None,
            vec![1u8; MAX_SIZE as usize],
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(file["size"], MAX_SIZE);
    }

    #[tokio::test]
    async fn unknown_and_malformed_ids_are_not_found() {
        let s = setup().await;
        let unknown = "0123456789abcdef0123456789abcdef";
        for path in [
            format!("/api/files/{unknown}"),
            format!("/api/files/{unknown}/meta"),
            "/api/files/0123456789ABCDEF0123456789ABCDEF".into(),
            "/api/files/123".into(),
            "/api/files/..%2F..%2Fdb.sqlite".into(),
            "/api/files/..%2Ffiles%2F.upload-x/meta".into(),
        ] {
            assert_eq!(
                get_as(&s.app, Some(&s.user), &path).await.0,
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn only_safe_images_are_inline() {
        let s = setup().await;
        for (name, content_type, inline) in [
            ("a.png", "image/png", true),
            ("a.jpg", "image/jpeg", true),
            ("a.gif", "image/gif", true),
            ("a.webp", "image/webp", true),
            ("a.avif", "image/avif", true),
            ("a.svg", "image/svg+xml", false),
            ("a.html", "text/html", false),
            ("a.png", "text/html; charset=utf-8", false),
        ] {
            let (_, file) = upload_as(&s.app, Some(&s.user), name, Some(content_type), PNG).await;
            let (status, headers, _) =
                get_as(&s.app, Some(&s.user), file["url"].as_str().unwrap()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(headers[CONTENT_TYPE], content_type);
            assert_eq!(headers[X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(
                headers[CONTENT_SECURITY_POLICY],
                "default-src 'none'; sandbox"
            );
            assert_eq!(
                headers[CACHE_CONTROL],
                "private, max-age=31536000, immutable"
            );
            assert_eq!(headers[VARY], "Authorization");
            let disposition = headers[CONTENT_DISPOSITION].to_str().unwrap();
            if inline {
                assert_eq!(disposition, "inline", "{content_type}");
            } else {
                assert_eq!(
                    disposition,
                    format!("attachment; filename=\"{name}\"; filename*=UTF-8''{name}"),
                    "{content_type}"
                );
            }
        }
    }

    #[tokio::test]
    async fn guesses_the_content_type_from_the_extension() {
        let s = setup().await;
        for (name, given, expected) in [
            ("shot.PNG", None, "image/png"),
            ("shot.jpeg", Some("application/octet-stream"), "image/jpeg"),
            ("logo.svg", None, "image/svg+xml"),
            ("data.json", Some(""), "application/json"),
            ("noext", None, "application/octet-stream"),
            ("x.unknown", None, "application/octet-stream"),
            ("x.png", Some("image/gif"), "image/gif"),
            // curl --data-binary without -H 'Content-Type: ...'.
            (
                "shot.png",
                Some("application/x-www-form-urlencoded"),
                "image/png",
            ),
        ] {
            let (status, file) = upload_as(&s.app, Some(&s.user), name, given, "x").await;
            assert_eq!(status, StatusCode::CREATED, "{name}");
            assert_eq!(file["content_type"], expected, "{name}");
        }
    }

    #[tokio::test]
    async fn needs_a_filename_and_keeps_only_its_basename() {
        let s = setup().await;
        for query in ["", "%20%20", "dir/", ".."] {
            let (status, _) = upload_as(&s.app, Some(&s.user), query, None, "x").await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query:?}");
        }
        let request = Request::post("/api/files")
            .header(AUTHORIZATION, format!("Bearer {}", s.user))
            .body(Body::from("x"))
            .unwrap();
        assert_eq!(send(&s.app, request).await.0, StatusCode::BAD_REQUEST);

        let (_, file) = upload_as(
            &s.app,
            Some(&s.user),
            "..%2F..%2Fetc%2F%20pass%0Awd%20",
            None,
            "x",
        )
        .await;
        assert_eq!(file["filename"], "passwd");
        let (_, file) = upload_as(
            &s.app,
            Some(&s.user),
            "C:%5Cdir%5Cr%C3%A9sum%C3%A9%20%221%22.txt",
            None,
            "x",
        )
        .await;
        assert_eq!(file["filename"], "résumé \"1\".txt");
        let (_, headers, _) = get_as(&s.app, Some(&s.user), file["url"].as_str().unwrap()).await;
        assert_eq!(
            headers[CONTENT_DISPOSITION],
            "attachment; filename=\"r_sum_ _1_.txt\"; filename*=UTF-8''r%C3%A9sum%C3%A9%20%221%22.txt"
        );
        assert_eq!(stored(&s.dir).len(), 2);

        // Twice is a JSON error too.
        let (status, body) =
            upload_as(&s.app, Some(&s.user), "a.png&filename=b.png", None, "x").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].is_string(), "{body}");
    }

    #[tokio::test]
    async fn a_stalled_upload_is_dropped() {
        let s = setup().await;
        let (status, body) = upload_as(
            &s.app,
            Some(&s.user),
            "slow.bin",
            None,
            Body::from_stream(futures_util::stream::pending::<
                Result<bytes::Bytes, io::Error>,
            >()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(stored(&s.dir).is_empty(), "{:?}", stored(&s.dir));
    }

    #[tokio::test]
    async fn an_interrupted_upload_leaves_nothing() {
        let s = setup().await;
        let chunks: Vec<Result<bytes::Bytes, io::Error>> = vec![
            Ok(bytes::Bytes::from_static(b"first part")),
            Err(io::Error::new(io::ErrorKind::ConnectionReset, "gone")),
        ];
        let (status, _) = upload_as(
            &s.app,
            Some(&s.user),
            "cut.bin",
            None,
            Body::from_stream(futures_util::stream::iter(chunks)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(stored(&s.dir).is_empty(), "{:?}", stored(&s.dir));
    }

    #[tokio::test]
    async fn records_who_uploaded() {
        let s = setup().await;
        let mut ids = Vec::new();
        for token in [&s.user, &s.package, &s.scoped] {
            let (_, file) = upload_as(&s.app, Some(token), "a.png", None, PNG).await;
            ids.push(file["id"].as_str().unwrap().to_owned());
        }
        let mut uploaders = Vec::new();
        for id in &ids {
            let row: (Option<String>, Option<String>) = sqlx::query_as(
                "SELECT created_by_user, created_by_package FROM files WHERE id = ?",
            )
            .bind(id)
            .fetch_one(&s.db)
            .await
            .unwrap();
            uploaders.push(row);
        }
        let named = |user: Option<&str>, package: Option<&str>| {
            (user.map(str::to_owned), package.map(str::to_owned))
        };
        assert_eq!(
            uploaders,
            [
                named(Some("alice"), None),
                named(None, Some("demo")),
                named(Some("alice"), Some("agent")),
            ]
        );
    }

    #[tokio::test]
    async fn a_file_without_its_bytes_is_not_found() {
        let s = setup().await;
        let (_, file) = upload_as(&s.app, Some(&s.user), "a.png", None, PNG).await;
        let id = file["id"].as_str().unwrap();
        std::fs::remove_file(s.dir.join(id)).unwrap();
        let (status, _, _) = get_as(&s.app, Some(&s.user), file["url"].as_str().unwrap()).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[test]
    fn filenames_lose_bidi_controls_and_fallbacks_percent_signs() {
        assert_eq!(
            clean_filename("evil\u{202e}gnp.exe").unwrap(),
            "evilgnp.exe"
        );
        assert_eq!(
            clean_filename("a\u{200b}b\u{feff}\u{2028}\u{e0041}.png").unwrap(),
            "ab.png"
        );
        for invisible in [
            "\u{200b}",
            "\u{200e}\u{200f}",
            "\u{61c}\u{feff}",
            "\u{e0041}",
        ] {
            assert!(clean_filename(invisible).is_err(), "{invisible:?}");
        }
        assert_eq!(
            attachment_disposition("100% done.txt"),
            "attachment; filename=\"100_ done.txt\"; filename*=UTF-8''100%25%20done.txt"
        );
    }
}
