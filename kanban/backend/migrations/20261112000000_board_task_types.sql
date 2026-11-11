-- no-transaction
-- Task types become each board's own: every board gets a copy of the shared ones, and its tasks
-- take their board's copy. Rebuilding a table that tasks reference needs foreign keys off, which
-- SQLite ignores inside a transaction, so this migration opens its own after turning them off.
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE new_task_types (
    id INTEGER PRIMARY KEY,
    board_id INTEGER NOT NULL REFERENCES boards (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    -- A ui-kit tone, as boards'.
    color TEXT NOT NULL,
    -- A name from the frontend's icon set.
    icon TEXT NOT NULL,
    position INTEGER NOT NULL,
    UNIQUE (board_id, name)
);

INSERT INTO new_task_types (board_id, name, color, icon, position)
SELECT boards.id, task_types.name, task_types.color, task_types.icon, task_types.position
FROM boards CROSS JOIN task_types
ORDER BY boards.id, task_types.position, task_types.id;

UPDATE tasks SET type_id = (
    SELECT new_task_types.id
    FROM new_task_types JOIN task_types ON task_types.name = new_task_types.name
    WHERE task_types.id = tasks.type_id AND new_task_types.board_id = tasks.board_id
);

-- tasks.type_id references task_types by name, so after the rename it points at the new table.
DROP TABLE task_types;
ALTER TABLE new_task_types RENAME TO task_types;
CREATE INDEX task_types_by_board ON task_types (board_id, position);

COMMIT;
PRAGMA foreign_keys = ON;
