-- Sessions are temporary unless saved: an unsaved one is deleted once it has been inactive for
-- longer than the setting below (see `sessions::remove_expired`). saved_at is when it was saved,
-- null while it's temporary. Subagents go with their parent, whatever theirs says.
ALTER TABLE sessions ADD COLUMN saved_at TEXT;
-- The sessions there are were all kept so far: the upgrade deletes nothing.
UPDATE sessions SET saved_at = created_at;

-- How many days an unsaved session is kept without activity.
ALTER TABLE settings ADD COLUMN temporary_session_days INTEGER NOT NULL DEFAULT 3;
