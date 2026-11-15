-- A script's runs: one container each. The scripts themselves aren't stored: they're folders in the
-- shared folder, read on every use.
CREATE TABLE runs (
    -- AUTOINCREMENT: ids of deleted (pruned) runs are never handed out again.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    script TEXT NOT NULL,
    -- queued, running, succeeded, failed, timed_out or stopped.
    status TEXT NOT NULL DEFAULT 'queued',
    -- The params object, as JSON.
    params TEXT NOT NULL DEFAULT '{}',
    exit_code INTEGER,
    -- Why it ended as it did, when it didn't just exit 0, e.g. "timed out after 300 s".
    error TEXT,
    -- stdout and stderr together, in order: the last 1 MB of it.
    output BLOB NOT NULL DEFAULT x'',
    -- Whether the start of the output was cut off.
    output_truncated INTEGER NOT NULL DEFAULT 0,
    -- Who started it: a user, or a package acting as itself (no id).
    user_id INTEGER,
    username TEXT NOT NULL,
    -- What started it: api, tool, schedule or kanban, and e.g. the kanban step's id.
    source TEXT NOT NULL,
    source_ref TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    started_at TEXT,
    ended_at TEXT
);

CREATE INDEX runs_by_script ON runs (script, id);
