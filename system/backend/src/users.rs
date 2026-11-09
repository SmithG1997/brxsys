use sea_query::{Expr, ExprTrait, Iden, OnConflict, Query};
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::db::BuildSqlite;

#[derive(Iden)]
enum Users {
    Table,
    Id,
    Username,
    PasswordHash,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    #[serde(skip)]
    pub password_hash: String,
}

const COLUMNS: [Users; 3] = [Users::Id, Users::Username, Users::PasswordHash];

pub async fn find_by_username(
    db: &SqlitePool,
    username: &str,
) -> Result<Option<User>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Users::Table)
        .and_where(Expr::col(Users::Username).eq(username))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

pub async fn find_by_id(db: &SqlitePool, id: i64) -> Result<Option<User>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Users::Table)
        .and_where(Expr::col(Users::Id).eq(id))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

/// Creates the user, or resets its password if the username already exists.
pub async fn upsert(
    db: &SqlitePool,
    username: &str,
    password_hash: &str,
) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::insert()
        .into_table(Users::Table)
        .columns([Users::Username, Users::PasswordHash])
        .values_panic([username.into(), password_hash.into()])
        .on_conflict(
            OnConflict::column(Users::Username)
                .update_column(Users::PasswordHash)
                .to_owned(),
        )
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}
