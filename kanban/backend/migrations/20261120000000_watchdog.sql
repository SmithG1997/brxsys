-- The watchdog (see `automations.rs`): a step whose session stopped without reporting is sent a
-- message to go on, up to its node's `max_nudges`.

-- How many messages the watchdog sent the step's session.
ALTER TABLE run_steps ADD COLUMN nudges INTEGER NOT NULL DEFAULT 0;
-- How many of them were after an error, which sets the next one's backoff.
ALTER TABLE run_steps ADD COLUMN error_nudges INTEGER NOT NULL DEFAULT 0;
-- When the automations saw the session stop without reporting; NULL while it runs. The backoff
-- after an error counts from here.
ALTER TABLE run_steps ADD COLUMN stopped_at TEXT;
