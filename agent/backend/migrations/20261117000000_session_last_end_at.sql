-- When the session's last run started (while last_end is running) or ended: how long a subagent
-- ran, also when it was stopped before its reply was kept.
ALTER TABLE sessions ADD COLUMN last_end_at TEXT;
