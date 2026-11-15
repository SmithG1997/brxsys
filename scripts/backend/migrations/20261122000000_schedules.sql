-- Scripts run on a cron schedule. Their runs have source 'schedule' and the schedule's id as
-- source_ref.
CREATE TABLE schedules (
    -- AUTOINCREMENT: a deleted schedule's id stays with its runs, so it's never handed out again.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    script TEXT NOT NULL,
    -- 5 fields, e.g. '*/15 * * * *'.
    cron TEXT NOT NULL,
    -- An IANA name, e.g. 'Europe/Budapest'.
    timezone TEXT NOT NULL DEFAULT 'UTC',
    -- The params object, as JSON.
    params TEXT NOT NULL DEFAULT '{}',
    enabled INTEGER NOT NULL DEFAULT 1,
    note TEXT NOT NULL DEFAULT '',
    -- Who made it: its runs are started as them.
    user_id INTEGER,
    username TEXT NOT NULL,
    -- The last time it was due while its previous run was still going on.
    last_skipped_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

-- A schedule's runs: its last one, and whether one is still going on.
CREATE INDEX runs_by_source ON runs (source, source_ref, id);
