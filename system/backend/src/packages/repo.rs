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
}

const COLUMNS: [Packages; 7] = [
    Packages::Name,
    Packages::Version,
    Packages::Manifest,
    Packages::Permissions,
    Packages::ImageId,
    Packages::InstalledAt,
    Packages::UpdatedAt,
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

/// Inserts the package, or replaces everything but `installed_at` when the name exists (an upgrade).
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
                .to_owned(),
        )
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
