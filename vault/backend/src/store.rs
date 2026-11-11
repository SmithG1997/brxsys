//! The vault's storage: entries in `vault.db`, file fields' contents in `files.db`, everything but
//! an entry's name and owner sealed with the key in `vault.key`.
//!
//! A file is written before the entry that points to it and deleted after, so a crash in between
//! leaves only files no entry points to; they're swept on start.

use std::{collections::HashSet, path::Path, str::FromStr, time::Duration};

use serde::{Deserialize, Serialize};
use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use crate::{crypto::Cipher, error::ApiError, user::User};

static ENTRIES: Migrator = sqlx::migrate!("./migrations/vault");
static FILES: Migrator = sqlx::migrate!("./migrations/files");

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Shown as it is.
    Text,
    /// Hidden until revealed.
    Secret,
    File,
}

impl Kind {
    fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::Secret)
    }
}

/// What's sealed in an entry's row.
#[derive(Serialize, Deserialize)]
pub struct Body {
    pub description: String,
    pub fields: Vec<Field>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Field {
    /// Stays the same when the field is renamed, so a change can keep its value.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Text and secret fields' value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<FileInfo>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct FileInfo {
    /// Its row in `files.db`; a new file gets a new one.
    pub id: String,
    pub name: String,
    pub content_type: String,
    pub size: usize,
}

pub struct Entry {
    pub id: String,
    pub name: String,
    /// `None` for a shared entry.
    pub owner: Option<i64>,
    pub body: Body,
    pub created_at: String,
    pub updated_at: String,
}

/// An entry as it's saved, checked by the API.
pub struct Draft {
    pub name: String,
    pub shared: bool,
    pub description: String,
    pub fields: Vec<DraftField>,
}

pub struct DraftField {
    /// The field it changes; its value is kept when none is given.
    pub id: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub value: Option<String>,
    pub file: Option<NewFile>,
}

pub struct NewFile {
    pub name: String,
    pub content_type: String,
    pub content: Vec<u8>,
}

type Row = (String, String, Option<i64>, Vec<u8>, String, String);

/// An entry's columns, as `Row` has them.
macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, name, owner, body, created_at, updated_at FROM entries",
            $rest
        )
    };
}

pub struct Store {
    entries: SqlitePool,
    files: SqlitePool,
    cipher: Cipher,
}

impl Store {
    /// Opens the databases and the key. A new key is made only while nothing is stored: when
    /// there are entries but no key, it fails rather than lose them.
    pub async fn open(dir: &Path) -> Result<Self, String> {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|err| format!("couldn't create the data dir: {err}"))?;
        let entries = database(&dir.join("vault.db"), &ENTRIES).await?;
        let files = database(&dir.join("files.db"), &FILES).await?;
        let failed = |err: sqlx::Error| format!("couldn't read the vault: {err}");
        let empty = !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM entries)")
            .fetch_one(&entries)
            .await
            .map_err(failed)?
            && !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM files)")
                .fetch_one(&files)
                .await
                .map_err(failed)?;
        let cipher = Cipher::load(&dir.join("vault.key"), empty)?;
        let store = Self {
            entries,
            files,
            cipher,
        };
        store.sweep().await;
        Ok(store)
    }

    /// The entries `user` sees, by name, their own first: the shared ones and their own. Without a
    /// user, the shared ones.
    pub async fn list(&self, user: Option<User>) -> Result<Vec<Entry>, ApiError> {
        // `owner = NULL` is never true, so without a user only the shared ones match.
        let rows: Vec<Row> = sqlx::query_as(select!(
            " WHERE owner IS NULL OR owner = ? ORDER BY name, owner IS NULL"
        ))
        .bind(user.map(|user| user.0))
        .fetch_all(&self.entries)
        .await?;
        rows.into_iter().map(|row| self.entry(row)).collect()
    }

    /// The entry a name means for `user`: their own if they have one, else the shared one. Without
    /// a user, the shared one.
    pub async fn find(&self, user: Option<User>, name: &str) -> Result<Entry, ApiError> {
        let row: Option<Row> = sqlx::query_as(select!(
            " WHERE name = ? AND (owner IS NULL OR owner = ?) ORDER BY owner IS NULL LIMIT 1"
        ))
        .bind(name)
        .bind(user.map(|user| user.0))
        .fetch_optional(&self.entries)
        .await?;
        self.entry(row.ok_or(ApiError::NotFound)?)
    }

    /// An entry `user` sees.
    pub async fn get(&self, user: User, id: &str) -> Result<Entry, ApiError> {
        let row: Option<Row> =
            sqlx::query_as(select!(" WHERE id = ? AND (owner IS NULL OR owner = ?)"))
                .bind(id)
                .bind(user.0)
                .fetch_optional(&self.entries)
                .await?;
        self.entry(row.ok_or(ApiError::NotFound)?)
    }

    /// Creates an entry (`id` is `None`) or changes one `user` sees. A shared entry made personal
    /// becomes `user`'s.
    pub async fn save(
        &self,
        user: User,
        id: Option<&str>,
        draft: Draft,
    ) -> Result<Entry, ApiError> {
        let old = match id {
            Some(id) => Some(self.get(user, id).await?),
            None => None,
        };
        let old_fields = old.as_ref().map_or(&[][..], |entry| &entry.body.fields[..]);

        let mut fields = Vec::with_capacity(draft.fields.len());
        let mut new_files = Vec::new();
        for draft_field in draft.fields {
            let old = draft_field
                .id
                .as_deref()
                .and_then(|id| old_fields.iter().find(|field| field.id == id));
            let mut field = Field {
                id: old.map_or_else(new_id, |old| old.id.clone()),
                name: draft_field.name,
                kind: draft_field.kind,
                value: None,
                file: None,
            };
            if field.kind.is_text() {
                field.value = match (draft_field.value, old) {
                    (Some(value), _) => Some(value),
                    (None, Some(old)) if old.kind.is_text() => old.value.clone(),
                    _ => {
                        return Err(ApiError::BadRequest(format!(
                            "{} needs a value",
                            field.name
                        )));
                    }
                };
            } else {
                field.file = match (draft_field.file, old) {
                    (Some(file), _) => {
                        let info = FileInfo {
                            id: new_id(),
                            name: file.name,
                            content_type: file.content_type,
                            size: file.content.len(),
                        };
                        new_files.push((info.id.clone(), file.content));
                        Some(info)
                    }
                    (None, Some(old)) if old.kind == Kind::File => old.file.clone(),
                    _ => return Err(ApiError::BadRequest(format!("{} needs a file", field.name))),
                };
            }
            fields.push(field);
        }
        let kept: HashSet<&str> = fields
            .iter()
            .filter_map(|field| field.file.as_ref())
            .map(|file| file.id.as_str())
            .collect();
        let dropped: Vec<String> = old_fields
            .iter()
            .filter_map(|field| field.file.as_ref())
            .filter(|file| !kept.contains(file.id.as_str()))
            .map(|file| file.id.clone())
            .collect();

        for (file_id, content) in &new_files {
            sqlx::query("INSERT INTO files (id, content) VALUES (?, ?)")
                .bind(file_id)
                .bind(self.cipher.seal(&file_aad(file_id), content))
                .execute(&self.files)
                .await?;
        }

        let id = id.map_or_else(new_id, str::to_owned);
        let body = Body {
            description: draft.description,
            fields,
        };
        let sealed = self.cipher.seal(
            &entry_aad(&id),
            &serde_json::to_vec(&body).map_err(ApiError::internal)?,
        );
        let owner = (!draft.shared).then_some(user.0);
        let query = if old.is_some() {
            sqlx::query(
                "UPDATE entries SET name = ?, owner = ?, body = ?, updated_at = CURRENT_TIMESTAMP \
                 WHERE id = ?",
            )
        } else {
            sqlx::query("INSERT INTO entries (name, owner, body, id) VALUES (?, ?, ?, ?)")
        };
        let saved = query
            .bind(&draft.name)
            .bind(owner)
            .bind(sealed)
            .bind(&id)
            .execute(&self.entries)
            .await;
        if let Err(err) = saved {
            let ids: Vec<String> = new_files.into_iter().map(|(id, _)| id).collect();
            self.delete_files(&ids).await;
            return Err(match err.as_database_error() {
                Some(db) if db.is_unique_violation() => {
                    let scope = if draft.shared { "shared" } else { "personal" };
                    ApiError::Conflict(format!(
                        "there's already a {scope} entry named {}",
                        draft.name
                    ))
                }
                _ => err.into(),
            });
        }
        self.delete_files(&dropped).await;
        self.get(user, &id).await
    }

    /// Deletes an entry `user` sees, and its files.
    pub async fn delete(&self, user: User, id: &str) -> Result<(), ApiError> {
        let entry = self.get(user, id).await?;
        sqlx::query("DELETE FROM entries WHERE id = ?")
            .bind(id)
            .execute(&self.entries)
            .await?;
        let files: Vec<String> = entry
            .body
            .fields
            .into_iter()
            .filter_map(|field| field.file)
            .map(|file| file.id)
            .collect();
        self.delete_files(&files).await;
        Ok(())
    }

    /// A file field's contents.
    pub async fn file(&self, file: &FileInfo) -> Result<Vec<u8>, ApiError> {
        let (content,): (Vec<u8>,) = sqlx::query_as("SELECT content FROM files WHERE id = ?")
            .bind(&file.id)
            .fetch_optional(&self.files)
            .await?
            .ok_or_else(|| ApiError::internal(format!("file {} is missing", file.id)))?;
        self.cipher
            .open(&file_aad(&file.id), &content)
            .map_err(ApiError::Internal)
    }

    fn entry(
        &self,
        (id, name, owner, body, created_at, updated_at): Row,
    ) -> Result<Entry, ApiError> {
        let body = self
            .cipher
            .open(&entry_aad(&id), &body)
            .and_then(|plain| serde_json::from_slice(&plain).map_err(|err| err.to_string()))
            .map_err(|err| ApiError::Internal(format!("entry {id}: {err}")))?;
        Ok(Entry {
            id,
            name,
            owner,
            body,
            created_at,
            updated_at,
        })
    }

    /// Best effort: a file left over is swept on the next start.
    async fn delete_files(&self, ids: &[String]) {
        for id in ids {
            let deleted = sqlx::query("DELETE FROM files WHERE id = ?")
                .bind(id)
                .execute(&self.files)
                .await;
            if let Err(err) = deleted {
                tracing::warn!(%id, %err, "couldn't delete a file");
            }
        }
    }

    /// Deletes files no entry points to. When an entry can't be read, it can't tell which those
    /// are, so it leaves them all.
    async fn sweep(&self) {
        let result: Result<(), ApiError> = async {
            let rows: Vec<Row> = sqlx::query_as(select!("")).fetch_all(&self.entries).await?;
            let mut used = HashSet::new();
            for row in rows {
                for field in self.entry(row)?.body.fields {
                    used.extend(field.file.map(|file| file.id));
                }
            }
            let ids: Vec<(String,)> = sqlx::query_as("SELECT id FROM files")
                .fetch_all(&self.files)
                .await?;
            let unused: Vec<String> = ids
                .into_iter()
                .map(|(id,)| id)
                .filter(|id| !used.contains(id))
                .collect();
            if !unused.is_empty() {
                tracing::info!(count = unused.len(), "deleting files no entry points to");
                self.delete_files(&unused).await;
            }
            Ok(())
        }
        .await;
        if let Err(err) = result {
            tracing::warn!(?err, "couldn't sweep the files");
        }
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn entry_aad(id: &str) -> String {
    format!("entry:{id}")
}

fn file_aad(id: &str) -> String {
    format!("file:{id}")
}

async fn database(path: &Path, migrator: &Migrator) -> Result<SqlitePool, String> {
    let failed = |err: &dyn std::fmt::Display| format!("couldn't open {}: {err}", path.display());
    let options = SqliteConnectOptions::from_str("sqlite://")
        .map_err(|err| failed(&err))?
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .map_err(|err| failed(&err))?;
    migrator.run(&pool).await.map_err(|err| failed(&err))?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(id: Option<&str>, name: &str, kind: Kind, value: Option<&str>) -> DraftField {
        DraftField {
            id: id.map(str::to_owned),
            name: name.into(),
            kind,
            value: value.map(str::to_owned),
            file: None,
        }
    }

    fn file(id: Option<&str>, content: Option<&[u8]>) -> DraftField {
        DraftField {
            id: id.map(str::to_owned),
            name: "key".into(),
            kind: Kind::File,
            value: None,
            file: content.map(|content| NewFile {
                name: "id_ed25519".into(),
                content_type: "text/plain".into(),
                content: content.to_vec(),
            }),
        }
    }

    fn draft(name: &str, shared: bool, fields: Vec<DraftField>) -> Draft {
        Draft {
            name: name.into(),
            shared,
            description: "A login".into(),
            fields,
        }
    }

    fn by_name<'a>(entry: &'a Entry, name: &str) -> &'a Field {
        entry
            .body
            .fields
            .iter()
            .find(|field| field.name == name)
            .unwrap()
    }

    async fn files(store: &Store) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM files")
            .fetch_one(&store.files)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn keeps_values_and_replaces_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let me = User(1);

        let entry = store
            .save(
                me,
                None,
                draft(
                    "gitlab",
                    true,
                    vec![
                        text(None, "username", Kind::Text, Some("bot")),
                        text(None, "password", Kind::Secret, Some("hunter2")),
                        file(None, Some(b"first")),
                    ],
                ),
            )
            .await
            .unwrap();
        let password = by_name(&entry, "password").id.clone();
        let key = by_name(&entry, "key").clone();
        assert_eq!(
            store.file(key.file.as_ref().unwrap()).await.unwrap(),
            b"first"
        );

        // Renamed and without values: the values stay. A new file replaces the old one.
        let entry = store
            .save(
                me,
                Some(&entry.id),
                draft(
                    "gitlab",
                    true,
                    vec![
                        text(Some(&password), "token", Kind::Secret, None),
                        file(Some(&key.id), Some(b"second")),
                    ],
                ),
            )
            .await
            .unwrap();
        assert_eq!(by_name(&entry, "token").value.as_deref(), Some("hunter2"));
        let new_key = by_name(&entry, "key").file.clone().unwrap();
        assert_ne!(new_key.id, key.file.unwrap().id);
        assert_eq!(store.file(&new_key).await.unwrap(), b"second");
        assert_eq!(files(&store).await, 1);

        // A new field needs a value.
        let missing = store
            .save(
                me,
                Some(&entry.id),
                draft("gitlab", true, vec![text(None, "pin", Kind::Secret, None)]),
            )
            .await;
        assert!(matches!(missing, Err(ApiError::BadRequest(_))));

        store.delete(me, &entry.id).await.unwrap();
        assert_eq!(files(&store).await, 0);
    }

    #[tokio::test]
    async fn names_are_unique_per_scope() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let field = || vec![text(None, "token", Kind::Secret, Some("x"))];

        store
            .save(User(1), None, draft("github", true, field()))
            .await
            .unwrap();
        let again = store
            .save(User(2), None, draft("github", true, field()))
            .await;
        assert!(matches!(again, Err(ApiError::Conflict(_))));
        // Personal ones of the same name, one per user.
        let mine = store
            .save(User(1), None, draft("github", false, field()))
            .await
            .unwrap();
        store
            .save(User(2), None, draft("github", false, field()))
            .await
            .unwrap();

        assert_eq!(store.list(Some(User(1))).await.unwrap().len(), 2);
        assert_eq!(store.list(None).await.unwrap().len(), 1);

        // A name means the caller's own entry, else the shared one; without a user, the shared one.
        let found = |user| store.find(user, "github");
        assert_eq!(found(Some(User(1))).await.unwrap().id, mine.id);
        assert!(found(Some(User(3))).await.unwrap().owner.is_none());
        assert!(found(None).await.unwrap().owner.is_none());
        assert!(matches!(
            store.find(None, "gitlab").await,
            Err(ApiError::NotFound)
        ));
        assert!(matches!(
            store.get(User(2), &mine.id).await,
            Err(ApiError::NotFound)
        ));
        assert!(matches!(
            store.delete(User(2), &mine.id).await,
            Err(ApiError::NotFound)
        ));
    }

    #[tokio::test]
    async fn refuses_to_start_without_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let field = vec![text(None, "token", Kind::Secret, Some("x"))];
        store
            .save(User(1), None, draft("github", true, field))
            .await
            .unwrap();
        drop(store);

        std::fs::remove_file(dir.path().join("vault.key")).unwrap();
        let err = Store::open(dir.path()).await.err().unwrap();
        assert!(err.contains("missing"), "{err}");
        assert!(!dir.path().join("vault.key").exists());
    }

    #[tokio::test]
    async fn sweeps_files_no_entry_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let entry = store
            .save(
                User(1),
                None,
                draft("ssh", true, vec![file(None, Some(b"key"))]),
            )
            .await
            .unwrap();
        sqlx::query("INSERT INTO files (id, content) VALUES ('left-over', x'00')")
            .execute(&store.files)
            .await
            .unwrap();
        drop(store);

        let store = Store::open(dir.path()).await.unwrap();
        assert_eq!(files(&store).await, 1);
        let entry = store.get(User(1), &entry.id).await.unwrap();
        let file = by_name(&entry, "key").file.clone().unwrap();
        assert_eq!(store.file(&file).await.unwrap(), b"key");
    }
}
