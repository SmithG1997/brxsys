-- Shared by every user of the system: folders (projects) hold boards, boards hold columns and
-- tasks. Who did what is kept as a name, as in the events.

-- A tree of folders; deleting one moves what it held up to its parent.
CREATE TABLE folders (
    id INTEGER PRIMARY KEY,
    parent_id INTEGER REFERENCES folders (id),
    name TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE boards (
    id INTEGER PRIMARY KEY,
    -- None: at the top of the tree.
    folder_id INTEGER REFERENCES folders (id),
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    -- A ui-kit tone: accent, blue, peach, green, rose, neutral.
    color TEXT NOT NULL DEFAULT 'accent',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

-- A board's stages, in order. A done column finishes its tasks: what waits on them can go on.
CREATE TABLE columns (
    id INTEGER PRIMARY KEY,
    board_id INTEGER NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    position INTEGER NOT NULL,
    done INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX columns_by_board ON columns (board_id, position);

-- Kinds of task, the same on every board.
CREATE TABLE task_types (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    -- A ui-kit tone, as boards'.
    color TEXT NOT NULL,
    -- A name from the frontend's icon set.
    icon TEXT NOT NULL,
    position INTEGER NOT NULL
);

INSERT INTO task_types (name, color, icon, position) VALUES
    ('Epic', 'accent', 'diamond', 0),
    ('Story', 'blue', 'book', 1),
    ('Task', 'green', 'check', 2),
    ('Bug', 'rose', 'bug', 3),
    ('Chore', 'neutral', 'wrench', 4);

CREATE TABLE tasks (
    id INTEGER PRIMARY KEY,
    board_id INTEGER NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    column_id INTEGER NOT NULL REFERENCES columns (id),
    -- The task this is a subtask of, on any board. Deleting the parent keeps its subtasks.
    parent_id INTEGER REFERENCES tasks (id) ON DELETE SET NULL,
    type_id INTEGER NOT NULL REFERENCES task_types (id),
    -- Order within the column, 0 at the top. Rewritten for the whole column on every move.
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    -- Markdown; images and files are links to api/attachments/<id>.
    description TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX tasks_by_column ON tasks (column_id, position);
CREATE INDEX tasks_by_board ON tasks (board_id);
CREATE INDEX tasks_by_parent ON tasks (parent_id);

-- task_id can't start before depends_on is done. Across boards too; never in a cycle.
CREATE TABLE task_dependencies (
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    depends_on INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    PRIMARY KEY (task_id, depends_on),
    CHECK (task_id != depends_on)
);

CREATE INDEX dependencies_by_target ON task_dependencies (depends_on);

CREATE TABLE comments (
    id INTEGER PRIMARY KEY,
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    author TEXT NOT NULL,
    -- Markdown, as descriptions.
    body TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX comments_by_task ON comments (task_id, id);

-- Files uploaded to a task (pasted images, documents). The bytes are in the data dir, under
-- attachments/<id>; they're removed with the task.
CREATE TABLE attachments (
    id INTEGER PRIMARY KEY,
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    uploaded_by TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX attachments_by_task ON attachments (task_id);

-- What happened, in order: the activity feed, the live updates, and what automations will react
-- to. The ids aren't foreign keys, so the history of deleted things stays.
CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    board_id INTEGER,
    task_id INTEGER,
    -- e.g. task.created, task.moved, comment.created, board.updated, folder.deleted
    kind TEXT NOT NULL,
    -- What happened, for people: "moved #12 “Fix login” to Review".
    summary TEXT NOT NULL,
    -- JSON with the kind's details, e.g. {"from_column": 1, "to_column": 2} for task.moved.
    data TEXT NOT NULL DEFAULT '{}',
    actor TEXT NOT NULL,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX events_by_board ON events (board_id, id);
