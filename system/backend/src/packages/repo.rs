use sea_query::{Expr, ExprTrait, Iden, OnConflict, Query};
use sqlx::{FromRow, SqlitePool};

use crate::db::BuildSqlite;

#[derive(Iden)]
enum Packages {
    Table,
    Name,
    Version,
    Manifest,
    Permissions,
    ImageId,
    Icon,
    IconType,
    InstalledAt,
    UpdatedAt,
    CrashedAt,
    CrashExitCode,
}

#[derive(Debug, Clone, FromRow)]
pub struct PackageRow {
    pub name: String,
    pub version: String,
    /// `manifest.json` as shipped.
    pub manifest: String,
    /// Granted permissions, a JSON array.
    pub permissions: String,
    pub image_id: String,
    pub installed_at: String,
    pub updated_at: String,
    /// Set when it crashed too often and was left stopped.
    pub crashed_at: Option<String>,
    pub crash_exit_code: Option<i64>,
}

const COLUMNS: [Packages; 9] = [
    Packages::Name,
    Packages::Version,
    Packages::Manifest,
    Packages::Permissions,
    Packages::ImageId,
    Packages::InstalledAt,
    Packages::UpdatedAt,
    Packages::CrashedAt,
    Packages::CrashExitCode,
];

pub async fn list(db: &SqlitePool) -> Result<Vec<PackageRow>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Packages::Table)
        .order_by(Packages::Name, sea_query::Order::Asc)
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_all(db).await
}

pub async fn find(db: &SqlitePool, name: &str) -> Result<Option<PackageRow>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Packages::Table)
        .and_where(Expr::col(Packages::Name).eq(name))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

/// The icon bytes and their content type.
pub async fn icon(db: &SqlitePool, name: &str) -> Result<Option<(Vec<u8>, String)>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns([Packages::Icon, Packages::IconType])
        .from(Packages::Table)
        .and_where(Expr::col(Packages::Name).eq(name))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

pub struct NewPackage<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub manifest: &'a str,
    pub permissions: &'a str,
    pub image_id: &'a str,
    pub icon: &'a [u8],
    pub icon_type: &'a str,
}

/// Inserts the package, or replaces everything but `installed_at` when the name exists (an upgrade
/// or a restore). Either clears the crash mark: the package gets a fresh chance.
pub async fn upsert(db: &SqlitePool, package: NewPackage<'_>) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::insert()
        .into_table(Packages::Table)
        .columns([
            Packages::Name,
            Packages::Version,
            Packages::Manifest,
            Packages::Permissions,
            Packages::ImageId,
            Packages::Icon,
            Packages::IconType,
        ])
        .values_panic([
            package.name.into(),
            package.version.into(),
            package.manifest.into(),
            package.permissions.into(),
            package.image_id.into(),
            package.icon.into(),
            package.icon_type.into(),
        ])
        .on_conflict(
            OnConflict::column(Packages::Name)
                .update_columns([
                    Packages::Version,
                    Packages::Manifest,
                    Packages::Permissions,
                    Packages::ImageId,
                    Packages::Icon,
                    Packages::IconType,
                ])
                .value(Packages::UpdatedAt, Expr::current_timestamp())
                .value(Packages::CrashedAt, Expr::null())
                .value(Packages::CrashExitCode, Expr::null())
                .to_owned(),
        )
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}

/// Marks the package as crashed, with how its container exited.
pub async fn mark_crashed(db: &SqlitePool, name: &str, exit_code: i64) -> Result<(), sqlx::Error> {
    set_crash(db, name, Expr::current_timestamp(), Some(exit_code)).await
}

pub async fn clear_crashed(db: &SqlitePool, name: &str) -> Result<(), sqlx::Error> {
    set_crash(db, name, Expr::null(), None).await
}

async fn set_crash(
    db: &SqlitePool,
    name: &str,
    crashed_at: Expr,
    exit_code: Option<i64>,
) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::update()
        .table(Packages::Table)
        .value(Packages::CrashedAt, crashed_at)
        .value(Packages::CrashExitCode, exit_code)
        .and_where(Expr::col(Packages::Name).eq(name))
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}

pub async fn delete(db: &SqlitePool, name: &str) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::delete()
        .from_table(Packages::Table)
        .and_where(Expr::col(Packages::Name).eq(name))
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}
