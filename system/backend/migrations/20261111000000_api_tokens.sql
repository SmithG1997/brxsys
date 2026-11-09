-- Personal API tokens: long-lived tokens for non-browser clients, acting as their user.
CREATE TABLE api_tokens (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    -- SHA-256 of the token, hex. The token itself is only shown once, at creation.
    token_hash TEXT NOT NULL UNIQUE,
    -- The token's last 4 characters, so it can be recognised in the list.
    hint TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_used_at TEXT
);

CREATE INDEX api_tokens_user_id ON api_tokens (user_id);
