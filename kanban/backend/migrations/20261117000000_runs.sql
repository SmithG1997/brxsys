-- Runs of the pipelines: each time a task enters a column with a pipeline, a run follows it, and
-- each agent step it reaches is a step of the run with an agent session. Runs and steps are kept,
-- however they ended, also after their task is gone; so they don't reference tasks or columns.

-- Why the task is flagged (a run failed); NULL when it isn't.
ALTER TABLE tasks ADD COLUMN flag TEXT;

-- The system's id of the user who did it, for automations that act on their behalf. NULL for the
-- events before it was kept.
ALTER TABLE events ADD COLUMN actor_id INTEGER;

CREATE TABLE runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id INTEGER NOT NULL,
    -- Where the task was when the run started.
    board_id INTEGER NOT NULL,
    column_id INTEGER NOT NULL,
    column_name TEXT NOT NULL,
    -- Whose sessions its steps are: the user whose move started it.
    user_id INTEGER NOT NULL,
    username TEXT NOT NULL,
    -- The pipeline as it was when the run started, as JSON: editing it doesn't change a run.
    pipeline TEXT NOT NULL,
    -- Where its joins are, as JSON.
    state TEXT NOT NULL DEFAULT '{}',
    -- running, succeeded, failed or stopped, and why it ended.
    status TEXT NOT NULL DEFAULT 'running',
    reason TEXT NOT NULL DEFAULT '',
    started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    ended_at TEXT
);
CREATE INDEX runs_by_task ON runs (task_id, id);
CREATE INDEX runs_by_status ON runs (status);

CREATE TABLE run_steps (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id INTEGER NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    -- The pipeline's node, as in the run's copy of it.
    node_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    -- How many times the node had run in the run before, plus one.
    round INTEGER NOT NULL,
    -- queued (for an agent to be free), running, waiting (its agent stopped without saying how it
    -- went, e.g. to ask the user), succeeded, failed or stopped.
    status TEXT NOT NULL DEFAULT 'queued',
    -- The agent package and its session, once started.
    agent TEXT,
    session_id INTEGER,
    -- Whether the session was deleted from the agent (its task was closed).
    session_removed INTEGER NOT NULL DEFAULT 0,
    -- What the agent reported, or why the step ended otherwise.
    summary TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    started_at TEXT,
    ended_at TEXT
);
CREATE INDEX run_steps_by_run ON run_steps (run_id, id);
CREATE INDEX run_steps_by_status ON run_steps (status);
CREATE INDEX run_steps_by_session ON run_steps (session_id);

-- How far the automations have read the events; they start from now, not from the history.
CREATE TABLE automations (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    last_event INTEGER NOT NULL
);
INSERT INTO automations (id, last_event) SELECT 1, COALESCE(MAX(id), 0) FROM events;
