-- Set when a package crashed too often and was left stopped; cleared by a restart, an upgrade or a
-- restore.
ALTER TABLE packages ADD COLUMN crashed_at TEXT;
-- How its container exited the last time.
ALTER TABLE packages ADD COLUMN crash_exit_code INTEGER;
