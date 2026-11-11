-- no-transaction
-- Session ids are never reused. Other packages keep them (the kanban's automation runs list the
-- sessions of their steps, also after deleting them), but SQLite gives a new row the highest id
-- + 1, so deleting the newest session and starting another handed out its id again.
-- AUTOINCREMENT can only be set when a table is made, so sessions is rebuilt, with foreign keys
-- off (SQLite ignores that inside a transaction, so this migration opens its own). Messages
-- reference sessions by name, so they point at the new table once it's renamed into place.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE new_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    folder_id INTEGER REFERENCES folders (id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    provider TEXT,
    model TEXT,
    effort TEXT,
    approvals TEXT NOT NULL DEFAULT 'normal'
);
INSERT INTO new_sessions (id, user_id, folder_id, title, created_at, updated_at, provider, model,
    effort, approvals)
SELECT id, user_id, folder_id, title, created_at, updated_at, provider, model, effort, approvals
FROM sessions;
DROP TABLE sessions;
ALTER TABLE new_sessions RENAME TO sessions;
CREATE INDEX sessions_user ON sessions (user_id);

COMMIT;
PRAGMA foreign_keys = ON;
