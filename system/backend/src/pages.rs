//! Pages: URLs inside a package that the shell shows. The shell can open any URL of a package, so
//! these are the ones it lists. Packages register their own pages, idempotently, so they can do it
//! every time they start. Two kinds:
//! - `page`: listed in the shell, and can be pinned to its top bar. Identified by its package and
//!   path: registering it again only updates its title.
//! - `settings`: a section of the package's settings page, next to the system's own. Identified by
//!   its package and name, which is its route there: registering it again updates its path and
//!   title.

use axum::{
    Json, Router,
    extract::{Path, Query as UrlQuery, State},
    http::StatusCode,
    routing::{get, patch},
};
use sea_query::{Expr, ExprTrait, Iden, OnConflict, Order, Query};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};

use crate::{
    AppState,
    auth::Caller,
    db::{BuildSqlite, utc},
    error::ApiError,
    packages::is_valid_name,
};

const MAX_TITLE_LEN: usize = 64;
const MAX_PATH_LEN: usize = 1024;
const MAX_NAME_LEN: usize = 64;

/// The system's own sections of a package's settings, which share the routes with settings pages.
const RESERVED_NAMES: &[&str] = &["general", "snapshots"];

#[derive(Iden)]
enum Pages {
    Table,
    Id,
    Package,
    Kind,
    Name,
    Path,
    Title,
    PinnedAt,
    CreatedAt,
    UpdatedAt,
}

const COLUMNS: [Pages; 9] = [
    Pages::Id,
    Pages::Package,
    Pages::Kind,
    Pages::Name,
    Pages::Path,
    Pages::Title,
    Pages::PinnedAt,
    Pages::CreatedAt,
    Pages::UpdatedAt,
];

#[derive(Deserialize, Clone, Copy, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    Page,
    Settings,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Settings => "settings",
        }
    }
}

#[derive(FromRow)]
struct PageRow {
    id: i64,
    package: String,
    kind: String,
    name: Option<String>,
    path: String,
    title: String,
    pinned_at: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
struct PageView {
    id: i64,
    package: String,
    /// `page` or `settings`.
    kind: String,
    /// Settings pages' route in the package's settings.
    name: Option<String>,
    path: String,
    title: String,
    /// Where the browser opens it, through the proxy.
    url: String,
    pinned: bool,
    pinned_at: Option<String>,
    created_at: String,
    updated_at: String,
}

impl From<PageRow> for PageView {
    fn from(row: PageRow) -> Self {
        Self {
            url: format!("/pkg/{}{}", row.package, row.path),
            pinned: row.pinned_at.is_some(),
            pinned_at: row.pinned_at.as_deref().map(utc),
            created_at: utc(&row.created_at),
            updated_at: utc(&row.updated_at),
            id: row.id,
            package: row.package,
            kind: row.kind,
            name: row.name,
            path: row.path,
            title: row.title,
        }
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).put(register))
        .route("/{id}", patch(update).delete(remove))
}

#[derive(Deserialize)]
struct ListQuery {
    kind: Option<Kind>,
    package: Option<String>,
}

/// Every page, or those of one kind or package; pinned ones first, in the order they were pinned,
/// then by title.
async fn list(
    _caller: Caller,
    State(state): State<AppState>,
    UrlQuery(query): UrlQuery<ListQuery>,
) -> Result<Json<Vec<PageView>>, ApiError> {
    let mut select = Query::select();
    select.columns(COLUMNS).from(Pages::Table);
    if let Some(kind) = query.kind {
        select.and_where(Expr::col(Pages::Kind).eq(kind.as_str()));
    }
    if let Some(package) = &query.package {
        select.and_where(Expr::col(Pages::Package).eq(package.as_str()));
    }
    let (sql, values) = select
        .order_by_expr(Expr::col(Pages::PinnedAt).is_null(), Order::Asc)
        .order_by(Pages::PinnedAt, Order::Asc)
        .order_by(Pages::Title, Order::Asc)
        .order_by(Pages::Id, Order::Asc)
        .build_sqlite();
    let rows: Vec<PageRow> = sqlx::query_as_with(sql, values)
        .fetch_all(&state.db)
        .await?;
    Ok(Json(rows.into_iter().map(PageView::from).collect()))
}

#[derive(Deserialize)]
struct RegisterRequest {
    /// Defaults to the calling package. Users (and dev apps calling with a user token) name it.
    package: Option<String>,
    #[serde(default)]
    kind: Kind,
    /// Settings pages only.
    name: Option<String>,
    path: String,
    title: String,
}

/// Adds the page, or updates the package's page at this path, or its settings page of this name.
/// Its pin is kept.
async fn register(
    caller: Caller,
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> Result<Json<PageView>, ApiError> {
    let Some(package) = req.package.or_else(|| caller.package().map(str::to_owned)) else {
        return Err(ApiError::BadRequest("package is required".into()));
    };
    if !is_valid_name(&package) {
        return Err(ApiError::BadRequest(format!(
            "invalid package name {package:?}"
        )));
    }
    validate_path(&req.path).map_err(ApiError::BadRequest)?;
    match (req.kind, &req.name) {
        (Kind::Page, None) => {}
        (Kind::Page, Some(_)) => {
            return Err(ApiError::BadRequest(
                "only settings pages take a name".into(),
            ));
        }
        (Kind::Settings, None) => {
            return Err(ApiError::BadRequest("settings pages need a name".into()));
        }
        (Kind::Settings, Some(name)) => {
            validate_name(name).map_err(ApiError::BadRequest)?;
            // The rest of the settings route is appended to the path.
            if req.path.contains(['?', '#']) {
                return Err(ApiError::BadRequest(
                    "a settings page's path can't have a query or a fragment".into(),
                ));
            }
        }
    }
    let title = req.title.trim();
    if title.is_empty() || title.chars().count() > MAX_TITLE_LEN {
        return Err(ApiError::BadRequest(format!(
            "the title must be 1-{MAX_TITLE_LEN} characters"
        )));
    }

    // The unique keys are partial indexes, one per kind. The upsert's target has to repeat the
    // index's condition, as a literal: SQLite can't tell that a bound value matches it.
    let on_conflict = match req.kind {
        Kind::Page => OnConflict::columns([Pages::Package, Pages::Path])
            .target_and_where(Expr::cust("kind = 'page'"))
            .update_column(Pages::Title)
            .value(Pages::UpdatedAt, Expr::current_timestamp())
            .to_owned(),
        Kind::Settings => OnConflict::columns([Pages::Package, Pages::Name])
            .target_and_where(Expr::cust("kind = 'settings'"))
            .update_columns([Pages::Path, Pages::Title])
            .value(Pages::UpdatedAt, Expr::current_timestamp())
            .to_owned(),
    };
    let (sql, values) = Query::insert()
        .into_table(Pages::Table)
        .columns([
            Pages::Package,
            Pages::Kind,
            Pages::Name,
            Pages::Path,
            Pages::Title,
        ])
        .values_panic([
            package.as_str().into(),
            req.kind.as_str().into(),
            req.name.as_deref().into(),
            req.path.as_str().into(),
            title.into(),
        ])
        .on_conflict(on_conflict)
        .returning(Query::returning().columns(COLUMNS))
        .build_sqlite();
    let row: PageRow = sqlx::query_as_with(sql, values)
        .fetch_one(&state.db)
        .await?;
    tracing::info!(
        package,
        kind = req.kind.as_str(),
        name = req.name,
        path = req.path,
        by = %caller,
        "registered page"
    );
    Ok(Json(row.into()))
}

/// A path inside the package, as it goes after `/pkg/<name>`: absolute, but not `//host`, which
/// browsers would read as another origin.
fn validate_path(path: &str) -> Result<(), String> {
    if !path.starts_with('/') || path.starts_with("//") {
        return Err("the path must start with a single /".into());
    }
    if path.len() > MAX_PATH_LEN || path.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!(
            "the path must be at most {MAX_PATH_LEN} characters, without spaces"
        ));
    }
    Ok(())
}

/// A settings page's name: lowercase letters, digits and inner dashes, as it's part of a route.
fn validate_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        });
    if !valid {
        return Err(format!(
            "the name must be 1-{MAX_NAME_LEN} lowercase letters, digits and dashes between them"
        ));
    }
    if RESERVED_NAMES.contains(&name) {
        return Err(format!("{name:?} is taken by the system's own settings"));
    }
    Ok(())
}

#[derive(Deserialize)]
struct UpdateRequest {
    pinned: bool,
}

async fn update(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<UpdateRequest>,
) -> Result<Json<PageView>, ApiError> {
    // Pinning an already pinned page keeps its place.
    let pinned_at = match req.pinned {
        true => Expr::cust("COALESCE(pinned_at, CURRENT_TIMESTAMP)"),
        false => Expr::cust("NULL"),
    };
    let (sql, values) = Query::select()
        .column(Pages::Kind)
        .from(Pages::Table)
        .and_where(Expr::col(Pages::Id).eq(id))
        .build_sqlite();
    let kind: String = sqlx::query_scalar_with(sql, values)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if kind != Kind::Page.as_str() {
        return Err(ApiError::BadRequest("only pages can be pinned".into()));
    }
    let (sql, values) = Query::update()
        .table(Pages::Table)
        .value(Pages::PinnedAt, pinned_at)
        .and_where(Expr::col(Pages::Id).eq(id))
        .returning(Query::returning().columns(COLUMNS))
        .build_sqlite();
    let row: PageRow = sqlx::query_as_with(sql, values)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    tracing::info!(page = id, pinned = req.pinned, by = %caller, "updated page");
    Ok(Json(row.into()))
}

async fn remove(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let (sql, values) = Query::delete()
        .from_table(Pages::Table)
        .and_where(Expr::col(Pages::Id).eq(id))
        .build_sqlite();
    if sqlx::query_with(sql, values)
        .execute(&state.db)
        .await?
        .rows_affected()
        == 0
    {
        return Err(ApiError::NotFound);
    }
    tracing::info!(page = id, by = %caller, "deleted page");
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a package's pages, when the package is deleted.
pub async fn delete_for_package(db: &SqlitePool, package: &str) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::delete()
        .from_table(Pages::Table)
        .and_where(Expr::col(Pages::Package).eq(package))
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        for valid in ["/", "/settings", "/a/b?x=1#y"] {
            assert!(validate_path(valid).is_ok(), "{valid}");
        }
        for invalid in ["", "x", "//evil.example", "/a b", "/a\n"] {
            assert!(validate_path(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn names() {
        for valid in ["account", "a1", "dev-tools"] {
            assert!(validate_name(valid).is_ok(), "{valid}");
        }
        for invalid in [
            "",
            "Account",
            "-a",
            "a-",
            "a--b",
            "a/b",
            "general",
            "snapshots",
        ] {
            assert!(validate_name(invalid).is_err(), "{invalid:?}");
        }
    }
}
