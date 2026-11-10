-- Chat: each user's sessions, sorted into folders. Timestamps are RFC 3339 UTC with milliseconds,
-- so the order of quick messages is kept and browsers read them as UTC.

-- Folders nest; a folder without a parent is at the top of the user's tree.
CREATE TABLE folders (
    id INTEGER PRIMARY KEY,
    -- The system's user id, from the identity headers of its proxy.
    user_id INTEGER NOT NULL,
    parent_id INTEGER REFERENCES folders (id),
    name TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX folders_user ON folders (user_id);

CREATE TABLE sessions (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    -- Deleting a folder moves its contents to its parent first; SET NULL is only a safety net.
    folder_id INTEGER REFERENCES folders (id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    -- When the last message came; sessions are listed newest first by it.
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX sessions_user ON sessions (user_id);

CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    -- user or assistant.
    role TEXT NOT NULL,
    -- A JSON array of content blocks, shaped like the provider API's (e.g. {"type":"text","text":...}).
    content TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX messages_session ON messages (session_id, id);
