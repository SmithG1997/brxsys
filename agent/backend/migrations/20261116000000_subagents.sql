-- Subagents: sessions a session's run starts to do one job for it (see `agents.rs`). parent_id is
-- the session that started it; deleting that session deletes its subagents with their messages.
-- parent_call is the id of the `agents_start` call that started it, so a page can tell which card
-- of the parent's conversation it belongs to.
ALTER TABLE sessions ADD COLUMN parent_id INTEGER REFERENCES sessions (id) ON DELETE CASCADE;
ALTER TABLE sessions ADD COLUMN parent_call TEXT;
CREATE INDEX sessions_parent ON sessions (parent_id);

-- The agent's own settings, for every user: one row.
CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- How many subagents one session may have running at once.
    max_subagents_per_session INTEGER NOT NULL DEFAULT 3,
    -- How many subagents may run at once in all.
    max_subagents INTEGER NOT NULL DEFAULT 6
);
INSERT INTO settings (id) VALUES (1);
