-- Package tokens: each package container gets one in BRXSYS_TOKEN to call the system API.
-- A new token is issued whenever the container is created. Docker keeps it in the container's
-- env, so only its SHA-256 (hex) is stored. No foreign key: the token is issued before a new
-- package's row is written.
CREATE TABLE package_tokens (
    package TEXT PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
