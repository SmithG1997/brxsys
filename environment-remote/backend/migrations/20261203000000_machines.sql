-- The machines this package connects to. The credentials (a password, or a private key and its
-- passphrase) are sealed in secret, bound to the row's id; a machine whose credentials are in the
-- vault has the entry's name instead.
CREATE TABLE machines (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    host TEXT NOT NULL,
    port INTEGER NOT NULL,
    username TEXT NOT NULL,
    -- The accepted host key, as OpenSSH writes public keys (`ssh-ed25519 AAAA...`).
    host_key TEXT NOT NULL,
    -- `password`, `key` or `vault`.
    auth TEXT NOT NULL,
    secret BLOB,
    vault_entry TEXT,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
