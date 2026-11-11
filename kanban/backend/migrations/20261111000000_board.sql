-- One board, shared by every user of the system. Columns are the pipeline's stages.
CREATE TABLE columns (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    position INTEGER NOT NULL
);

CREATE TABLE cards (
    id INTEGER PRIMARY KEY,
    column_id INTEGER NOT NULL REFERENCES columns (id),
    -- Order within the column, 0 at the top. Rewritten for the whole column on every move.
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_by TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX cards_by_column ON cards (column_id, position);

-- What happened on the board, in order: the activity feed, the live updates, and what automations
-- will react to. card_id isn't a foreign key, so a deleted card's history stays.
CREATE TABLE events (
    id INTEGER PRIMARY KEY,
    card_id INTEGER,
    -- created, updated, moved, deleted
    kind TEXT NOT NULL,
    -- JSON with the kind's details, e.g. {"from_column": 1, "to_column": 2} for moved.
    data TEXT NOT NULL DEFAULT '{}',
    actor TEXT NOT NULL,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

INSERT INTO columns (name, position) VALUES
    ('Backlog', 0),
    ('To do', 1),
    ('In progress', 2),
    ('Review', 3),
    ('Done', 4);
