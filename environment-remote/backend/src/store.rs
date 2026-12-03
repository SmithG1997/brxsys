//! The machines, in `remote.db` in the package's data dir. Their credentials are sealed with the
//! key in `credentials.key` (see `crypto`), each bound to its machine's row, and are only opened
//! to connect: nothing returns them to the browser.

use std::{path::Path, str::FromStr, time::Duration};

use serde::{Deserialize, Serialize};
use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use crate::crypto::Cipher;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// How the package signs in to a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "lowercase")]
pub enum Credentials {
    Password {
        password: String,
    },
    Key {
        private_key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passphrase: Option<String>,
    },
    /// A shared entry of the vault package, read each time it connects.
    Vault {
        entry: String,
    },
}

impl Credentials {
    /// `password`, `key` or `vault`: what the pages show.
    pub fn method(&self) -> &'static str {
        match self {
            Self::Password { .. } => "password",
            Self::Key { .. } => "key",
            Self::Vault { .. } => "vault",
        }
    }
}

/// A machine as it's stored, without its credentials.
#[derive(Clone, Debug)]
pub struct Machine {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// OpenSSH's format, e.g. `ssh-ed25519 AAAA...`.
    pub host_key: String,
    /// `password`, `key` or `vault`.
    pub auth: String,
    pub vault_entry: Option<String>,
    pub created_at: String,
}

type Row = (
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    Option<String>,
    String,
);

macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, name, host, port, username, host_key, auth, vault_entry, created_at \
             FROM machines",
            $rest
        )
    };
}

fn machine(row: Row) -> Machine {
    let (id, name, host, port, username, host_key, auth, vault_entry, created_at) = row;
    Machine {
        id,
        name,
        host,
        port: u16::try_from(port).unwrap_or(22),
        username,
        host_key,
        auth,
        vault_entry,
        created_at,
    }
}

/// What a sealed secret is bound to.
fn aad(id: &str) -> String {
    format!("machine:{id}")
}

pub struct Store {
    db: SqlitePool,
    cipher: Cipher,
}

/// A failure of the database, as a sentence.
fn failed(err: sqlx::Error) -> String {
    format!("couldn't use the database: {err}")
}

impl Store {
    /// Opens the database and the key. A new key is made only while no credentials are stored:
    /// when there are some but no key, it fails rather than lose them.
    pub async fn open(dir: &Path) -> Result<Self, String> {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|err| format!("couldn't create the data dir: {err}"))?;
        let path = dir.join("remote.db");
        let fail = |err: &dyn std::fmt::Display| format!("couldn't open {}: {err}", path.display());
        let options = SqliteConnectOptions::from_str("sqlite://")
            .map_err(|err| fail(&err))?
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5));
        let db = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .map_err(|err| fail(&err))?;
        MIGRATOR.run(&db).await.map_err(|err| fail(&err))?;
        let sealed = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM machines WHERE secret IS NOT NULL)",
        )
        .fetch_one(&db)
        .await
        .map_err(failed)?;
        let cipher = Cipher::load(&dir.join("credentials.key"), !sealed)?;
        Ok(Self { db, cipher })
    }

    pub async fn list(&self) -> Result<Vec<Machine>, String> {
        let rows: Vec<Row> = sqlx::query_as(select!(" ORDER BY name"))
            .fetch_all(&self.db)
            .await
            .map_err(failed)?;
        Ok(rows.into_iter().map(machine).collect())
    }

    pub async fn find(&self, name: &str) -> Result<Option<Machine>, String> {
        let row: Option<Row> = sqlx::query_as(select!(" WHERE name = ?"))
            .bind(name)
            .fetch_optional(&self.db)
            .await
            .map_err(failed)?;
        Ok(row.map(machine))
    }

    /// Saves a new machine; `None` when the name is taken.
    pub async fn insert(
        &self,
        machine: &Machine,
        credentials: &Credentials,
    ) -> Result<Option<()>, String> {
        let (secret, vault_entry) = match credentials {
            Credentials::Vault { entry } => (None, Some(entry.clone())),
            secret => {
                let plain = serde_json::to_vec(secret).expect("credentials serialize");
                (Some(self.cipher.seal(&aad(&machine.id), &plain)), None)
            }
        };
        let result = sqlx::query(
            "INSERT INTO machines (id, name, host, port, username, host_key, auth, secret, \
             vault_entry) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&machine.id)
        .bind(&machine.name)
        .bind(&machine.host)
        .bind(i64::from(machine.port))
        .bind(&machine.username)
        .bind(&machine.host_key)
        .bind(credentials.method())
        .bind(secret)
        .bind(vault_entry)
        .execute(&self.db)
        .await;
        match result {
            Ok(_) => Ok(Some(())),
            Err(sqlx::Error::Database(err)) if err.is_unique_violation() => Ok(None),
            Err(err) => Err(failed(err)),
        }
    }

    /// The machine's credentials, opened: what it signs in with.
    pub async fn credentials(&self, id: &str) -> Result<Credentials, String> {
        let row: Option<(Option<Vec<u8>>, Option<String>)> =
            sqlx::query_as("SELECT secret, vault_entry FROM machines WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.db)
                .await
                .map_err(failed)?;
        match row {
            None => Err("the machine was removed".into()),
            Some((_, Some(entry))) => Ok(Credentials::Vault { entry }),
            Some((Some(sealed), None)) => {
                let plain = self.cipher.open(&aad(id), &sealed)?;
                serde_json::from_slice(&plain)
                    .map_err(|_| "the stored credentials are damaged".to_owned())
            }
            Some((None, None)) => Err("the machine has no credentials".into()),
        }
    }

    pub async fn set_host_key(&self, id: &str, host_key: &str) -> Result<(), String> {
        sqlx::query("UPDATE machines SET host_key = ? WHERE id = ?")
            .bind(host_key)
            .bind(id)
            .execute(&self.db)
            .await
            .map_err(failed)?;
        Ok(())
    }

    pub async fn delete(&self, id: &str) -> Result<(), String> {
        sqlx::query("DELETE FROM machines WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await
            .map_err(failed)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn machine(name: &str) -> Machine {
        Machine {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            host: "10.0.0.5".into(),
            port: 22,
            username: "root".into(),
            host_key: "ssh-ed25519 AAAA".into(),
            auth: String::new(),
            vault_entry: None,
            created_at: String::new(),
        }
    }

    /// Whether `needle` is anywhere in the files of `dir` (the database, its WAL, the key).
    fn on_disk(dir: &Path, needle: &[u8]) -> bool {
        std::fs::read_dir(dir).unwrap().any(|file| {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            bytes.windows(needle.len()).any(|window| window == needle)
        })
    }

    #[tokio::test]
    async fn credentials_are_sealed_at_rest() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let password = Credentials::Password {
            password: "hunter2-very-secret".into(),
        };
        let key = Credentials::Key {
            private_key: "-----BEGIN OPENSSH PRIVATE KEY-----\nsecret-key-body\n".into(),
            passphrase: Some("open-sesame".into()),
        };
        let (a, b) = (machine("a"), machine("b"));
        store.insert(&a, &password).await.unwrap().unwrap();
        store.insert(&b, &key).await.unwrap().unwrap();
        assert_eq!(store.credentials(&a.id).await.unwrap(), password);
        assert_eq!(store.credentials(&b.id).await.unwrap(), key);
        // The names are plain, the secrets aren't, also not in the WAL.
        assert!(on_disk(dir.path(), b"10.0.0.5"));
        for secret in [
            &b"hunter2-very-secret"[..],
            b"secret-key-body",
            b"open-sesame",
        ] {
            assert!(!on_disk(dir.path(), secret));
        }

        // A sealed value moved to another row doesn't open.
        sqlx::query(
            "UPDATE machines SET secret = (SELECT secret FROM machines WHERE id = ?) WHERE id = ?",
        )
        .bind(&a.id)
        .bind(&b.id)
        .execute(&store.db)
        .await
        .unwrap();
        assert!(store.credentials(&b.id).await.is_err());

        // Reopened, with the same key file.
        drop(store);
        let store = Store::open(dir.path()).await.unwrap();
        assert_eq!(store.credentials(&a.id).await.unwrap(), password);
        // Without the key file, it refuses to start rather than lose them.
        drop(store);
        std::fs::remove_file(dir.path().join("credentials.key")).unwrap();
        assert!(Store::open(dir.path()).await.is_err());
    }

    #[tokio::test]
    async fn names_are_unique_and_vault_entries_are_kept_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let vault = Credentials::Vault {
            entry: "ssh-box".into(),
        };
        let first = machine("box");
        assert!(store.insert(&first, &vault).await.unwrap().is_some());
        assert!(
            store
                .insert(&machine("box"), &vault)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(store.credentials(&first.id).await.unwrap(), vault);
        let found = store.find("box").await.unwrap().unwrap();
        assert_eq!(found.auth, "vault");
        assert_eq!(found.vault_entry.as_deref(), Some("ssh-box"));

        store.set_host_key(&first.id, "ssh-rsa BBBB").await.unwrap();
        assert_eq!(store.list().await.unwrap()[0].host_key, "ssh-rsa BBBB");
        store.delete(&first.id).await.unwrap();
        assert!(store.find("box").await.unwrap().is_none());
    }
}
