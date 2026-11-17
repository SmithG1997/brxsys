-- Messages (and compactions) the user sent while the session's run went on: sent one at a time, in
-- order, once a run ends with its turn finished (see `queue.rs`). Each keeps the model it was sent
-- with, as a message sent at once would. AUTOINCREMENT, so a page never takes a new one for one it
-- removed.
CREATE TABLE queued_messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    -- message or compact.
    kind TEXT NOT NULL,
    -- The message, or what the summary should focus on (may be empty).
    text TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    effort TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE INDEX queued_messages_session ON queued_messages (session_id, id);

-- What the user typed in a session's composer and hasn't sent, so it's there again on another
-- device or after the page closed.
ALTER TABLE sessions ADD COLUMN draft TEXT NOT NULL DEFAULT '';

-- The same for the composer of a new session, which has no session yet: one per user.
CREATE TABLE new_session_drafts (
    user_id INTEGER PRIMARY KEY,
    text TEXT NOT NULL
);
