-- no-transaction
-- Ids are never reused. SQLite gives a new row the highest id + 1, so deleting the newest task and
-- adding another reused its id, and the deleted task's history (events keep it) showed up as the
-- new one's. AUTOINCREMENT never hands out an id again; it can only be set when a table is made,
-- so the tables events point at are rebuilt, with foreign keys off (SQLite ignores that inside a
-- transaction, so this migration opens its own). References between tables are by name, so they
-- point at the new tables once these are renamed into place.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE new_folders (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id INTEGER REFERENCES folders (id),
    name TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO new_folders (id, parent_id, name, created_at) SELECT id, parent_id, name, created_at FROM folders;
DROP TABLE folders;
ALTER TABLE new_folders RENAME TO folders;

CREATE TABLE new_boards (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    folder_id INTEGER REFERENCES folders (id),
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT 'accent',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO new_boards (id, folder_id, name, description, color, created_at)
SELECT id, folder_id, name, description, color, created_at FROM boards;
DROP TABLE boards;
ALTER TABLE new_boards RENAME TO boards;

CREATE TABLE new_columns (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    done INTEGER NOT NULL DEFAULT 0
);
INSERT INTO new_columns (id, board_id, name, position, done) SELECT id, board_id, name, position, done FROM columns;
DROP TABLE columns;
ALTER TABLE new_columns RENAME TO columns;
CREATE INDEX columns_by_board ON columns (board_id, position);

CREATE TABLE new_task_types (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    color TEXT NOT NULL,
    icon TEXT NOT NULL,
    position INTEGER NOT NULL,
    UNIQUE (board_id, name)
);
INSERT INTO new_task_types (id, board_id, name, color, icon, position)
SELECT id, board_id, name, color, icon, position FROM task_types;
DROP TABLE task_types;
ALTER TABLE new_task_types RENAME TO task_types;
CREATE INDEX task_types_by_board ON task_types (board_id, position);

CREATE TABLE new_tasks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    board_id INTEGER NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    column_id INTEGER NOT NULL REFERENCES columns (id),
    parent_id INTEGER REFERENCES tasks (id) ON DELETE SET NULL,
    type_id INTEGER NOT NULL REFERENCES task_types (id),
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO new_tasks (id, board_id, column_id, parent_id, type_id, position, title, description,
    created_by, created_at, updated_at)
SELECT id, board_id, column_id, parent_id, type_id, position, title, description, created_by,
    created_at, updated_at
FROM tasks;
DROP TABLE tasks;
ALTER TABLE new_tasks RENAME TO tasks;
CREATE INDEX tasks_by_column ON tasks (column_id, position);
CREATE INDEX tasks_by_board ON tasks (board_id);
CREATE INDEX tasks_by_parent ON tasks (parent_id);

CREATE TABLE new_comments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    author TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO new_comments (id, task_id, author, body, created_at, updated_at)
SELECT id, task_id, author, body, created_at, updated_at FROM comments;
DROP TABLE comments;
ALTER TABLE new_comments RENAME TO comments;
CREATE INDEX comments_by_task ON comments (task_id, id);

-- Also the name of the attachment's file: a reused id would serve another file's leftovers.
CREATE TABLE new_attachments (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    uploaded_by TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO new_attachments (id, task_id, filename, content_type, size, uploaded_by, created_at)
SELECT id, task_id, filename, content_type, size, uploaded_by, created_at FROM attachments;
DROP TABLE attachments;
ALTER TABLE new_attachments RENAME TO attachments;
CREATE INDEX attachments_by_task ON attachments (task_id);

-- New ids start past every id the history mentions, deleted things' too.
INSERT INTO sqlite_sequence (name, seq)
SELECT name, 0 FROM (
    SELECT 'folders' AS name UNION ALL SELECT 'boards' UNION ALL SELECT 'columns'
    UNION ALL SELECT 'task_types' UNION ALL SELECT 'tasks' UNION ALL SELECT 'comments'
    UNION ALL SELECT 'attachments'
)
WHERE name NOT IN (SELECT name FROM sqlite_sequence);
UPDATE sqlite_sequence SET seq = MAX(seq,
    COALESCE((SELECT MAX(id) FROM folders), 0),
    COALESCE((SELECT MAX(json_extract(data, '$.folder_id')) FROM events), 0))
WHERE name = 'folders';
UPDATE sqlite_sequence SET seq = MAX(seq,
    COALESCE((SELECT MAX(id) FROM boards), 0),
    COALESCE((SELECT MAX(board_id) FROM events), 0))
WHERE name = 'boards';
UPDATE sqlite_sequence SET seq = MAX(seq,
    COALESCE((SELECT MAX(id) FROM columns), 0),
    COALESCE((SELECT MAX(json_extract(data, '$.column_id')) FROM events), 0),
    COALESCE((SELECT MAX(json_extract(data, '$.to_column')) FROM events), 0))
WHERE name = 'columns';
UPDATE sqlite_sequence SET seq = MAX(seq,
    COALESCE((SELECT MAX(id) FROM task_types), 0),
    COALESCE((SELECT MAX(json_extract(data, '$.type_id')) FROM events), 0))
WHERE name = 'task_types';
UPDATE sqlite_sequence SET seq = MAX(seq,
    COALESCE((SELECT MAX(id) FROM tasks), 0),
    COALESCE((SELECT MAX(task_id) FROM events), 0))
WHERE name = 'tasks';
UPDATE sqlite_sequence SET seq = MAX(seq,
    COALESCE((SELECT MAX(id) FROM comments), 0),
    COALESCE((SELECT MAX(json_extract(data, '$.comment_id')) FROM events), 0))
WHERE name = 'comments';
UPDATE sqlite_sequence SET seq = MAX(seq,
    COALESCE((SELECT MAX(id) FROM attachments), 0),
    COALESCE((SELECT MAX(json_extract(data, '$.attachment_id')) FROM events), 0))
WHERE name = 'attachments';

-- Events from before a task or board was made were an earlier one's with the same id: they no
-- longer point at the one that has it now.
UPDATE events SET task_id = NULL
WHERE task_id IS NOT NULL
    AND at < COALESCE((SELECT created_at FROM tasks WHERE tasks.id = events.task_id), '');
UPDATE events SET board_id = NULL
WHERE board_id IS NOT NULL
    AND at < COALESCE((SELECT created_at FROM boards WHERE boards.id = events.board_id), '');

COMMIT;
PRAGMA foreign_keys = ON;
