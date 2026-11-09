//! Package tokens: `bxp_` tokens the system gives each package container in `BRXSYS_TOKEN`, so
//! the package can call the system API. A token tells which package is calling; it allows the same
//! as any other caller.

use sea_query::{Expr, ExprTrait, Iden, OnConflict, Query};
use sqlx::SqlitePool;

use super::opaque::{generate, hash};
use crate::db::BuildSqlite;

/// Tells the auth layer to look the token up here.
pub const PREFIX: &str = "bxp_";

#[derive(Iden)]
enum PackageTokens {
    Table,
    Package,
    TokenHash,
    CreatedAt,
}

#[derive(Iden)]
enum Packages {
    Table,
    Name,
}

/// A new token for the package, replacing its previous one. Called whenever its container is
/// created, so the token only ever lives in that container's env.
pub async fn issue(db: &SqlitePool, package: &str) -> Result<String, sqlx::Error> {
    let token = generate(PREFIX);
    let (sql, values) = Query::insert()
        .into_table(PackageTokens::Table)
        .columns([PackageTokens::Package, PackageTokens::TokenHash])
        .values_panic([package.into(), hash(&token).into()])
        .on_conflict(
            OnConflict::column(PackageTokens::Package)
                .update_column(PackageTokens::TokenHash)
                .value(PackageTokens::CreatedAt, Expr::current_timestamp())
                .to_owned(),
        )
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(token)
}

pub async fn revoke(db: &SqlitePool, package: &str) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::delete()
        .from_table(PackageTokens::Table)
        .and_where(Expr::col(PackageTokens::Package).eq(package))
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}

/// Revokes the tokens of packages that aren't installed, left over from an install interrupted
/// between issuing the token and recording the package.
pub async fn revoke_orphans(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::delete()
        .from_table(PackageTokens::Table)
        .and_where(
            Expr::col(PackageTokens::Package).not_in_subquery(
                Query::select()
                    .column(Packages::Name)
                    .from(Packages::Table)
                    .to_owned(),
            ),
        )
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}

/// Resolves a `bxp_` token to its package's name.
pub async fn authenticate(db: &SqlitePool, token: &str) -> Result<Option<String>, sqlx::Error> {
    let (sql, values) = Query::select()
        .column(PackageTokens::Package)
        .from(PackageTokens::Table)
        .and_where(Expr::col(PackageTokens::TokenHash).eq(hash(token)))
        .build_sqlite();
    sqlx::query_scalar_with(sql, values)
        .fetch_optional(db)
        .await
}
