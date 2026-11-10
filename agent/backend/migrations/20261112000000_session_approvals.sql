-- How readily the session's agent asks for approval before a call: normal or relaxed.
ALTER TABLE sessions ADD COLUMN approvals TEXT NOT NULL DEFAULT 'normal';
